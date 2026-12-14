//! Finds icons in the desktop's icon theme, as GTK does: the theme the settings
//! portal reports, the themes it inherits, then hicolor and pixmaps
//! (freedesktop Icon Theme Specification). Each theme's folders are listed once
//! into an index, so a lookup touches no disk. Building it blocks on D-Bus and
//! the filesystem, so it runs off the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
#[cfg(target_os = "linux")]
use std::time::Duration;

/// The size an app icon is looked up at; Open With draws them at 24px, on HiDPI at 48.
const APP_SIZE: u32 = 48;

pub struct IconTheme {
    /// Every icon folder of every theme in the chain that lacked a fresh cache: (theme index, folder).
    dirs: Vec<(usize, Dir)>,
    /// Icon name → (index into `dirs`, is SVG), in no order.
    names: HashMap<String, Vec<(usize, bool)>>,
    /// Memory-mapped GTK `icon-theme.cache` v1.0 files, ordered by theme index.
    #[cfg(unix)]
    caches: Vec<MmapIconCache>,
    pixmaps: Vec<PathBuf>,
}

#[cfg(unix)]
struct MmapSlice {
    ptr: *const u8,
    len: usize,
}

#[cfg(unix)]
unsafe impl Send for MmapSlice {}
#[cfg(unix)]
unsafe impl Sync for MmapSlice {}

#[cfg(unix)]
impl MmapSlice {
    fn open(path: &Path) -> Option<Self> {
        use std::os::fd::AsRawFd as _;
        let file = std::fs::File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if !(12..=(64 << 20)).contains(&len) {
            return None;
        }
        // SAFETY: read-only private mapping of an open file descriptor with validated non-zero length.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return None;
        }
        Some(Self { ptr: ptr.cast::<u8>(), len })
    }

    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `ptr` is valid for `len` bytes for the lifetime of `self`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

#[cfg(unix)]
impl Drop for MmapSlice {
    fn drop(&mut self) {
        // SAFETY: `ptr` and `len` came from `libc::mmap`.
        unsafe {
            libc::munmap(self.ptr.cast_mut().cast(), self.len);
        }
    }
}

#[cfg(unix)]
struct MmapIconCache {
    theme_idx: usize,
    data: MmapSlice,
    hash_offset: usize,
    n_buckets: u32,
    /// Indexed by GTK cache directory index -> `Some(Dir)` if the dir is non-symbolic in `index.theme`.
    dirs: Vec<Option<Dir>>,
}

#[cfg(unix)]
fn gtk_icon_hash(name: &[u8]) -> u32 {
    let Some((&first, rest)) = name.split_first() else { return 0 };
    let mut h = first as i8 as i32 as u32;
    for &byte in rest {
        h = (h << 5).wrapping_sub(h).wrapping_add(byte as i8 as i32 as u32);
    }
    h
}

#[cfg(unix)]
fn read_be_u16(bytes: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(off..off + 2)?.try_into().ok()?))
}

#[cfg(unix)]
fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(off..off + 4)?.try_into().ok()?))
}

#[cfg(unix)]
fn read_cstr(bytes: &[u8], off: usize) -> Option<&[u8]> {
    let tail = bytes.get(off..)?;
    let end = tail.iter().position(|&b| b == 0)?;
    Some(&tail[..end])
}

#[cfg(unix)]
impl MmapIconCache {
    fn open(theme_idx: usize, root: &Path, theme_folders: &[Dir]) -> Option<Self> {
        let cache_path = root.join("icon-theme.cache");
        let cache_mtime = std::fs::metadata(&cache_path).ok()?.modified().ok()?;
        let root_mtime = std::fs::metadata(root).ok()?.modified().ok()?;
        if cache_mtime < root_mtime {
            return None;
        }
        let data = MmapSlice::open(&cache_path)?;
        let bytes = data.as_bytes();
        if read_be_u16(bytes, 0)? != 1 || read_be_u16(bytes, 2)? != 0 {
            return None;
        }
        let hash_offset = read_be_u32(bytes, 4)? as usize;
        let dir_list_offset = read_be_u32(bytes, 8)? as usize;
        let n_buckets = read_be_u32(bytes, hash_offset)?;
        if n_buckets == 0 || hash_offset.checked_add(4 + (n_buckets as usize).checked_mul(4)?)? > bytes.len() {
            return None;
        }
        let n_dirs = read_be_u32(bytes, dir_list_offset)? as usize;
        if dir_list_offset.checked_add(4 + n_dirs.checked_mul(4)?)? > bytes.len() {
            return None;
        }
        let folder_map: HashMap<&str, &Dir> = theme_folders
            .iter()
            .filter_map(|dir| Some((dir.path.to_str()?, dir)))
            .collect();
        let mut dirs = Vec::with_capacity(n_dirs);
        for i in 0..n_dirs {
            let name_off = read_be_u32(bytes, dir_list_offset + 4 + i * 4)? as usize;
            let raw = read_cstr(bytes, name_off)?;
            let dir = std::str::from_utf8(raw).ok().and_then(|rel| {
                let template = folder_map.get(rel)?;
                Some(Dir { path: root.join(rel), ..(*template).clone() })
            });
            dirs.push(dir);
        }
        Some(Self { theme_idx, data, hash_offset, n_buckets, dirs })
    }

    /// Visits every SVG/PNG match for `name` in this cache with `(theme_idx, &Dir, is_svg)`.
    fn visit<'a>(&'a self, name: &[u8], mut f: impl FnMut(usize, &'a Dir, bool)) {
        let bytes = self.data.as_bytes();
        let bucket = (gtk_icon_hash(name) % self.n_buckets) as usize;
        let Some(mut offset) = read_be_u32(bytes, self.hash_offset + 4 + bucket * 4) else { return };
        for _ in 0..4096 {
            if offset == 0xFFFF_FFFF {
                break;
            }
            let off = offset as usize;
            let (Some(chain), Some(name_off), Some(img_list_off)) = (
                read_be_u32(bytes, off),
                read_be_u32(bytes, off + 4),
                read_be_u32(bytes, off + 8),
            ) else {
                break;
            };
            if read_cstr(bytes, name_off as usize) == Some(name) {
                let Some(n_images) = read_be_u32(bytes, img_list_off as usize) else { break };
                let base = img_list_off as usize + 4;
                for j in 0..n_images as usize {
                    let entry_off = base + j * 8;
                    let (Some(dir_idx), Some(flags)) = (read_be_u16(bytes, entry_off), read_be_u16(bytes, entry_off + 2)) else {
                        break;
                    };
                    if let Some(Some(dir)) = self.dirs.get(dir_idx as usize) {
                        if flags & 2 != 0 {
                            f(self.theme_idx, dir, true);
                        }
                        if flags & 4 != 0 {
                            f(self.theme_idx, dir, false);
                        }
                    }
                }
                break;
            }
            offset = chain;
        }
    }
}

#[derive(Clone)]
struct Dir {
    path: PathBuf,
    size: u32,
    min: u32,
    max: u32,
    scale: u32,
    /// Position in `index.theme`'s directory list, which breaks ties between contexts.
    order: usize,
}

impl Dir {
    /// How far the folder's icons are from `size`: 0 when they cover it.
    fn distance(&self, size: u32) -> u32 {
        if self.min <= size && size <= self.max {
            0
        } else if size < self.min {
            self.min - size
        } else {
            size - self.max
        }
    }
}

impl IconTheme {
    /// The desktop's theme, read once per run.
    pub fn shared() -> Arc<IconTheme> {
        static THEME: OnceLock<Arc<IconTheme>> = OnceLock::new();
        THEME.get_or_init(|| Arc::new(Self::load(current_name().as_deref(), &data_dirs(), &home().join(".icons")))).clone()
    }

    /// `name` and its parents in `~/.icons` and each data dir's `icons`.
    fn load(name: Option<&str>, data: &[PathBuf], dot_icons: &Path) -> Self {
        let _span = crate::profile::span("icon theme index");
        let mut bases = vec![dot_icons.to_path_buf()];
        bases.extend(data.iter().map(|dir| dir.join("icons")));
        // (theme, its parsed directories), the theme first and hicolor last.
        let mut chain: Vec<(String, Vec<Dir>)> = Vec::new();
        let mut queue: Vec<String> = name.into_iter().map(str::to_string).collect();
        queue.insert(0, "hicolor".into());
        while let Some(theme) = queue.pop() {
            if chain.iter().any(|(seen, _)| *seen == theme) || (theme == "hicolor" && !queue.is_empty()) {
                continue;
            }
            let Some(text) = bases.iter().find_map(|base| std::fs::read_to_string(base.join(&theme).join("index.theme")).ok()) else { continue };
            // Parse index.theme once for both inheritance and directory layout.
            let ini = Ini::parse(&text);
            let parents = ini.get("Icon Theme", "Inherits");
            queue.extend(parents.split(',').map(str::trim).filter(|parent| !parent.is_empty() && *parent != "hicolor").rev().map(str::to_string));
            chain.push((theme, theme_dirs(&ini)));
        }
        // Prefer GTK's prebuilt `icon-theme.cache` when fresh; fall back to scanning
        // only theme roots that lack one.
        let mut targets: Vec<(usize, PathBuf, Dir)> = Vec::new();
        #[cfg(unix)]
        let mut caches: Vec<MmapIconCache> = Vec::new();
        for (index, (theme, theme_folders)) in chain.into_iter().enumerate() {
            for base in &bases {
                let root = base.join(&theme);
                if !root.is_dir() {
                    continue;
                }
                #[cfg(unix)]
                if let Some(cache) = MmapIconCache::open(index, &root, &theme_folders) {
                    caches.push(cache);
                    continue;
                }
                for dir in &theme_folders {
                    targets.push((index, root.join(&dir.path), dir.clone()));
                }
            }
        }
        type ScannedDir = (usize, Dir, Vec<(String, bool)>);
        let scan_dir = |index: usize, path: PathBuf, dir: Dir| -> Option<ScannedDir> {
            let entries = std::fs::read_dir(&path).ok()?;
            let mut found = Vec::new();
            for entry in entries.flatten() {
                let file = entry.file_name();
                let Some(file) = file.to_str() else { continue };
                let (stem, svg) = match file.rsplit_once('.') {
                    Some((stem, "svg")) => (stem, true),
                    Some((stem, "png")) => (stem, false),
                    _ => continue,
                };
                found.push((stem.to_string(), svg));
            }
            Some((index, Dir { path, ..dir }, found))
        };
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4));
        let scanned: Vec<ScannedDir> = if targets.len() >= 32 && threads >= 2 {
            let chunk = targets.len().div_ceil(threads);
            let mut slices: Vec<Vec<(usize, PathBuf, Dir)>> = Vec::with_capacity(threads);
            let mut iter = targets.into_iter();
            loop {
                let part: Vec<_> = iter.by_ref().take(chunk).collect();
                if part.is_empty() {
                    break;
                }
                slices.push(part);
            }
            std::thread::scope(|scope| {
                let workers: Vec<_> = slices
                    .into_iter()
                    .map(|part| {
                        scope.spawn(move || {
                            part.into_iter()
                                .filter_map(|(index, path, dir)| scan_dir(index, path, dir))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                workers.into_iter().flat_map(|worker| worker.join().unwrap_or_default()).collect()
            })
        } else {
            targets.into_iter().filter_map(|(index, path, dir)| scan_dir(index, path, dir)).collect()
        };
        let mut dirs = Vec::with_capacity(scanned.len());
        let mut names: HashMap<String, Vec<(usize, bool)>> = if scanned.is_empty() {
            HashMap::new()
        } else {
            HashMap::with_capacity(1024)
        };
        for (index, dir, found) in scanned {
            let at = dirs.len();
            for (stem, svg) in found {
                names.entry(stem).or_default().push((at, svg));
            }
            dirs.push((index, dir));
        }
        Self {
            dirs,
            names,
            #[cfg(unix)]
            caches,
            pixmaps: data.iter().map(|dir| dir.join("pixmaps")).collect(),
        }
    }

    /// The file for icon `name` drawn at `size` pixels: from the first theme of
    /// the chain that has it, the folder nearest that size, an SVG on a tie.
    pub fn find_sized(&self, name: &str, size: u32) -> Option<PathBuf> {
        type Best<'a> = ((usize, u32, bool, bool, u32, usize), &'a Path, bool);
        fn consider<'a>(best: &mut Option<Best<'a>>, theme: usize, folder: &'a Dir, svg: bool, size: u32) {
            let key = (theme, folder.distance(size), folder.scale != 1, !svg, folder.size.abs_diff(size), folder.order);
            if best.is_none_or(|(best_key, _, _)| key < best_key) {
                *best = Some((key, &folder.path, svg));
            }
        }
        let mut best: Option<Best<'_>> = None;
        if let Some(candidates) = self.names.get(name) {
            for &(dir, svg) in candidates {
                let (theme, folder) = &self.dirs[dir];
                consider(&mut best, *theme, folder, svg, size);
            }
        }
        #[cfg(unix)]
        {
            let name_bytes = name.as_bytes();
            for cache in &self.caches {
                if let Some(((best_theme, ..), _, _)) = best {
                    if cache.theme_idx > best_theme {
                        break;
                    }
                }
                cache.visit(name_bytes, |theme, folder, svg| consider(&mut best, theme, folder, svg, size));
            }
        }
        let (_, path, svg) = best?;
        Some(path.join(format!("{name}.{}", if svg { "svg" } else { "png" })))
    }

    /// The first of `names` the theme has, at `size`.
    pub fn find_first(&self, names: &[impl AsRef<str>], size: u32) -> Option<PathBuf> {
        names.iter().find_map(|name| self.find_sized(name.as_ref(), size))
    }

    /// A desktop entry's `Icon`: an absolute path, or a name to look up.
    pub fn find(&self, icon: &str) -> Option<PathBuf> {
        if icon.is_empty() {
            return None;
        }
        let as_path = Path::new(icon);
        if as_path.is_absolute() {
            return as_path.is_file().then(|| as_path.to_path_buf());
        }
        self.find_sized(icon, APP_SIZE).or_else(|| {
            self.pixmaps.iter().find_map(|dir| ["png", "svg"].iter().map(|extension| dir.join(format!("{icon}.{extension}"))).find(|path| path.is_file()))
        })
    }
}

/// The folders of a theme's `index.theme`, except symbolic ones: those are
/// single-colour glyphs meant to be recoloured.
fn theme_dirs(index: &Ini) -> Vec<Dir> {
    let listed = index.get("Icon Theme", "Directories").to_string() + "," + index.get("Icon Theme", "ScaledDirectories");
    listed
        .split(',')
        .map(str::trim)
        .filter(|path| !path.is_empty() && !path.contains("symbolic"))
        .enumerate()
        .filter_map(|(order, path)| {
            let number = |name: &str| index.get(path, name).parse::<u32>().ok();
            let size = number("Size")?;
            let threshold = number("Threshold").unwrap_or(2);
            let (min, max) = match index.get(path, "Type") {
                "Fixed" => (size, size),
                "Scalable" => (number("MinSize").unwrap_or(size), number("MaxSize").unwrap_or(size)),
                _ => (size.saturating_sub(threshold), size + threshold),
            };
            Some(Dir { path: PathBuf::from(path), size, min, max, scale: number("Scale").unwrap_or(1), order })
        })
        .collect()
}

/// A desktop-style file, parsed once: hicolor's index has hundreds of sections.
struct Ini<'a>(HashMap<&'a str, HashMap<&'a str, &'a str>>);

impl<'a> Ini<'a> {
    fn parse(text: &'a str) -> Self {
        let mut sections: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
        let mut section = "";
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                section = name;
            } else if let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with('#')) {
                sections.entry(section).or_default().entry(key.trim()).or_insert(value.trim());
            }
        }
        Self(sections)
    }

    /// `key` in `[section]`, or "".
    fn get(&self, section: &str, key: &str) -> &'a str {
        self.0.get(section).and_then(|keys| keys.get(key)).copied().unwrap_or("")
    }
}

/// The theme name: from the settings portal, which every desktop's portal
/// backend answers, else GTK's and KDE's settings files.
#[cfg(windows)]
fn current_name() -> Option<String> { None }

#[cfg(target_os = "linux")]
fn current_name() -> Option<String> {
    portal_name().or_else(|| {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home().join(".config"));
        let read = |file: &str, section: &str, name: &str| {
            std::fs::read_to_string(config.join(file)).ok().map(|text| Ini::parse(&text).get(section, name).to_string()).filter(|value| !value.is_empty())
        };
        read("gtk-4.0/settings.ini", "Settings", "gtk-icon-theme-name")
            .or_else(|| read("gtk-3.0/settings.ini", "Settings", "gtk-icon-theme-name"))
            .or_else(|| read("kdeglobals", "Icons", "Theme"))
    })
}

#[cfg(target_os = "linux")]
fn portal_name() -> Option<String> {
    let connection = zbus::blocking::connection::Builder::session().ok()?.method_timeout(Duration::from_secs(1)).build().ok()?;
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.gnome.desktop.interface", "icon-theme"),
        )
        .ok()?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    String::try_from(value).ok().filter(|name| !name.is_empty())
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn data_dirs() -> Vec<PathBuf> {
    let home_data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home().join(".local/share"));
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|value| !value.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(home_data).chain(system.split(':').map(PathBuf::from).filter(|path| path.is_absolute())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_finds_its_own_icon_before_a_parent_and_hicolor() {
        let root = std::env::temp_dir().join(format!("boxbox-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "icons/Child/index.theme",
            "[Icon Theme]\nInherits=Parent\nDirectories=16x16/apps,48x48/apps\n[16x16/apps]\nSize=16\nContext=Applications\nType=Fixed\n[48x48/apps]\nSize=48\nContext=Applications\nType=Fixed\n",
        );
        write("icons/Child/16x16/apps/editor.svg", "");
        write("icons/Child/48x48/apps/editor.svg", "");
        write("icons/Parent/index.theme", "[Icon Theme]\nDirectories=scalable/apps\n[scalable/apps]\nSize=48\nType=Scalable\nMinSize=8\nMaxSize=512\nContext=Applications\n");
        write("icons/Parent/scalable/apps/player.svg", "");
        write("icons/hicolor/index.theme", "[Icon Theme]\nDirectories=48x48/apps\n[48x48/apps]\nSize=48\nContext=Applications\nType=Threshold\n");
        write("icons/hicolor/48x48/apps/editor.png", "");
        write("icons/hicolor/48x48/apps/legacy.png", "");
        write("pixmaps/old.xpm.png", "");

        let theme = IconTheme::load(Some("Child"), &[root.clone()], &root.join("none"));
        let found = |name: &str| theme.find(name).map(|path| path.strip_prefix(&root).unwrap().to_path_buf());
        assert_eq!(found("editor"), Some(PathBuf::from("icons/Child/48x48/apps/editor.svg")));
        assert_eq!(found("player"), Some(PathBuf::from("icons/Parent/scalable/apps/player.svg")));
        assert_eq!(found("legacy"), Some(PathBuf::from("icons/hicolor/48x48/apps/legacy.png")));
        assert_eq!(found("old.xpm"), Some(PathBuf::from("pixmaps/old.xpm.png")));
        assert_eq!(found("missing"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn gtk_icon_cache_finds_same_icon_without_scanning_dirs() {
        let root = std::env::temp_dir().join(format!("boxbox-icon-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme_dir = root.join("icons/Cached");
        std::fs::create_dir_all(&theme_dir).unwrap();
        std::fs::write(
            theme_dir.join("index.theme"),
            "[Icon Theme]\nDirectories=16x16/apps,48x48/apps\n[16x16/apps]\nSize=16\nType=Fixed\n[48x48/apps]\nSize=48\nType=Fixed\n",
        )
        .unwrap();
        // Build a minimal valid GTK icon-theme.cache v1.0 with 1 bucket and 1 icon ("editor") in both dirs.
        let mut cache = Vec::new();
        let hash_off = 12u32;
        let bucket_off = hash_off + 8; // 1 bucket
        let entry_off = bucket_off; // 12 bytes
        let img_list_off = entry_off + 12; // 4 + 2*8 = 20 bytes
        let dir_list_off = img_list_off + 20; // 4 + 2*4 = 12 bytes
        let str_dir0 = dir_list_off + 12;
        let d0 = b"16x16/apps\0";
        let str_dir1 = str_dir0 + d0.len() as u32;
        let d1 = b"48x48/apps\0";
        let str_name = str_dir1 + d1.len() as u32;
        let nm = b"editor\0";
        cache.extend_from_slice(&1u16.to_be_bytes());
        cache.extend_from_slice(&0u16.to_be_bytes());
        cache.extend_from_slice(&hash_off.to_be_bytes());
        cache.extend_from_slice(&dir_list_off.to_be_bytes());
        // hash table: 1 bucket -> entry_off
        cache.extend_from_slice(&1u32.to_be_bytes());
        cache.extend_from_slice(&entry_off.to_be_bytes());
        // entry: chain=NONE, name=str_name, img_list=img_list_off
        cache.extend_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
        cache.extend_from_slice(&str_name.to_be_bytes());
        cache.extend_from_slice(&img_list_off.to_be_bytes());
        // image list: 2 entries (dir 0 PNG=4, dir 1 SVG=2)
        cache.extend_from_slice(&2u32.to_be_bytes());
        cache.extend_from_slice(&0u16.to_be_bytes());
        cache.extend_from_slice(&4u16.to_be_bytes());
        cache.extend_from_slice(&0u32.to_be_bytes());
        cache.extend_from_slice(&1u16.to_be_bytes());
        cache.extend_from_slice(&2u16.to_be_bytes());
        cache.extend_from_slice(&0u32.to_be_bytes());
        // dir list
        cache.extend_from_slice(&2u32.to_be_bytes());
        cache.extend_from_slice(&str_dir0.to_be_bytes());
        cache.extend_from_slice(&str_dir1.to_be_bytes());
        cache.extend_from_slice(d0);
        cache.extend_from_slice(d1);
        cache.extend_from_slice(nm);
        std::fs::write(theme_dir.join("icon-theme.cache"), &cache).unwrap();

        let theme = IconTheme::load(Some("Cached"), std::slice::from_ref(&root), &root.join("none"));
        assert_eq!(theme.caches.len(), 1);
        assert!(theme.names.is_empty());
        assert_eq!(
            theme.find_sized("editor", 48).map(|p| p.strip_prefix(&root).unwrap().to_path_buf()),
            Some(PathBuf::from("icons/Cached/48x48/apps/editor.svg"))
        );
        assert_eq!(
            theme.find_sized("editor", 16).map(|p| p.strip_prefix(&root).unwrap().to_path_buf()),
            Some(PathBuf::from("icons/Cached/16x16/apps/editor.png"))
        );
        assert_eq!(theme.find_sized("missing", 48), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
