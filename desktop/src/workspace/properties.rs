//! The Properties dialog's state: what is shown, and the details read off the UI
//! thread (owner, permissions, and the size of folders and selections).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::Mutex;

use anyhow::Context as _;
use gpui::Context;

use super::operations::PaneTarget;
use super::{Load, Workspace};
use crate::api::{Api, FileInfo, ProviderId};

pub(crate) struct PropertiesState {
    pub items: Vec<FileInfo>,
    /// Who holds the items, so a disconnected provider's dialog closes.
    pub provider: ProviderId,
    /// Where the items are kept, when it is not this computer: a server's
    /// address, a Google account.
    pub origin: Option<(&'static str, String)>,
    /// The folder that holds every item, as a person reads it; none when they are in several.
    pub location: Option<String>,
    /// The provider's own facts about a single item.
    pub facts: Vec<(&'static str, String)>,
    /// Owner and permissions of a single local item.
    pub ownership: Option<Load<Ownership>>,
    /// Everything inside the folders, plus the selected files.
    pub totals: Load<Totals>,
    cancel: Arc<AtomicBool>,
    /// Shared with the write in flight, which outlives the dialog.
    #[cfg(target_os = "linux")]
    writes: Arc<Mutex<ModeWrites>>,
}

/// Permission writes run one at a time; the newest mode clicked meanwhile waits in `next`.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct ModeWrites {
    running: bool,
    next: Option<u32>,
    /// Counts clicks, so a read-back that a later click overtook is dropped.
    clicks: u64,
}

impl Drop for PropertiesState {
    fn drop(&mut self) {
        // Closing the dialog stops a walk of a large folder.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ownership {
    pub path: PathBuf,
    #[cfg(target_os = "linux")]
    pub mode: u32,
    #[cfg(target_os = "linux")]
    pub owner: String,
    #[cfg(target_os = "linux")]
    pub group: String,
    /// Only the owner, or root, may change the permissions.
    #[cfg(target_os = "linux")]
    pub editable: bool,
    pub accessed: Option<i64>,
    pub created: Option<i64>,
    /// Whether execute applies: a folder, or a file that can run.
    #[cfg(target_os = "linux")]
    pub runnable: bool,
    /// Where a symbolic link points; a link has no permissions of its own.
    pub link_target: Option<String>,
}

impl Ownership {
    #[cfg(target_os = "linux")]
    pub fn is_dir(&self) -> bool {
        self.mode & libc::S_IFMT == libc::S_IFDIR
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
}

impl Workspace {
    #[cfg(windows)]
    pub(crate) fn windows_properties(&mut self, path: PathBuf, window: &gpui::Window, cx: &mut Context<Self>) {
        let owner = crate::windows::window_id(window).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { crate::windows::show_properties(&path, owner) }).await;
            if let Err(error) = result {
                this.update(cx, |this, cx| this.report(Err(format!("Could not open Windows properties: {error:#}")), cx)).ok();
            }
        }).detach();
    }

    /// Opens Properties for `items` and starts reading what a listing does not hold.
    pub(crate) fn show_properties(&mut self, target: PaneTarget, items: Vec<FileInfo>, cx: &mut Context<Self>) {
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()) else { return };
        if items.is_empty() {
            return;
        }
        let needs_walk = items.len() > 1 || items[0].is_dir;
        let cancel = Arc::new(AtomicBool::new(false));
        let parent = |path: &str| path.rsplit_once('/').map_or_else(|| "/".to_string(), |(parent, _)| api.display_path(parent));
        let location = parent(&items[0].path);
        self.properties = Some(PropertiesState {
            provider: api.identity(),
            origin: api.origin(),
            location: items.iter().all(|item| parent(&item.path) == location).then_some(location),
            facts: match items.as_slice() {
                [item] => api.facts(&item.path),
                _ => Vec::new(),
            },
            ownership: (items.len() == 1 && api.is_local()).then_some(Load::Loading),
            totals: if needs_walk { Load::Loading } else { Load::Loaded(Totals { files: 1, folders: 0, bytes: items[0].size }) },
            items: items.clone(),
            cancel: cancel.clone(),
            #[cfg(target_os = "linux")]
            writes: Arc::default(),
        });
        self.context_menu = None;
        cx.notify();
        let shown = cancel.clone();
        cx.spawn(async move |this, cx| {
            let (ownership, totals) = cx
                .background_executor()
                .spawn(async move {
                    let real: Option<Vec<PathBuf>> = items.iter().map(|item| api.local_path(&item.path).ok().flatten()).collect();
                    let ownership = match items.as_slice() {
                        [item] if api.is_local() => Some(
                            api.entry_path(&item.path)
                                .and_then(|path| ownership(&path.context("not a local item")?))
                                .map_err(|error| format!("{error:#}")),
                        ),
                        _ => None,
                    };
                    let totals = needs_walk.then(|| match &real {
                        Some(paths) => local_totals(paths, &cancel),
                        None => remote_totals(&api, &items, &cancel),
                    });
                    (ownership, totals)
                })
                .await;
            this.update(cx, |this, cx| {
                // Another Properties may have opened meanwhile.
                let Some(state) = this.properties.as_mut().filter(|state| Arc::ptr_eq(&state.cancel, &shown)) else { return };
                if let Some(ownership) = ownership {
                    state.ownership = Some(match ownership {
                        Ok(ownership) => Load::Loaded(ownership),
                        Err(error) => Load::Failed(error),
                    });
                }
                match totals {
                    Some(Some(totals)) => state.totals = Load::Loaded(totals),
                    Some(None) => state.totals = Load::Failed("Could not read every item".into()),
                    None => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Owner, group and others, each with its read, write and execute bits.
#[cfg(target_os = "linux")]
pub(crate) const CLASSES: [(&str, [u32; 3]); 3] = [("owner", [0o400, 0o200, 0o100]), ("group", [0o040, 0o020, 0o010]), ("others", [0o004, 0o002, 0o001])];

/// Types that run: programs, scripts, AppImages and launchers.
#[cfg(target_os = "linux")]
const PROGRAMS: [&str; 7] = [
    "application/x-executable",
    "application/x-pie-executable",
    "application/x-sharedlib",
    "application/x-shellscript",
    "application/vnd.appimage",
    "application/x-desktop",
    "application/x-ms-dos-executable",
];

/// Whether execute means anything for a file: it is marked so already, its
/// type is a program or script, or it starts like one (`#!` or ELF).
#[cfg(target_os = "linux")]
fn runnable(path: &Path, mode: u32) -> bool {
    if mode & 0o111 != 0 {
        return true;
    }
    if let Some(mime) = crate::local::mime::from_name(path) {
        if PROGRAMS.contains(&mime.as_str()) || crate::local::mime::icon_names(&mime).iter().any(|name| name == "text-x-script") {
            return true;
        }
    }
    let mut head = [0u8; 4];
    std::fs::File::open(path).and_then(|mut file| std::io::Read::read_exact(&mut file, &mut head)).is_ok_and(|()| head.starts_with(b"#!") || head == *b"\x7fELF")
}

impl Workspace {
    /// One part of the permissions control: flips `bit`.
    #[cfg(target_os = "linux")]
    pub(crate) fn toggle_permission(&mut self, bit: u32, cx: &mut Context<Self>) {
        self.change_mode(|mode| mode ^ bit, cx);
    }

    /// Changes the mode at once, as Nautilus and Thunar do, then reads it back.
    /// Clicks build on the shown mode, and writes run one at a time, so a quick
    /// second click neither starts from a stale mode nor lands before the first.
    #[cfg(target_os = "linux")]
    fn change_mode(&mut self, change: impl FnOnce(u32) -> u32, cx: &mut Context<Self>) {
        let Some(state) = self.properties.as_mut() else { return };
        let Some(Load::Loaded(shown_mode)) = &mut state.ownership else { return };
        let mode = change(shown_mode.mode & 0o7777) & 0o7777;
        shown_mode.mode = (shown_mode.mode & !0o7777) | mode;
        let path = shown_mode.path.clone();
        let (shown, writes) = (state.cancel.clone(), state.writes.clone());
        cx.notify();
        {
            let mut queue = writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            queue.clicks += 1;
            if queue.running {
                queue.next = Some(mode);
                return;
            }
            queue.running = true;
        }
        // The task, not the dialog, owns the queue: closing Properties still writes every click.
        let latest = writes.clone();
        cx.spawn(async move |this, cx| {
            let (failed, read, clicks) = cx
                .background_executor()
                .spawn(async move {
                    let mut mode = mode;
                    let mut failed = None;
                    let clicks = loop {
                        if let Err(error) = chmod(&path, mode) {
                            failed = Some(format!("{error:#}"));
                        }
                        let mut queue = writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        match queue.next.take() {
                            Some(next) => mode = next,
                            None => {
                                queue.running = false;
                                break queue.clicks;
                            }
                        }
                    };
                    (failed, ownership(&path), clicks)
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(error) = failed {
                    this.report(Err(format!("Could not change the permissions: {error}")), cx);
                }
                let current = latest.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clicks == clicks;
                if let Some(state) = this.properties.as_mut().filter(|state| current && Arc::ptr_eq(&state.cancel, &shown)) {
                    if let Ok(read) = read {
                        state.ownership = Some(Load::Loaded(read));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Gives everything inside the folder its permissions: folders the same,
    /// files the same without execute, unless they were programs already.
    #[cfg(target_os = "linux")]
    pub(crate) fn apply_permissions_to_contents(&mut self, cx: &mut Context<Self>) {
        let Some(Load::Loaded(ownership)) = self.properties.as_ref().and_then(|state| state.ownership.as_ref()) else { return };
        let (root, mode) = (ownership.path.clone(), ownership.mode & 0o7777);
        let generation = self.begin_operation("Applying permissions…");
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { apply_below(&root, mode) }).await;
            this.update(cx, |this, cx| {
                let result = result.map(|failed| {
                    if failed > 0 {
                        this.report(Err(format!("{failed} items inside kept their permissions: they are not yours")), cx);
                    }
                });
                this.finish_operation(generation, result, cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
fn chmod(path: &Path, mode: u32) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

/// Returns how many items could not be changed. Links are not followed.
#[cfg(target_os = "linux")]
fn apply_below(root: &Path, mode: u32) -> anyhow::Result<usize> {
    use std::os::unix::fs::MetadataExt as _;
    let mut failed = 0;
    let mut pending: Vec<PathBuf> = std::fs::read_dir(root)?.flatten().map(|entry| entry.path()).collect();
    while let Some(path) = pending.pop() {
        let Ok(metadata) = std::fs::symlink_metadata(&path) else { continue };
        let wanted = if metadata.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                pending.extend(entries.flatten().map(|entry| entry.path()));
            }
            mode
        } else if metadata.is_file() {
            // A program stays one, with the folder's execute bits.
            if metadata.mode() & 0o100 != 0 { mode } else { mode & !0o111 }
        } else {
            continue;
        };
        if metadata.mode() & 0o7777 != wanted && chmod(&path, wanted).is_err() {
            failed += 1;
        }
    }
    Ok(failed)
}

#[cfg(target_os = "linux")]
fn ownership(path: &Path) -> anyhow::Result<Ownership> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::symlink_metadata(path)?;
    let millis = |time: std::io::Result<std::time::SystemTime>| {
        time.ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|since| since.as_millis() as i64)
    };
    // SAFETY: geteuid cannot fail.
    let me = unsafe { libc::geteuid() };
    let link_target = metadata.file_type().is_symlink().then(|| std::fs::read_link(path).map(|target| target.display().to_string()).unwrap_or_default());
    Ok(Ownership {
        path: path.to_path_buf(),
        mode: metadata.mode(),
        owner: user_name(metadata.uid()),
        group: group_name(metadata.gid()),
        editable: link_target.is_none() && (me == 0 || me == metadata.uid()),
        accessed: millis(metadata.accessed()),
        created: millis(metadata.created()),
        runnable: metadata.is_dir() || (metadata.is_file() && runnable(path, metadata.mode())),
        link_target,
    })
}

#[cfg(windows)]
fn ownership(path: &Path) -> anyhow::Result<Ownership> {
    let metadata = std::fs::symlink_metadata(path)?;
    Ok(Ownership {
        path: path.to_path_buf(),
        accessed: metadata.accessed().ok().and_then(crate::api::mod_time),
        created: metadata.created().ok().and_then(crate::api::mod_time),
        link_target: std::fs::read_link(path).ok().map(|target| target.display().to_string()),
    })
}

/// The account name for `uid`, or the number when the system has none.
#[cfg(target_os = "linux")]
fn user_name(uid: u32) -> String {
    let mut buffer = vec![0 as libc::c_char; 4096];
    // SAFETY: `passwd` and `buffer` outlive the call, which writes only within them.
    unsafe {
        let mut passwd: libc::passwd = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        if libc::getpwuid_r(uid, &mut passwd, buffer.as_mut_ptr(), buffer.len(), &mut found) == 0 && !found.is_null() {
            return std::ffi::CStr::from_ptr(passwd.pw_name).to_string_lossy().into_owned();
        }
    }
    uid.to_string()
}

#[cfg(target_os = "linux")]
fn group_name(gid: u32) -> String {
    let mut buffer = vec![0 as libc::c_char; 4096];
    // SAFETY: as in `user_name`.
    unsafe {
        let mut group: libc::group = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        if libc::getgrgid_r(gid, &mut group, buffer.as_mut_ptr(), buffer.len(), &mut found) == 0 && !found.is_null() {
            return std::ffi::CStr::from_ptr(group.gr_name).to_string_lossy().into_owned();
        }
    }
    gid.to_string()
}

/// `drwxr-xr-x`: the kind, then read, write and execute for owner, group and others,
/// with the set-id and sticky bits where `ls` shows them.
#[cfg(target_os = "linux")]
pub(crate) fn permission_string(mode: u32) -> String {
    let kind = match mode & libc::S_IFMT {
        libc::S_IFDIR => 'd',
        libc::S_IFLNK => 'l',
        _ => '-',
    };
    let bit = |mask: u32, letter: char| if mode & mask != 0 { letter } else { '-' };
    let execute = |mask: u32, special: u32, set: char| match (mode & mask != 0, mode & special != 0) {
        (true, true) => set,
        (false, true) => set.to_ascii_uppercase(),
        (true, false) => 'x',
        (false, false) => '-',
    };
    [
        kind,
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        execute(0o100, 0o4000, 's'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        execute(0o010, 0o2000, 's'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        execute(0o001, 0o1000, 't'),
    ]
    .into_iter()
    .collect()
}

/// Walks the paths without following links. `None` once cancelled.
pub(crate) fn local_totals(paths: &[PathBuf], cancel: &AtomicBool) -> Option<Totals> {
    let mut totals = Totals::default();
    let mut pending = paths.to_vec();
    while let Some(path) = pending.pop() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(metadata) = std::fs::symlink_metadata(&path) else { continue };
        if metadata.is_dir() {
            totals.folders += 1;
            if let Ok(entries) = std::fs::read_dir(&path) {
                pending.extend(entries.flatten().map(|entry| entry.path()));
            }
        } else {
            totals.files += 1;
            totals.bytes += metadata.len();
        }
    }
    Some(totals)
}

fn remote_totals(api: &Api, items: &[FileInfo], cancel: &AtomicBool) -> Option<Totals> {
    let mut totals = Totals::default();
    let mut pending = items.to_vec();
    while let Some(item) = pending.pop() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if item.is_dir {
            totals.folders += 1;
            pending.extend(api.list(&item.path).ok()?);
        } else {
            totals.files += 1;
            totals.bytes += item.size;
        }
    }
    Some(totals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn only_things_that_run_offer_run() {
        let root = std::env::temp_dir().join(format!("boxbox-runnable-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = root.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert!(!runnable(&file("clip.mp4", b"\0\0\0\x18ftyp"), 0o644));
        assert!(!runnable(&file("notes.md", b"# hi"), 0o644));
        assert!(runnable(&file("tool", b"#!/bin/sh\n"), 0o644), "a shebang runs");
        assert!(runnable(&file("app", b"\x7fELF\x02"), 0o644), "an ELF program runs");
        assert!(runnable(&file("odd.mp4", b""), 0o755), "already marked to run");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn permissions_read_like_ls() {
        assert_eq!(permission_string(libc::S_IFDIR | 0o755), "drwxr-xr-x");
        assert_eq!(permission_string(libc::S_IFREG | 0o640), "-rw-r-----");
        assert_eq!(permission_string(libc::S_IFREG | 0o4755), "-rwsr-xr-x");
        assert_eq!(permission_string(libc::S_IFDIR | 0o1777), "drwxrwxrwt");
        assert_eq!(permission_string(libc::S_IFREG | 0o2644), "-rw-r-Sr--");
    }

    #[test]
    fn totals_count_folders_files_and_bytes_below_the_selection() {
        let root = std::env::temp_dir().join(format!("boxbox-totals-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/one"), [0; 10]).unwrap();
        std::fs::write(root.join("a/b/two"), [0; 5]).unwrap();
        std::fs::write(root.join("three"), [0; 1]).unwrap();
        let totals = local_totals(&[root.join("a"), root.join("three")], &AtomicBool::new(false)).unwrap();
        assert_eq!(totals, Totals { files: 3, folders: 2, bytes: 16 });
        assert!(local_totals(&[root.clone()], &AtomicBool::new(true)).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
