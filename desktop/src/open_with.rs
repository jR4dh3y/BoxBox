//! Open With: the apps that can open a file, from XDG desktop entries and
//! `mimeapps.list`, as `backend/internal/service/desktop_apps.go` lists them
//! for the web app. Recommended apps come first (the default, then added
//! associations, then entries registering the type); every other visible app
//! that takes a file follows. Launching and defaults go through GIO, as the
//! desktop's own file manager does. Everything here blocks on the filesystem
//! or a process, so it runs off the UI thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::{bail, Context as _, Result};

use crate::icon_theme::IconTheme;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// The desktop file ID, such as `org.gnome.TextEditor.desktop`.
    pub id: String,
    pub name: String,
    pub icon: Option<PathBuf>,
    pub is_default: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Apps {
    pub mime_type: String,
    pub recommended: Vec<App>,
    pub other: Vec<App>,
}

#[derive(Clone)]
struct Entry {
    app: App,
    /// The `Icon` key; `list` looks up only the apps it returns.
    icon: String,
    path: PathBuf,
    mime_types: Vec<String>,
    /// Handler-only entries are offered when associated, never in the full list.
    no_display: bool,
    accepts_files: bool,
}

fn home_dir(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")).join(fallback))
}

fn search_dirs(variable: &str, fallback: &str) -> Vec<PathBuf> {
    let value = std::env::var(variable).unwrap_or_else(|_| fallback.to_string());
    value.split(':').map(PathBuf::from).filter(|path| path.is_absolute()).collect()
}

fn unique(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths.into_iter().filter(|path| seen.insert(path.clone())).collect()
}

pub(crate) fn application_dirs() -> Vec<PathBuf> {
    let data_home = home_dir("XDG_DATA_HOME", ".local/share");
    unique(
        std::iter::once(data_home.join("applications"))
            .chain(search_dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share").into_iter().map(|dir| dir.join("applications"))),
    )
}

fn mimeapps_files() -> Vec<PathBuf> {
    let desktops: Vec<String> = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(str::to_lowercase)
        .filter(|desktop| !desktop.is_empty() && !desktop.contains(['/', '\\', '\0']))
        .collect();
    let dirs = std::iter::once(home_dir("XDG_CONFIG_HOME", ".config"))
        .chain(search_dirs("XDG_CONFIG_DIRS", "/etc/xdg"))
        .chain(application_dirs());
    unique(dirs.flat_map(|dir| {
        desktops.iter().map(|desktop| dir.join(format!("{desktop}-mimeapps.list"))).chain(std::iter::once(dir.join("mimeapps.list"))).collect::<Vec<_>>()
    }))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.contains(['/', '\\', '\0', '\r', '\n', ';']) && id.ends_with(".desktop")
}

pub(crate) fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// GIO refuses an Exec line it cannot split: an open quote or a trailing escape.
fn valid_exec(exec: &str) -> bool {
    let bytes = exec.as_bytes();
    let mut quote = 0u8;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if quote == b'\'' {
            if byte == b'\'' {
                quote = 0;
            }
        } else if byte == b'\\' {
            if index + 1 >= bytes.len() {
                return false;
            }
            index += 1;
        } else if byte == b'"' || byte == b'\'' {
            if quote == byte {
                quote = 0;
            } else if quote == 0 {
                quote = byte;
            }
        }
        index += 1;
    }
    quote == 0 && !exec.trim().is_empty()
}

/// Whether GIO passes the opened file to the command.
fn exec_accepts_files(exec: &str) -> bool {
    let exec = exec.replace("%%", "");
    ["%f", "%F", "%u", "%U"].iter().any(|code| exec.contains(code))
}

fn in_path(program: &str, path_dirs: &[PathBuf]) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    path_dirs.iter().any(|dir| dir.join(program).is_file())
}

/// Parses one entry without allocating a map for the dozens of localized keys.
/// `Err` hides it from lower-priority directories too, as `Hidden=true` does.
fn read_entry(path: &Path, id: &str, path_dirs: &[PathBuf]) -> Option<Result<Entry, ()>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut hidden = false;
    let mut entry_type: Option<&str> = None;
    let mut exec_raw: Option<&str> = None;
    let mut dbus = false;
    let mut try_exec_raw: Option<&str> = None;
    let mut name_raw: Option<&str> = None;
    let mut icon_raw: Option<&str> = None;
    let mut mime_raw: Option<&str> = None;
    let mut no_display = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "Hidden" => hidden = value == "true",
            "Type" => entry_type = Some(value),
            "Exec" => exec_raw = Some(value),
            "DBusActivatable" => dbus = value == "true",
            "TryExec" => try_exec_raw = Some(value),
            "Name" => name_raw = Some(value),
            "Icon" => icon_raw = Some(value),
            "MimeType" => mime_raw = Some(value),
            "NoDisplay" => no_display = value == "true",
            _ => {}
        }
    }
    if hidden {
        return Some(Err(()));
    }
    if entry_type != Some("Application") {
        return None;
    }
    let exec = exec_raw.map(unescape).unwrap_or_default();
    if (exec.is_empty() && !dbus) || (!exec.is_empty() && !valid_exec(&exec)) {
        return None;
    }
    if let Some(try_exec) = try_exec_raw.map(unescape).filter(|s| !s.is_empty()) {
        if !in_path(&try_exec, path_dirs) {
            return None;
        }
    }
    let name = name_raw
        .map(unescape)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.trim_end_matches(".desktop").to_string());
    let icon = icon_raw.map(unescape).unwrap_or_default();
    let mime_types = mime_raw
        .map(unescape)
        .map(|s| s.split(';').map(str::trim).filter(|m| !m.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    Some(Ok(Entry {
        app: App { id: id.to_string(), name, icon: None, is_default: false },
        icon,
        path: path.to_path_buf(),
        mime_types,
        no_display,
        accepts_files: dbus || exec_accepts_files(&exec),
    }))
}

type Installed = Option<(Vec<Option<SystemTime>>, Arc<HashMap<String, Entry>>)>;
static INSTALLED: Mutex<Installed> = Mutex::new(None);

/// The installed apps. Installing, removing or replacing an app's file changes
/// its folder's modification time, so the folders' times tell when to read again.
/// An app's file edited in place does not; `forget_installed` covers that.
fn installed() -> Arc<HashMap<String, Entry>> {
    let stamps: Vec<_> = application_dirs().iter().map(|dir| std::fs::metadata(dir).and_then(|metadata| metadata.modified()).ok()).collect();
    let mut cache = INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match &*cache {
        Some((read, entries)) if *read == stamps => entries.clone(),
        _ => {
            let entries = Arc::new(read_installed());
            *cache = Some((stamps, entries.clone()));
            entries
        }
    }
}

/// Reads the apps again on next use, after one of their files changed.
pub fn forget_installed() {
    *INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

/// Reads the app list and the icon theme off the UI thread at startup, so the
/// first item menu lists its apps.
pub fn warm() {
    let _span = crate::profile::span("open with warm");
    installed();
    IconTheme::shared();
}

fn read_installed() -> HashMap<String, Entry> {
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let mut entries = HashMap::new();
    let mut seen = HashSet::new();
    for root in application_dirs() {
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(children) = std::fs::read_dir(&dir) else { continue };
            for child in children.flatten() {
                let path = child.path();
                let Ok(kind) = child.file_type() else { continue };
                if kind.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|extension| extension != "desktop") {
                    continue;
                }
                let Ok(relative) = path.strip_prefix(&root) else { continue };
                let id = relative.to_string_lossy().replace('/', "-");
                if !valid_id(&id) || !seen.insert(id.clone()) {
                    continue;
                }
                if let Some(Ok(entry)) = read_entry(&path, &id, &path_dirs) {
                    entries.insert(id, entry);
                }
            }
        }
    }
    entries
}

#[derive(Clone, Default)]
struct Associations {
    defaults: Vec<String>,
    added: Vec<String>,
    removed: HashSet<String>,
}

struct CachedMimeApps {
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    map: Arc<HashMap<String, Associations>>,
}

static MIMEAPPS: Mutex<Option<CachedMimeApps>> = Mutex::new(None);

fn drop_cached(cache: &Mutex<Option<CachedMimeApps>>) {
    *cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

/// Drops cached association lists. The watcher calls this because a replaced
/// `mimeapps.list` can keep the modification time the cache uses as its stamp.
pub fn forget_associations() {
    drop_cached(&MIMEAPPS);
}

fn all_associations() -> Arc<HashMap<String, Associations>> {
    associations_for(&mimeapps_files(), &MIMEAPPS)
}

fn associations_for(
    files: &[PathBuf],
    cache: &Mutex<Option<CachedMimeApps>>,
) -> Arc<HashMap<String, Associations>> {
    let mut cache = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let stamps: Vec<_> = files
        .iter()
        .map(|path| (path.clone(), std::fs::metadata(path).and_then(|m| m.modified()).ok()))
        .collect();
    match &*cache {
        Some(cached) if cached.stamps == stamps => cached.map.clone(),
        _ => {
            let mut map: HashMap<String, Associations> = HashMap::new();
            let mut complete = true;
            for (path, stamp) in &stamps {
                if stamp.is_none() {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(path) else {
                    complete = false;
                    continue;
                };
                let mut section = "";
                for line in text.lines().map(str::trim) {
                    if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                        section = name;
                        continue;
                    }
                    let Some((key, value)) = line.split_once('=') else { continue };
                    let mime = key.trim();
                    if mime.is_empty() {
                        continue;
                    }
                    let ids: Vec<String> = value.split(';').map(str::trim).filter(|id| valid_id(id)).map(str::to_string).collect();
                    if ids.is_empty() {
                        continue;
                    }
                    match section {
                        "Default Applications" => {
                            let entry = map.entry(mime.to_string()).or_default();
                            if entry.defaults.is_empty() {
                                entry.defaults = ids;
                            }
                        }
                        "Added Associations" => map.entry(mime.to_string()).or_default().added.extend(ids),
                        "Removed Associations" => map.entry(mime.to_string()).or_default().removed.extend(ids),
                        _ => {}
                    }
                }
            }
            let map = Arc::new(map);
            *cache = complete.then(|| CachedMimeApps { stamps, map: map.clone() });
            map
        }
    }
}

fn registers(mime_types: &[String], mime_type: &str) -> bool {
    mime_types.iter().any(|candidate| {
        candidate == mime_type || candidate.strip_suffix('*').is_some_and(|prefix| prefix.ends_with('/') && mime_type.starts_with(prefix))
    })
}

fn by_name(entries: &HashMap<String, Entry>, ids: &mut [String]) {
    ids.sort_by(|left, right| {
        let names = |id: &String| entries[id].app.name.to_lowercase();
        names(left).cmp(&names(right)).then_with(|| left.cmp(right))
    });
}

/// The type from the name when a glob gives one, which is what GIO uses then,
/// else GIO's, which reads the content.
fn content_type(path: &Path) -> Result<String> {
    if let Some(mime) = crate::local::mime::from_name(path) {
        return Ok(mime);
    }
    let output = Command::new("gio")
        .args(["info", "--attributes=standard::content-type"])
        .arg(path)
        .output()
        .context("GIO is needed to tell the file's type")?;
    if !output.status.success() {
        bail!("GIO could not inspect {}", path.display());
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.trim().strip_prefix("standard::content-type:"))
        .map(|value| value.trim().split(';').next().unwrap_or("").trim().to_string())
        .filter(|mime| mime.contains('/'))
        .context("GIO returned no content type")
}

fn recommended_ids(mime_type: &str, entries: &HashMap<String, Entry>) -> (Vec<String>, Option<String>) {
    let map = all_associations();
    let empty = Associations::default();
    let found = map.get(mime_type).unwrap_or(&empty);
    let usable = |id: &String| entries.get(id).is_some_and(|entry| entry.accepts_files);
    let mut ordered: Vec<String> = Vec::new();
    let push = |id: &String, ordered: &mut Vec<String>| {
        if usable(id) && !ordered.contains(id) {
            ordered.push(id.clone());
        }
    };
    for id in &found.defaults {
        push(id, &mut ordered);
    }
    for id in found.added.iter().filter(|id| !found.removed.contains(*id)) {
        push(id, &mut ordered);
    }
    let mut matching: Vec<String> = entries
        .iter()
        .filter(|(id, entry)| !found.removed.contains(*id) && registers(&entry.mime_types, mime_type))
        .map(|(id, _)| id.clone())
        .collect();
    by_name(entries, &mut matching);
    for id in &matching {
        push(id, &mut ordered);
    }
    let default = found.defaults.iter().find(|id| usable(id)).cloned();
    (ordered, default)
}

fn list_for(mime_type: &str, entries: &HashMap<String, Entry>) -> Apps {
    let (ordered, default) = recommended_ids(mime_type, entries);
    let recommended: Vec<App> = ordered
        .iter()
        .map(|id| App { is_default: Some(id) == default.as_ref(), ..entries[id].app.clone() })
        .collect();
    let mut other: Vec<String> = entries
        .iter()
        .filter(|(id, entry)| !ordered.contains(*id) && !entry.no_display && entry.accepts_files)
        .map(|(id, _)| id.clone())
        .collect();
    by_name(entries, &mut other);
    Apps { mime_type: mime_type.to_string(), recommended, other: other.iter().map(|id| entries[id].app.clone()).collect() }
}

/// The apps that can open `path`.
pub fn list(path: &Path) -> Result<Apps> {
    let _list = crate::profile::span("open with list");
    let mime_type = content_type(path)?;
    let entries = installed();
    let mut apps = list_for(&mime_type, &entries);
    let _span = crate::profile::span("open with icons");
    let theme = IconTheme::shared();
    for app in apps.recommended.iter_mut().chain(&mut apps.other) {
        app.icon = theme.find(&entries[&app.id].icon);
    }
    Ok(apps)
}

/// The recommended apps alone, the default first, for the item menu: it looks
/// up icons for these only.
pub fn recommended(path: &Path) -> Result<Vec<App>> {
    let _span = crate::profile::span("open with recommended");
    let mime_type = content_type(path)?;
    let entries = installed();
    let (ordered, default) = recommended_ids(&mime_type, &entries);
    let theme = IconTheme::shared();
    let apps = ordered
        .iter()
        .map(|id| {
            let entry = &entries[id];
            App { is_default: Some(id) == default.as_ref(), icon: theme.find(&entry.icon), ..entry.app.clone() }
        })
        .collect();
    Ok(apps)
}

/// The icon of the app that opens files of `mime_type`, as Windows and File
/// Pilot draw files: the default, else the first recommended app, which is the
/// one GIO would launch.
pub fn default_app_icon(mime_type: &str, size: u32) -> Option<PathBuf> {
    let entries = installed();
    let map = all_associations();
    let empty = Associations::default();
    let found = map.get(mime_type).unwrap_or(&empty);
    let usable = |id: &String| entries.get(id).filter(|entry| entry.accepts_files);
    if let Some(entry) = found.defaults.iter().find_map(usable) {
        return icon_file(&entry.icon, size);
    }
    if let Some(entry) = found.added.iter().filter(|id| !found.removed.contains(*id)).find_map(usable) {
        return icon_file(&entry.icon, size);
    }
    let best = entries
        .iter()
        .filter(|(id, entry)| entry.accepts_files && !found.removed.contains(*id) && registers(&entry.mime_types, mime_type))
        .min_by(|(left_id, left), (right_id, right)| {
            left.app.name.to_lowercase().cmp(&right.app.name.to_lowercase()).then_with(|| left_id.cmp(right_id))
        })?
        .1;
    icon_file(&best.icon, size)
}

/// An entry's `Icon` key as a file, nearest `size`.
fn icon_file(icon: &str, size: u32) -> Option<PathBuf> {
    let theme = IconTheme::shared();
    match Path::new(icon).is_absolute() {
        true => theme.find(icon),
        false => theme.find_sized(icon, size).or_else(|| theme.find(icon)),
    }
}

/// The installed app a portal caller names by its app ID, the desktop file ID
/// without `.desktop`, with its icon nearest `size`.
pub fn app_by_id(app_id: &str, size: u32) -> Option<App> {
    let entries = installed();
    let id = format!("{app_id}.desktop");
    let entry = entries.get(&id).or_else(|| entries.values().find(|entry| entry.app.id.eq_ignore_ascii_case(&id)))?;
    Some(App { icon: icon_file(&entry.icon, size), ..entry.app.clone() })
}

/// Opens `path` in the app, which must be one `list` offers for it.
pub fn launch(path: &Path, app_id: &str, make_default: bool) -> Result<()> {
    let mime_type = content_type(path)?;
    let entries = installed();
    let apps = list_for(&mime_type, &entries);
    if !apps.recommended.iter().chain(&apps.other).any(|app| app.id == app_id) {
        bail!("that app cannot open this file");
    }
    let entry = &entries[app_id];
    let status = Command::new("gio").arg("launch").arg(&entry.path).arg(path).status().context("could not start GIO")?;
    if !status.success() {
        bail!("{} did not start", entry.app.name);
    }
    if make_default {
        let status = Command::new("gio").args(["mime", &mime_type, app_id]).status().context("could not start GIO")?;
        if !status.success() {
            bail!("could not make {} the default for {mime_type}", entry.app.name);
        }
    }
    Ok(())
}

/// `filterOpenWithChoices`: search covers both groups, by name or ID.
pub fn filter(apps: &Apps, search: &str) -> (Vec<App>, Vec<App>) {
    let query = search.trim().to_lowercase();
    let matches = |app: &&App| query.is_empty() || app.name.to_lowercase().contains(&query) || app.id.to_lowercase().contains(&query);
    (apps.recommended.iter().filter(matches).cloned().collect(), apps.other.iter().filter(matches).cloned().collect())
}

/// `initialOpenWithChoice`: the default, else the first recommended app.
pub fn initial_choice(apps: &Apps) -> Option<String> {
    apps.recommended.iter().find(|app| app.is_default).or(apps.recommended.first()).map(|app| app.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str, mime: &[&str], accepts: bool, no_display: bool) -> (String, Entry) {
        (
            id.to_string(),
            Entry {
                app: App { id: id.into(), name: name.into(), icon: None, is_default: false },
                icon: String::new(),
                path: PathBuf::from(format!("/apps/{id}")),
                mime_types: mime.iter().map(|mime| mime.to_string()).collect(),
                no_display,
                accepts_files: accepts,
            },
        )
    }

    #[test]
    fn registered_apps_lead_and_the_rest_follow_by_name() {
        let entries: HashMap<_, _> = [
            entry("b.desktop", "Beta", &["text/plain"], true, false),
            entry("a.desktop", "Alpha", &["text/*"], true, false),
            entry("z.desktop", "Zed", &[], true, false),
            entry("h.desktop", "Handler", &[], true, true),
            entry("n.desktop", "No files", &["text/plain"], false, false),
        ]
        .into_iter()
        .collect();
        let apps = list_for("text/plain", &entries);
        let names = |apps: &[App]| apps.iter().map(|app| app.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&apps.recommended), ["Alpha", "Beta"]);
        assert_eq!(names(&apps.other), ["Zed"]);
    }

    #[test]
    fn failed_reads_are_retried_at_the_same_mtime() {
        let root = std::env::temp_dir().join(format!("boxbox-mimeapps-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("mimeapps.list");
        std::fs::write(&path, [0xff]).unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        let paths = [path.clone()];
        let cache = Mutex::new(None);
        assert!(associations_for(&paths, &cache).is_empty());

        std::fs::write(&path, "[Default Applications]\ntext/plain=editor.desktop;").unwrap();
        std::fs::File::open(&path).unwrap().set_modified(modified).unwrap();
        let found = associations_for(&paths, &cache);
        assert_eq!(found["text/plain"].defaults, ["editor.desktop"]);
        assert!(Arc::ptr_eq(&found, &associations_for(&paths, &cache)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_replaced_list_is_reread_after_the_cache_is_dropped() {
        let root = std::env::temp_dir().join(format!("boxbox-mimeapps-refresh-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("mimeapps.list");
        std::fs::write(&path, "[Default Applications]\ntext/plain=old.desktop;\n").unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        let paths = [path.clone()];
        let cache = Mutex::new(None);
        assert_eq!(associations_for(&paths, &cache)["text/plain"].defaults, ["old.desktop"]);

        std::fs::write(&path, "[Default Applications]\ntext/plain=new.desktop;\n").unwrap();
        std::fs::File::open(&path).unwrap().set_modified(modified).unwrap();
        assert_eq!(associations_for(&paths, &cache)["text/plain"].defaults, ["old.desktop"]);
        drop_cached(&cache);
        assert_eq!(associations_for(&paths, &cache)["text/plain"].defaults, ["new.desktop"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exec_lines_follow_gio() {
        assert!(exec_accepts_files("gedit %U"));
        assert!(!exec_accepts_files("app %%f"));
        assert!(valid_exec("sh -c 'echo \"hi\"' %f"));
        assert!(!valid_exec("app \"open"));
        assert!(!valid_exec("app \\"));
        assert_eq!(unescape("a\\sb\\\\c"), "a b\\c");
    }
}
