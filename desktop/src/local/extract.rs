//! Extract and Extract to…, as Nautilus does them through gnome-autoar:
//! libarchive, the system's archive library, opened at run time, reads every
//! format it knows (ZIP, 7z, RAR, tar and its compressions, ISO, cpio…).
//! Entries are written into a private folder beside the result first. Then a
//! lone top-level item takes its own name and several go into a folder named
//! after the archive, numbered when the name is taken, so nothing is
//! overwritten. An entry whose path leads out of the archive stops the
//! extraction, and what was written is removed. A lone compressed file
//! (`notes.txt.gz`) is decompressed to the name without its suffix.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{anyhow, bail, Context as _, Result};

use super::copy;
use crate::library::functions;

functions! {
    struct LibArchive {
        archive_read_new: fn() -> *mut c_void,
        archive_read_support_filter_all: fn(*mut c_void) -> c_int,
        archive_read_support_format_all: fn(*mut c_void) -> c_int,
        archive_read_support_format_raw: fn(*mut c_void) -> c_int,
        archive_read_open_filename: fn(*mut c_void, *const c_char, usize) -> c_int,
        archive_read_next_header: fn(*mut c_void, *mut *mut c_void) -> c_int,
        archive_read_data_block: fn(*mut c_void, *mut *const c_void, *mut usize, *mut i64) -> c_int,
        archive_read_free: fn(*mut c_void) -> c_int,
        archive_write_disk_new: fn() -> *mut c_void,
        archive_write_disk_set_options: fn(*mut c_void, c_int) -> c_int,
        archive_write_header: fn(*mut c_void, *mut c_void) -> c_int,
        archive_write_data_block: fn(*mut c_void, *const c_void, usize, i64) -> isize,
        archive_write_finish_entry: fn(*mut c_void) -> c_int,
        archive_write_free: fn(*mut c_void) -> c_int,
        archive_error_string: fn(*mut c_void) -> *const c_char,
        archive_filter_bytes: fn(*mut c_void, c_int) -> i64,
        archive_entry_pathname: fn(*mut c_void) -> *const c_char,
        archive_entry_pathname_utf8: fn(*mut c_void) -> *const c_char,
        archive_entry_set_pathname: fn(*mut c_void, *const c_char),
        archive_entry_hardlink: fn(*mut c_void) -> *const c_char,
        archive_entry_set_hardlink: fn(*mut c_void, *const c_char),
    }
}

const OK: c_int = 0;
const EOF: c_int = 1;
const WARN: c_int = -20;
/// The archive's dates, never its owner or set-id bits, nothing through a
/// link, nothing with `..`, and nothing over what is there.
const OPTIONS: c_int = 0x0004 | 0x0100 | 0x0200 | 0x0008;
const BLOCK: usize = 64 << 10;

fn library() -> Result<&'static LibArchive> {
    static LIBRARY: OnceLock<Result<LibArchive, String>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| LibArchive::load(&["libarchive.so.13", "libarchive.so"]))
        .as_ref()
        .map_err(|error| anyhow!("Extracting needs libarchive (libarchive13): {error}"))
}

/// Whether this system can extract archives.
pub(crate) fn available() -> bool {
    library().is_ok()
}

/// An archive object, freed once.
struct Handle {
    library: &'static LibArchive,
    archive: *mut c_void,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
}

impl Handle {
    fn error(&self, doing: &str) -> anyhow::Error {
        // SAFETY: a live archive; the message belongs to it and is copied here.
        let message = unsafe { (self.library.archive_error_string)(self.archive) };
        if message.is_null() {
            anyhow!("cannot {doing}")
        } else {
            // SAFETY: a NUL-terminated string libarchive keeps until the next call.
            anyhow!("cannot {doing}: {}", unsafe { CStr::from_ptr(message) }.to_string_lossy())
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: made by libarchive's `_new`, freed once.
        unsafe { (self.free)(self.archive) };
    }
}

/// `name` from an archive as a path under its folder: leading slashes go, as
/// tar drops them, and one that climbs out with `..` is refused.
fn confined(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for component in Path::new(name.trim_start_matches('/')).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// A single compressed file rather than an archive: `.gz` and the like, not after `.tar`.
fn compressed_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some((rest, suffix)) = lower.rsplit_once('.') else { return false };
    matches!(suffix, "gz" | "bz2" | "xz" | "zst" | "lz" | "lzma" | "z") && !rest.ends_with(".tar") && !rest.is_empty()
}

/// The name a lone item or the folder for several takes: `archive.tar.gz` gives `archive`.
pub(crate) fn stem(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    for suffix in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.lz", ".tar.lzma", ".tar.z"] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return &name[..name.len() - suffix.len()];
        }
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// Extracts `archive` into `folder`; returns what it made there.
pub(super) fn extract(archive: &Path, folder: &Path) -> Result<PathBuf> {
    let library = library()?;
    let name = archive.file_name().context("the archive has no name")?.to_string_lossy().into_owned();
    crate::progress::add_total(fs::metadata(archive).map(|metadata| metadata.len()).unwrap_or(0));
    let staging = copy::create_temp_dir(folder, "extract")?;
    let raw = compressed_file(&name).then(|| stem(&name));
    let result = unpack(library, archive, &staging, raw).and_then(|()| settle(&staging, folder, stem(&name)));
    let _ = fs::remove_dir_all(&staging);
    result.with_context(|| format!("Could not extract {name}"))
}

/// Writes the archive's entries under `into`; `raw` names the one file a lone compressed file holds.
fn unpack(library: &'static LibArchive, archive: &Path, into: &Path, raw: Option<&str>) -> Result<()> {
    // SAFETY: plain constructors; null is checked before use.
    let (reader, writer) = unsafe { ((library.archive_read_new)(), (library.archive_write_disk_new)()) };
    if reader.is_null() || writer.is_null() {
        bail!("not enough memory");
    }
    let reader = Handle { library, archive: reader, free: library.archive_read_free };
    let writer = Handle { library, archive: writer, free: library.archive_write_free };
    let path = CString::new(archive.as_os_str().as_bytes()).context("the path holds a NUL byte")?;
    // SAFETY: live objects and a NUL-terminated path.
    unsafe {
        (library.archive_read_support_filter_all)(reader.archive);
        if raw.is_some() {
            (library.archive_read_support_format_raw)(reader.archive);
        } else {
            (library.archive_read_support_format_all)(reader.archive);
        }
        (library.archive_write_disk_set_options)(writer.archive, OPTIONS);
        if (library.archive_read_open_filename)(reader.archive, path.as_ptr(), BLOCK) != OK {
            return Err(reader.error("read it"));
        }
    }
    let mut read = 0i64;
    loop {
        crate::progress::check()?;
        let mut entry = std::ptr::null_mut();
        // SAFETY: an open reader; the entry belongs to it until the next header.
        match unsafe { (library.archive_read_next_header)(reader.archive, &mut entry) } {
            EOF => return Ok(()),
            OK | WARN => {}
            _ => return Err(reader.error("read it")),
        }
        let name = match raw {
            Some(stem) => stem.to_string(),
            None => entry_name(library, entry).context("an item in it has no name")?,
        };
        let relative = confined(&name).with_context(|| format!("“{name}” would be written outside the folder"))?;
        let target = CString::new(into.join(relative).as_os_str().as_bytes())?;
        // SAFETY: a live entry and a NUL-terminated path, which libarchive copies.
        unsafe { (library.archive_entry_set_pathname)(entry, target.as_ptr()) };
        // A hard link names another item of the archive, which moves with it.
        // SAFETY: a live entry; the string is copied before the entry changes.
        let link = unsafe { (library.archive_entry_hardlink)(entry) };
        if !link.is_null() {
            // SAFETY: a NUL-terminated string the entry owns.
            let link = unsafe { CStr::from_ptr(link) }.to_string_lossy().into_owned();
            let relative = confined(&link).with_context(|| format!("“{name}” links outside the folder"))?;
            let link = CString::new(into.join(relative).as_os_str().as_bytes())?;
            // SAFETY: as above.
            unsafe { (library.archive_entry_set_hardlink)(entry, link.as_ptr()) };
        }
        // SAFETY: live objects; the entry is the reader's current one.
        if unsafe { (library.archive_write_header)(writer.archive, entry) } < WARN {
            return Err(writer.error(&format!("write “{name}”")));
        }
        loop {
            let (mut block, mut size, mut offset) = (std::ptr::null(), 0usize, 0i64);
            // SAFETY: an open reader; the block stays valid until the next read.
            match unsafe { (library.archive_read_data_block)(reader.archive, &mut block, &mut size, &mut offset) } {
                EOF => break,
                OK | WARN => {}
                _ => return Err(reader.error(&format!("read “{name}”"))),
            }
            // SAFETY: the block libarchive just handed over.
            if unsafe { (library.archive_write_data_block)(writer.archive, block, size, offset) } < WARN as isize {
                return Err(writer.error(&format!("write “{name}”")));
            }
            // SAFETY: an open reader; -1 is the file as read from disk.
            let now = unsafe { (library.archive_filter_bytes)(reader.archive, -1) };
            crate::progress::advance(now.saturating_sub(read).max(0) as u64);
            read = read.max(now);
            crate::progress::check()?;
        }
        // SAFETY: closes the entry the header opened, which sets its date.
        if unsafe { (library.archive_write_finish_entry)(writer.archive) } < WARN {
            return Err(writer.error(&format!("finish “{name}”")));
        }
    }
}

fn entry_name(library: &LibArchive, entry: *mut c_void) -> Option<String> {
    // SAFETY: a live entry; each string is the entry's own, copied here.
    unsafe {
        [(library.archive_entry_pathname)(entry), (library.archive_entry_pathname_utf8)(entry)]
            .into_iter()
            .find(|name| !name.is_null())
            .map(|name| CStr::from_ptr(name).to_string_lossy().into_owned())
    }
}

/// Moves what `staging` holds into `folder`: a lone item under its own name,
/// else everything into a new folder named `stem`.
fn settle(staging: &Path, folder: &Path, stem: &str) -> Result<PathBuf> {
    let mut items = fs::read_dir(staging)?.map(|entry| entry.map(|entry| entry.path())).collect::<std::io::Result<Vec<_>>>()?;
    match items.as_mut_slice() {
        [] => bail!("it is empty"),
        [lone] => {
            let name = lone.file_name().context("an item has no name")?.to_string_lossy().into_owned();
            place(&name, lone.is_dir(), folder, |target| copy::rename_noreplace(lone, target))
        }
        items => {
            let made = place(stem, true, folder, |target| fs::create_dir(target).map_err(Into::into))?;
            for item in items.iter() {
                copy::rename_noreplace(item, &made.join(item.file_name().context("an item has no name")?))?;
            }
            Ok(made)
        }
    }
}

/// `make` at `name` in `folder`, or at `name 2`, `name 3`… while those are taken.
fn place(name: &str, is_dir: bool, folder: &Path, make: impl Fn(&Path) -> Result<()>) -> Result<PathBuf> {
    let split = if is_dir { name.len() } else { name.rfind('.').filter(|&dot| dot > 0).unwrap_or(name.len()) };
    let (base, extension) = name.split_at(split);
    for number in 1..1000 {
        let candidate = if number == 1 { name.to_string() } else { format!("{base} {number}{extension}") };
        let target = folder.join(&candidate);
        if fs::symlink_metadata(&target).is_ok() {
            continue;
        }
        match make(&target) {
            Ok(()) => return Ok(target),
            // Taken since the check; try the next number.
            Err(_) if fs::symlink_metadata(&target).is_ok() => continue,
            Err(error) => return Err(error),
        }
    }
    bail!("every name for “{name}” is taken")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_in_the_folder() {
        assert_eq!(confined("a/b.txt"), Some(PathBuf::from("a/b.txt")));
        assert_eq!(confined("./a/./b"), Some(PathBuf::from("a/b")));
        assert_eq!(confined("/etc/passwd"), Some(PathBuf::from("etc/passwd")));
        assert_eq!(confined("../escape"), None);
        assert_eq!(confined("a/../../b"), None);
        assert_eq!(confined("./"), None);
    }

    #[test]
    fn a_lone_compressed_file_is_told_from_a_compressed_archive() {
        assert!(compressed_file("notes.txt.gz"));
        assert!(compressed_file("dump.sql.zst"));
        assert!(!compressed_file("src.tar.gz"));
        assert!(!compressed_file("photos.zip"));
        assert!(!compressed_file(".gz"));
    }

    #[test]
    fn a_compressed_file_is_decompressed_beside_it() {
        use std::io::Write as _;
        let folder = scratch("gzip");
        let archive = folder.0.join("notes.txt.gz");
        let mut encoder = flate2::write::GzEncoder::new(fs::File::create(&archive).unwrap(), flate2::Compression::default());
        encoder.write_all(b"hello").unwrap();
        encoder.finish().unwrap();
        let made = extract(&archive, &folder.0).unwrap();
        assert_eq!(made, folder.0.join("notes.txt"));
        assert_eq!(fs::read_to_string(made).unwrap(), "hello");
    }

    #[test]
    fn the_folder_is_named_after_the_archive() {
        assert_eq!(stem("photos.zip"), "photos");
        assert_eq!(stem("src.tar.gz"), "src");
        assert_eq!(stem("Backup.TAR.XZ"), "Backup");
        assert_eq!(stem("noext"), "noext");
        assert_eq!(stem(".tar.gz"), ".tar");
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("boxbox-extract-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    /// A ZIP of `entries` (name, contents; a name ending in `/` is a folder).
    fn zip(path: &Path, entries: &[(&str, &str)]) {
        use std::io::Write as _;
        let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, contents) in entries {
            if name.ends_with('/') {
                writer.add_directory(*name, zip::write::SimpleFileOptions::default()).unwrap();
            } else {
                writer.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                writer.write_all(contents.as_bytes()).unwrap();
            }
        }
        writer.finish().unwrap();
    }

    #[test]
    fn a_lone_folder_keeps_its_name_and_several_items_get_a_folder() {
        let folder = scratch("shapes");
        let archive = folder.0.join("bundle.zip");
        zip(&archive, &[("bundle/", ""), ("bundle/a.txt", "one"), ("bundle/sub/b.txt", "two")]);
        let made = extract(&archive, &folder.0).unwrap();
        assert_eq!(made, folder.0.join("bundle"));
        assert_eq!(fs::read_to_string(made.join("sub/b.txt")).unwrap(), "two");
        // Again: the name is taken, so it is numbered.
        assert_eq!(extract(&archive, &folder.0).unwrap(), folder.0.join("bundle 2"));

        let loose = folder.0.join("loose.zip");
        zip(&loose, &[("x.txt", "x"), ("y.txt", "y")]);
        let made = extract(&loose, &folder.0).unwrap();
        assert_eq!(made, folder.0.join("loose"));
        assert_eq!(fs::read_to_string(made.join("y.txt")).unwrap(), "y");

        let single = folder.0.join("single.zip");
        zip(&single, &[("notes.txt", "n")]);
        assert_eq!(extract(&single, &folder.0).unwrap(), folder.0.join("notes.txt"));
        assert_eq!(extract(&single, &folder.0).unwrap(), folder.0.join("notes 2.txt"));
        let left: Vec<String> = fs::read_dir(&folder.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(left.iter().all(|name| !name.starts_with('.')), "no staging folder is left: {left:?}");
    }

    #[test]
    fn an_entry_that_climbs_out_stops_the_extraction_and_leaves_nothing() {
        let folder = scratch("evil");
        let inner = folder.0.join("inner");
        fs::create_dir(&inner).unwrap();
        let archive = inner.join("evil.zip");
        zip(&archive, &[("ok.txt", "ok"), ("../escaped.txt", "bad")]);
        let error = extract(&archive, &inner).unwrap_err();
        assert!(format!("{error:#}").contains("outside the folder"), "{error:#}");
        assert!(!folder.0.join("escaped.txt").exists());
        let left: Vec<_> = fs::read_dir(&inner).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["evil.zip"]);
    }

    #[test]
    fn a_file_that_is_not_an_archive_fails_with_a_reason() {
        let folder = scratch("broken");
        let archive = folder.0.join("broken.zip");
        fs::write(&archive, "not an archive").unwrap();
        assert!(extract(&archive, &folder.0).is_err());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }
}
