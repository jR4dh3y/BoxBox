//! Extract and Extract to…, as Nautilus does them through gnome-autoar:
//! libarchive, the system's archive library, reads every format it knows
//! (ZIP, 7z, RAR, tar and its compressions, ISO, cpio…). Linux has it as
//! `libarchive.so.13`; Windows ships it as `archiveint.dll`, which Explorer
//! extracts with. Both are opened at run time, in a helper process
//! (`helper.rs`), so a crafted archive meets libarchive's parsers away from the
//! app. Entries are written into a private folder beside the result first.
//! Then a lone top-level item takes its own name and several go into a folder
//! named after the archive, numbered when the name is taken, so nothing is
//! overwritten. An entry whose path leads out of the archive stops the
//! extraction, and so does one that would leave the drive nearly full; what
//! was written is removed. A lone compressed file (`notes.txt.gz`) is
//! decompressed to the name without its suffix.

use std::ffi::{c_char, c_int, c_void, CStr, OsString};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context as _, Result};

use super::copy;
use crate::helper::{self, Fields, Helper, Input, Limits, Output};
use crate::library::functions;

/// The platform's character for paths: bytes on Linux, UTF-16 on Windows.
#[cfg(unix)]
type Char = c_char;
#[cfg(windows)]
type Char = u16;

functions! {
    struct LibArchive {
        archive_read_new: fn() -> *mut c_void,
        archive_read_support_filter_all: fn(*mut c_void) -> c_int,
        archive_read_support_format_all: fn(*mut c_void) -> c_int,
        archive_read_support_format_raw: fn(*mut c_void) -> c_int,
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
        archive_entry_size: fn(*mut c_void) -> i64,
        archive_entry_size_is_set: fn(*mut c_void) -> c_int,
    }
}

// The path functions, which take `Char`s.
#[cfg(unix)]
functions! {
    struct Paths {
        archive_read_open_filename: fn(*mut c_void, *const Char, usize) -> c_int,
        archive_entry_pathname: fn(*mut c_void) -> *const Char,
        archive_entry_copy_pathname: fn(*mut c_void, *const Char),
        archive_entry_hardlink: fn(*mut c_void) -> *const Char,
        archive_entry_copy_hardlink: fn(*mut c_void, *const Char),
    }
}

#[cfg(windows)]
functions! {
    struct Paths {
        archive_read_open_filename_w: fn(*mut c_void, *const Char, usize) -> c_int,
        archive_entry_pathname_w: fn(*mut c_void) -> *const Char,
        archive_entry_copy_pathname_w: fn(*mut c_void, *const Char),
        archive_entry_hardlink_w: fn(*mut c_void) -> *const Char,
        archive_entry_copy_hardlink_w: fn(*mut c_void, *const Char),
    }
}

struct Libraries {
    archive: LibArchive,
    paths: Paths,
}

#[cfg(unix)]
const NAMES: [&str; 2] = ["libarchive.so.13", "libarchive.so"];
#[cfg(windows)]
const NAMES: [&str; 1] = ["archiveint.dll"];

const OK: c_int = 0;
const EOF: c_int = 1;
const WARN: c_int = -20;
/// The archive's dates, never its owner or set-id bits, nothing through a
/// link, nothing with `..`, and nothing over what is there.
const OPTIONS: c_int = 0x0004 | 0x0100 | 0x0200 | 0x0008;
const BLOCK: usize = 64 << 10;
/// Free space kept on the drive: this much, or a twentieth of a smaller drive.
const RESERVE: u64 = 1 << 30;
/// Free space is read again after this many bytes are written, or this many items.
const CHECK_EVERY: u64 = 16 << 20;
const CHECK_EVERY_ENTRIES: u64 = 256;
/// What an item costs the drive past its bytes: a block and its metadata, as
/// ext4 and NTFS allocate, so many tiny files are counted as what they take.
const ENTRY_COST: u64 = 4096;
/// More entries than this would use up the folder's inodes before its space.
const MAX_ENTRIES: u64 = 1_000_000;
/// libarchive's parsers and one block in flight fit well within this.
const ADDRESS_SPACE: u64 = 2 << 30;

const PROGRESS: u8 = 1;
const DONE: u8 = 2;

static LIBRARIES: OnceLock<Result<Libraries, String>> = OnceLock::new();

fn libraries() -> Result<&'static Libraries> {
    LIBRARIES
        .get_or_init(|| Ok(Libraries { archive: LibArchive::load(&NAMES)?, paths: Paths::load(&NAMES)? }))
        .as_ref()
        .map_err(|error| anyhow!("Extracting needs {}: {error}", if cfg!(windows) { "Windows 10 version 1809 or later" } else { "libarchive (libarchive13)" }))
}

/// Loads the library, off the UI thread, so `available` can answer.
pub(crate) fn probe() {
    let _ = libraries();
}

/// Whether this system can extract archives, as `probe` found; false until it has looked.
pub(crate) fn available() -> bool {
    LIBRARIES.get().is_some_and(Result::is_ok)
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

/// `path` as libarchive takes it, NUL-terminated.
#[cfg(unix)]
fn native(path: &Path) -> Result<Vec<Char>> {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = path.as_os_str().as_bytes();
    ensure!(!bytes.contains(&0), "the path holds a NUL byte");
    Ok(bytes.iter().map(|&byte| byte as Char).chain([0]).collect())
}

#[cfg(windows)]
fn native(path: &Path) -> Result<Vec<Char>> {
    use std::os::windows::ffi::OsStrExt as _;
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    ensure!(!wide.contains(&0), "the path holds a NUL character");
    Ok(wide.into_iter().chain([0]).collect())
}

/// A NUL-terminated name libarchive returned, as the system's own path, or
/// `None` for null. Bytes that are not UTF-8 stay as they are, so two names
/// never become one.
///
/// # Safety
/// `name` is null or a NUL-terminated string valid for this call.
unsafe fn read_name(name: *const Char) -> Option<PathBuf> {
    if name.is_null() {
        return None;
    }
    let mut length = 0;
    // SAFETY: NUL-terminated, as the caller promises.
    while unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: the `length` characters before the NUL.
    let characters = unsafe { std::slice::from_raw_parts(name, length) };
    #[cfg(unix)]
    let name = {
        use std::os::unix::ffi::OsStringExt as _;
        OsString::from_vec(characters.iter().map(|&c| c as u8).collect())
    };
    #[cfg(windows)]
    let name = {
        use std::os::windows::ffi::OsStringExt as _;
        OsString::from_wide(characters)
    };
    Some(PathBuf::from(name))
}

/// `name` from an archive as a path under its folder: leading slashes go, as
/// tar drops them, and one that climbs out with `..` is refused.
fn confined(name: &Path) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for component in name.components().skip_while(|component| *component == Component::RootDir) {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// A name for the archive's root rather than an item in it: `./`, `/`, `.`.
fn is_root(name: &Path) -> bool {
    name.components().all(|component| matches!(component, Component::CurDir | Component::RootDir))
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
    libraries()?;
    let name = archive.file_name().context("the archive has no name")?.to_string_lossy().into_owned();
    crate::progress::add_total(fs::metadata(archive).map(|metadata| metadata.len()).unwrap_or(0));
    let staging = copy::create_temp_dir(folder, "extract")?;
    let raw = if compressed_file(&name) { stem(&name).to_string() } else { String::new() };
    let result = run_helper(archive, &staging, raw).and_then(|()| settle(&staging, folder, stem(&name)));
    let cleaned = discard(&staging);
    let result = match (result, cleaned) {
        (result, Ok(())) => result,
        (Ok(made), Err(error)) => {
            log::warn!("Could not remove {}: {error:#}", staging.display());
            Ok(made)
        }
        (Err(error), Err(cleanup)) => Err(anyhow!("{error:#}, and “{}” could not be removed: {cleanup:#}", staging.display())),
    };
    result.with_context(|| format!("Could not extract {name}"))
}

/// Removes the staging folder. An archive can hold folders without write
/// permission, which libarchive applies last; they are opened up first.
/// Links are never followed.
fn discard(staging: &Path) -> Result<()> {
    fn open_up(path: &Path) -> std::io::Result<()> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() {
            return Ok(());
        }
        let mut permissions = metadata.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            if metadata.is_dir() && permissions.mode() & 0o700 != 0o700 {
                permissions.set_mode(permissions.mode() | 0o700);
                fs::set_permissions(path, permissions)?;
            }
        }
        #[cfg(windows)]
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
        }
        if metadata.is_dir() {
            for entry in fs::read_dir(path)? {
                open_up(&entry?.path())?;
            }
        }
        Ok(())
    }
    if fs::symlink_metadata(staging).is_err() {
        return Ok(());
    }
    // Opening up can stop part way; the removal then names what is left.
    let _ = open_up(staging);
    fs::remove_dir_all(staging)?;
    Ok(())
}

/// Unpacks in the helper, passing on its progress; Cancel stops it.
fn run_helper(archive: &Path, staging: &Path, raw: String) -> Result<()> {
    let args = vec![archive.as_os_str().to_owned(), staging.as_os_str().to_owned(), OsString::from(raw)];
    let helper = Helper::spawn("extract", args, Limits { address_space: Some(ADDRESS_SPACE) })?;
    let mut reported = 0u64;
    loop {
        if crate::progress::check().is_err() {
            helper.kill();
            crate::progress::check()?;
        }
        let Some(message) = helper.receive_within(Duration::from_millis(100))? else { continue };
        match message {
            (PROGRESS, payload) => {
                let read = Fields(&payload).u64()?;
                crate::progress::advance(read.saturating_sub(reported));
                reported = reported.max(read);
            }
            (DONE, _) => return Ok(()),
            (helper::ERROR, payload) => return Err(helper::failure(&payload)),
            _ => bail!("the extract helper sent an unexpected message"),
        }
    }
}

/// The helper's side: `extract ARCHIVE STAGING RAW`, where `RAW` names the
/// file a lone compressed file holds, or is empty for an archive.
pub(crate) fn serve(args: Vec<OsString>, mut input: Input, output: &mut Output) -> Result<()> {
    let [archive, staging, raw] = args.as_slice() else { bail!("the extract helper takes an archive, a folder and a name") };
    let raw = raw.to_str().context("the name is not UTF-8")?;
    let stop = Arc::new(AtomicBool::new(false));
    // The app closes the pipe to stop it.
    std::thread::spawn({
        let stop = stop.clone();
        move || {
            let mut sink = [0u8; 64];
            while matches!(std::io::Read::read(&mut input, &mut sink), Ok(read) if read > 0) {}
            stop.store(true, Ordering::Release);
        }
    });
    let mut progress = |read: u64| helper::send(output, PROGRESS, &read.to_le_bytes()).map_err(anyhow::Error::from);
    unpack(libraries()?, Path::new(archive), Path::new(staging), (!raw.is_empty()).then_some(raw), &stop, &mut progress)?;
    helper::send(output, DONE, &[])?;
    Ok(())
}

/// Bytes free on the drive that holds `path`, and its size.
#[cfg(unix)]
fn space(path: &Path) -> Result<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: a NUL-terminated path and a statvfs to fill.
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    ensure!(unsafe { libc::statvfs(path.as_ptr(), &mut stats) } == 0, "cannot read the free space: {}", std::io::Error::last_os_error());
    let unit = stats.f_frsize as u64;
    Ok((stats.f_bavail as u64 * unit, stats.f_blocks as u64 * unit))
}

#[cfg(windows)]
fn space(path: &Path) -> Result<(u64, u64)> {
    let path = native(path)?;
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: a NUL-terminated path and two numbers to fill.
    let done = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    ensure!(done != 0, "cannot read the free space: {}", std::io::Error::last_os_error());
    Ok((free, total))
}

/// Stops extraction before the drive is nearly full.
struct Budget<'a> {
    folder: &'a Path,
    reserve: u64,
    free: u64,
    since_check: u64,
    entries_since_check: u64,
}

impl<'a> Budget<'a> {
    fn new(folder: &'a Path) -> Result<Self> {
        let (free, total) = space(folder)?;
        Ok(Self { folder, reserve: RESERVE.min(total / 20), free, since_check: 0, entries_since_check: 0 })
    }

    /// Room for one more item, and the drive's own count of what is left now and then.
    fn entry(&mut self) -> Result<()> {
        self.entries_since_check += 1;
        if self.entries_since_check >= CHECK_EVERY_ENTRIES {
            self.refresh()?;
        }
        self.take(ENTRY_COST)
    }

    /// Room for `bytes` more, keeping the reserve.
    fn take(&mut self, bytes: u64) -> Result<()> {
        self.since_check += bytes;
        if self.since_check >= CHECK_EVERY {
            self.refresh()?;
        }
        self.free = self.free.saturating_sub(bytes);
        ensure!(self.free > self.reserve, "it would fill the drive");
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.free = space(self.folder)?.0;
        self.since_check = 0;
        self.entries_since_check = 0;
        Ok(())
    }
}

/// Writes the archive's entries under `into`; `raw` names the one file a lone
/// compressed file holds. `progress` hears the archive's bytes read so far.
fn unpack(libraries: &'static Libraries, archive: &Path, into: &Path, raw: Option<&str>, stop: &AtomicBool, progress: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
    let Libraries { archive: library, paths } = libraries;
    // SAFETY: plain constructors; null is checked before use.
    let (reader, writer) = unsafe { ((library.archive_read_new)(), (library.archive_write_disk_new)()) };
    if reader.is_null() || writer.is_null() {
        bail!("not enough memory");
    }
    let reader = Handle { library, archive: reader, free: library.archive_read_free };
    let writer = Handle { library, archive: writer, free: library.archive_write_free };
    let path = native(archive)?;
    #[cfg(unix)]
    let open = paths.archive_read_open_filename;
    #[cfg(windows)]
    let open = paths.archive_read_open_filename_w;
    // SAFETY: live objects and a NUL-terminated path.
    unsafe {
        (library.archive_read_support_filter_all)(reader.archive);
        if raw.is_some() {
            (library.archive_read_support_format_raw)(reader.archive);
        } else {
            (library.archive_read_support_format_all)(reader.archive);
        }
        (library.archive_write_disk_set_options)(writer.archive, OPTIONS);
        if open(reader.archive, path.as_ptr(), BLOCK) != OK {
            return Err(reader.error("read it"));
        }
    }
    let mut budget = Budget::new(into)?;
    let (mut read, mut entries) = (0i64, 0u64);
    let stopped = || -> Result<()> {
        ensure!(!stop.load(Ordering::Acquire), "stopped");
        Ok(())
    };
    loop {
        stopped()?;
        let mut entry = std::ptr::null_mut();
        // SAFETY: an open reader; the entry belongs to it until the next header.
        let header = unsafe { (library.archive_read_next_header)(reader.archive, &mut entry) };
        if header == EOF {
            return Ok(());
        }
        if header != OK && header != WARN {
            return Err(reader.error("read it"));
        }
        entries += 1;
        ensure!(entries <= MAX_ENTRIES, "it holds more than {MAX_ENTRIES} items");
        budget.entry().context("its items would fill the drive")?;
        let name = match raw {
            Some(stem) => PathBuf::from(stem),
            None => entry_name(paths, entry).context("an item in it has no name")?,
        };
        // The archive's own folder, as `tar -cf a.tar -C folder .` writes `./`.
        if raw.is_none() && is_root(&name) {
            continue;
        }
        let relative = confined(&name).with_context(|| format!("“{}” would be written outside the folder", name.display()))?;
        // SAFETY: a live entry.
        let declared = unsafe { ((library.archive_entry_size_is_set)(entry) != 0).then(|| (library.archive_entry_size)(entry)) };
        if let Some(size) = declared {
            budget.take(size.max(0) as u64).with_context(|| format!("“{}” is too large for the drive", name.display()))?;
        }
        set_path(paths, entry, &native(&into.join(relative))?);
        // A hard link names another item of the archive, which moves with it.
        if let Some(link) = hardlink(paths, entry) {
            let relative = confined(&link).with_context(|| format!("“{}” links outside the folder", name.display()))?;
            set_hardlink(paths, entry, &native(&into.join(relative))?);
        }
        // SAFETY: live objects; the entry is the reader's current one.
        if unsafe { (library.archive_write_header)(writer.archive, entry) } < WARN {
            return Err(writer.error(&format!("write “{}”", name.display())));
        }
        // What the header declared is already counted; more than that is counted as it comes.
        let mut counted = declared.map_or(0, |size| size.max(0) as u64);
        loop {
            let (mut block, mut size, mut offset) = (std::ptr::null(), 0usize, 0i64);
            // SAFETY: an open reader; the block stays valid until the next read.
            let got = unsafe { (library.archive_read_data_block)(reader.archive, &mut block, &mut size, &mut offset) };
            if got == EOF {
                break;
            }
            if got != OK && got != WARN {
                return Err(reader.error(&format!("read “{}”", name.display())));
            }
            let end = u64::try_from(offset).unwrap_or(0).saturating_add(size as u64);
            if end > counted {
                budget.take(end - counted).with_context(|| format!("“{}” is too large for the drive", name.display()))?;
                counted = end;
            }
            // SAFETY: the block libarchive just handed over.
            if unsafe { (library.archive_write_data_block)(writer.archive, block, size, offset) } < WARN as isize {
                return Err(writer.error(&format!("write “{}”", name.display())));
            }
            // SAFETY: an open reader; -1 is the file as read from disk.
            let now = unsafe { (library.archive_filter_bytes)(reader.archive, -1) };
            if now > read {
                read = now;
                progress(read as u64)?;
            }
            stopped()?;
        }
        // SAFETY: closes the entry the header opened, which sets its date.
        if unsafe { (library.archive_write_finish_entry)(writer.archive) } < WARN {
            return Err(writer.error(&format!("finish “{}”", name.display())));
        }
    }
}

#[cfg(unix)]
fn entry_name(paths: &Paths, entry: *mut c_void) -> Option<PathBuf> {
    // SAFETY: a live entry; the string is the entry's own, copied here.
    unsafe { read_name((paths.archive_entry_pathname)(entry)) }
}

#[cfg(windows)]
fn entry_name(paths: &Paths, entry: *mut c_void) -> Option<PathBuf> {
    // SAFETY: as above.
    unsafe { read_name((paths.archive_entry_pathname_w)(entry)) }
}

#[cfg(unix)]
fn hardlink(paths: &Paths, entry: *mut c_void) -> Option<PathBuf> {
    // SAFETY: as above.
    unsafe { read_name((paths.archive_entry_hardlink)(entry)) }
}

#[cfg(windows)]
fn hardlink(paths: &Paths, entry: *mut c_void) -> Option<PathBuf> {
    // SAFETY: as above.
    unsafe { read_name((paths.archive_entry_hardlink_w)(entry)) }
}

fn set_path(paths: &Paths, entry: *mut c_void, path: &[Char]) {
    #[cfg(unix)]
    let copy = paths.archive_entry_copy_pathname;
    #[cfg(windows)]
    let copy = paths.archive_entry_copy_pathname_w;
    // SAFETY: a live entry and a NUL-terminated path, which libarchive copies.
    unsafe { copy(entry, path.as_ptr()) };
}

fn set_hardlink(paths: &Paths, entry: *mut c_void, path: &[Char]) {
    #[cfg(unix)]
    let copy = paths.archive_entry_copy_hardlink;
    #[cfg(windows)]
    let copy = paths.archive_entry_copy_hardlink_w;
    // SAFETY: as above.
    unsafe { copy(entry, path.as_ptr()) };
}

/// Moves what `staging` holds into `folder`: a lone item under its own name,
/// else everything into a new folder named `stem`. The result appears with
/// one rename, so Cancel up to then leaves nothing behind.
fn settle(staging: &Path, folder: &Path, stem: &str) -> Result<PathBuf> {
    let items = fs::read_dir(staging)?.map(|entry| entry.map(|entry| entry.path())).collect::<std::io::Result<Vec<_>>>()?;
    let (name, item) = match items.as_slice() {
        [] => bail!("it is empty"),
        [lone] => (lone.file_name().context("an item has no name")?.to_string_lossy().into_owned(), lone.clone()),
        items => {
            let gathered = gather_folder(staging, items.len())?;
            for item in items {
                crate::progress::check()?;
                copy::rename_noreplace(item, &gathered.join(item.file_name().context("an item has no name")?))?;
            }
            (stem.to_string(), gathered)
        }
    };
    crate::progress::check()?;
    place(&name, item.is_dir(), folder, |target| copy::rename_noreplace(&item, target))
}

/// A new, empty folder inside `staging` that none of its `taken` items has
/// the name of; one of `taken + 1` names is always free.
fn gather_folder(staging: &Path, taken: usize) -> Result<PathBuf> {
    for number in 0..=taken {
        let path = staging.join(format!(".boxbox-gather-{number}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).with_context(|| format!("cannot create {}", path.display())),
        }
    }
    bail!("could not make a folder in {}", staging.display())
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
        let confined = |name: &str| confined(Path::new(name));
        let is_root = |name: &str| is_root(Path::new(name));
        assert_eq!(confined("a/b.txt"), Some(PathBuf::from("a/b.txt")));
        assert_eq!(confined("./a/./b"), Some(PathBuf::from("a/b")));
        assert_eq!(confined("/etc/passwd"), Some(PathBuf::from("etc/passwd")));
        assert_eq!(confined("../escape"), None);
        assert_eq!(confined("a/../../b"), None);
        assert_eq!(confined("./"), None);
        assert!(is_root("./") && is_root(".") && is_root("/") && is_root("././"));
        assert!(!is_root("./a") && !is_root("../"));
    }

    /// A ustar archive of `entries` (name, mode, contents; `None` is a folder).
    fn tar<N: AsRef<[u8]>>(path: &Path, entries: &[(N, u32, Option<&str>)]) {
        let mut bytes = Vec::new();
        for (name, mode, contents) in entries {
            let name = name.as_ref();
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name);
            let size = contents.map_or(0, str::len);
            for (at, value) in [(100, format!("{mode:07o}")), (108, "0000000".into()), (116, "0000000".into()), (124, format!("{size:011o}")), (136, "00000000000".into())] {
                header[at..at + value.len()].copy_from_slice(value.as_bytes());
            }
            header[156] = if contents.is_some() { b'0' } else { b'5' };
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            header[148..156].fill(b' ');
            let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
            header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            bytes.extend_from_slice(&header);
            if let Some(contents) = contents {
                bytes.extend_from_slice(contents.as_bytes());
                bytes.resize(bytes.len().next_multiple_of(512), 0);
            }
        }
        bytes.resize(bytes.len() + 1024, 0);
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_tar_of_a_folder_with_its_root_header_extracts() {
        let folder = scratch("root");
        let archive = folder.0.join("bundle.tar");
        tar(&archive, &[("./", 0o755, None), ("./a.txt", 0o644, Some("one")), ("./b.txt", 0o644, Some("two"))]);
        let made = extract(&archive, &folder.0).unwrap();
        assert_eq!(made, folder.0.join("bundle"));
        assert_eq!(fs::read_to_string(made.join("b.txt")).unwrap(), "two");
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_archive_with_a_locked_folder_leaves_nothing() {
        let folder = scratch("locked");
        let inner = folder.0.join("inner");
        fs::create_dir(&inner).unwrap();
        let archive = inner.join("locked.tar");
        tar(&archive, &[("locked/", 0o555, None), ("locked/a.txt", 0o644, Some("a")), ("../escape", 0o644, Some("bad"))]);
        let error = extract(&archive, &inner).unwrap_err();
        assert!(format!("{error:#}").contains("outside the folder"), "{error:#}");
        let left: Vec<_> = fs::read_dir(&inner).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["locked.tar"]);
    }

    #[cfg(unix)]
    #[test]
    fn names_that_are_not_utf8_stay_apart() {
        use std::os::unix::ffi::OsStrExt as _;
        let folder = scratch("bytes");
        let archive = folder.0.join("bytes.tar");
        let entries: [(&[u8], u32, Option<&str>); 2] = [(b"a\xff.txt", 0o644, Some("one")), (b"a\xfe.txt", 0o644, Some("two"))];
        tar(&archive, &entries);
        let made = extract(&archive, &folder.0).unwrap();
        let mut names: Vec<Vec<u8>> = fs::read_dir(&made).unwrap().map(|entry| entry.unwrap().file_name().as_bytes().to_vec()).collect();
        names.sort();
        assert_eq!(names, [b"a\xfe.txt".to_vec(), b"a\xff.txt".to_vec()]);
    }

    #[test]
    fn cancel_before_the_result_appears_leaves_nothing() {
        let folder = scratch("cancel");
        let staging = copy::create_temp_dir(&folder.0, "extract").unwrap();
        fs::write(staging.join("x.txt"), "x").unwrap();
        fs::write(staging.join("y.txt"), "y").unwrap();
        let progress = crate::progress::Progress::default();
        progress.cancel();
        assert!(progress.scope(|| settle(&staging, &folder.0, "loose")).is_err());
        discard(&staging).unwrap();
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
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
    fn extraction_stops_before_the_drive_is_nearly_full() {
        let folder = scratch("budget");
        let mut budget = Budget { folder: &folder.0, reserve: 100, free: 1000, since_check: 0, entries_since_check: 0 };
        assert!(budget.take(800).is_ok());
        assert!(budget.take(150).is_err(), "it would leave 50 bytes, under the reserve");
        // Tiny files count as the blocks they take.
        let mut budget = Budget { folder: &folder.0, reserve: 0, free: ENTRY_COST * 3, since_check: 0, entries_since_check: 0 };
        assert!(budget.entry().is_ok() && budget.entry().is_ok());
        assert!(budget.entry().is_err(), "the third item takes the last block");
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
