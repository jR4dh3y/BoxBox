//! Google Drive as a read-only provider, by ID: `my-drive/<folderId>/…/<fileId>`,
//! so two files with one name are two paths. An engine does the talking
//! (`DriveEngine`; Drive's own API in `google::drive`). This side keeps the
//! paths, the names listings bring for this account, and what BoxBox shows:
//! shortcuts stand for their targets, Google's own documents are converted
//! (`formats`), and items that share a name are told apart (`twins`).

mod formats;
mod twins;
#[cfg(test)]
pub(crate) mod files_test;

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::{Context as _, Result};

use formats::FOLDER;
pub(crate) use twins::Twin;

use super::{DriveStats, FileInfo, Form, Hidden, MountPoint, Purpose, Representation, RootKind, ShortcutTo, Unavailable};

/// The one drive a Google account has here.
pub(crate) const MY_DRIVE: &str = "my-drive";
const MY_DRIVE_LABEL: &str = "My Drive";
/// Drive's own name for the top of My Drive.
const ROOT_ID: &str = "root";
/// Bytes are read in chunks this large, so memory stays flat and a cancel lands between chunks.
const CHUNK: usize = 1024 * 1024;
/// The most shortcut targets one listing reads again. The listing waits for
/// each, and twenty `files.get` cost Google's quota what one `files.list`
/// page does; a target past them is read again when its shortcut is used.
const TARGET_REFRESHES: usize = 20;

/// What BoxBox asks of a Drive engine, by Drive ID.
pub(crate) trait DriveEngine: Send + Sync {
    /// Every item in the folder that is not in the trash, across all pages.
    fn list(&self, folder: &str) -> Result<Vec<DriveFile>>;
    /// One item. One that is gone, or not shared with this account, fails with `Gone`.
    fn get(&self, id: &str) -> Result<DriveFile>;
    fn quota(&self) -> Result<Quota>;
    /// The item's bytes as they stream in: its own, or converted to the
    /// `export` type. A refusal that a retry does not change is an
    /// `Unavailable`; an item Drive no longer has fails with `Gone`.
    fn open(&self, id: &str, export: Option<&str>) -> Result<Box<dyn Read + Send>>;
    /// The picture Drive keeps of an item at its thumbnail link, about `edge` pixels across.
    fn thumbnail(&self, link: &str, edge: u32) -> Result<Vec<u8>>;
}

/// Drive has no such item for this account: deleted, or no longer shared.
#[derive(Debug)]
pub(crate) struct Gone(pub String);

impl std::fmt::Display for Gone {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Gone {}

/// An item as an engine reports it, before BoxBox checks it.
pub(crate) struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<i64>,
    pub web_view_link: Option<String>,
    pub thumbnail_link: Option<String>,
    pub owners: Vec<String>,
    pub can_download: bool,
    pub shortcut: Option<Shortcut>,
}

#[derive(Clone)]
pub(crate) struct Shortcut {
    pub target_id: String,
    pub target_mime_type: Option<String>,
}

/// The account's storage, in bytes; no limit is unlimited.
pub(crate) struct Quota {
    pub limit: Option<u64>,
    pub usage: u64,
}

/// What BoxBox keeps of an item, by its ID.
#[derive(Clone)]
struct Known {
    name: String,
    mime_type: String,
    size: Option<u64>,
    modified: Option<i64>,
    /// Always https.
    web_view_link: Option<String>,
    thumbnail_link: Option<String>,
    owners: Vec<String>,
    can_download: bool,
    shortcut: Option<Shortcut>,
    /// The types Google refused to convert it to for their size; for those
    /// it opens in Drive from now on.
    too_large: Vec<String>,
    /// Set when another item in its folder has its name.
    twin: Option<Twin>,
    /// Set from when a listing finds a shortcut to it until it is read
    /// again: a refusal it holds may be out of date.
    unchecked: bool,
}

impl Known {
    fn is_shortcut(&self) -> bool {
        self.mime_type == formats::SHORTCUT
    }

    fn facts(&self) -> formats::Facts<'_> {
        formats::Facts { name: &self.name, extension: None, mime_type: &self.mime_type, can_download: self.can_download, too_large: &self.too_large }
    }
}

pub(super) struct DriveApi {
    connection: String,
    account: String,
    engine: Box<dyn DriveEngine>,
    known: Mutex<HashMap<String, Known>>,
}

impl DriveApi {
    pub(super) fn new(connection: String, account: String, engine: Box<dyn DriveEngine>) -> Self {
        Self { connection, account, engine, known: Mutex::default() }
    }

    pub(super) fn connection(&self) -> &str {
        &self.connection
    }

    pub(super) fn account(&self) -> &str {
        &self.account
    }

    pub(super) fn roots(&self) -> Vec<MountPoint> {
        vec![MountPoint { name: MY_DRIVE.into(), label: Some(MY_DRIVE_LABEL.into()), kind: RootKind::Drive }]
    }

    pub(super) fn drives(&self) -> Result<Vec<DriveStats>> {
        let quota = self.engine.quota()?;
        let total = quota.limit.unwrap_or(0);
        let used_pct = if total > 0 { quota.usage as f64 * 100. / total as f64 } else { 0. };
        Ok(vec![DriveStats {
            name: MY_DRIVE.into(),
            label: Some(MY_DRIVE_LABEL.into()),
            device: None,
            fs_type: None,
            total_bytes: total,
            free_bytes: total.saturating_sub(quota.usage),
            used_bytes: quota.usage,
            used_pct,
            read_only: true,
        }])
    }

    /// A folder's items; a folder shortcut lists its target's.
    pub(super) fn list(&self, path: &str) -> Result<Vec<FileInfo>> {
        let folder = self.folder(item_id(path)?)?;
        let listed = self.engine.list(&folder)?;
        let mut items = Vec::with_capacity(listed.len());
        let mut known = Vec::with_capacity(listed.len());
        for file in listed {
            let (id, item, entry) = check(path, file)?;
            items.push(item);
            known.push((id, entry));
        }
        let entries: Vec<twins::Entry<'_>> = known
            .iter()
            .zip(&items)
            .map(|((id, entry), item)| twins::Entry { id, name: &item.name, modified: item.mod_time, size: (!item.is_dir).then_some(item.size), owner: entry.owners.first().map_or("", String::as_str) })
            .collect();
        let mut twins = twins::twins(&entries);
        let listed: HashSet<&str> = known.iter().map(|(id, _)| id.as_str()).collect();
        let mut seen = HashSet::new();
        let mut targets: Vec<String> = known
            .iter()
            .filter_map(|(_, entry)| entry.shortcut.as_ref())
            .filter(|shortcut| shortcut.target_mime_type.as_deref() != Some(FOLDER) && !listed.contains(shortcut.target_id.as_str()))
            .filter(|shortcut| seen.insert(shortcut.target_id.as_str()))
            .map(|shortcut| shortcut.target_id.clone())
            .collect();
        {
            let mut cache = self.known();
            for (id, mut entry) in known {
                entry.twin = twins.remove(&id);
                remember(&mut cache, id, entry);
            }
            // Only targets BoxBox holds are read again; each stays unchecked until it is.
            targets.retain(|id| match cache.get_mut(id) {
                Some(held) => {
                    held.unchecked = true;
                    true
                }
                None => false,
            });
        }
        self.refresh_targets(targets);
        Ok(items)
    }

    /// Reads again the file shortcuts' targets BoxBox already holds, so a
    /// refresh sees an owner turn downloading back on. A remembered export
    /// refusal lasts while the target is unchanged. One that is gone is
    /// forgotten, so using its shortcut explains it. At most
    /// `TARGET_REFRESHES` are read, and none after a cancel or a failure.
    fn refresh_targets(&self, targets: Vec<String>) {
        for id in targets.into_iter().take(TARGET_REFRESHES) {
            if crate::progress::check().is_err() {
                return;
            }
            match self.reread(&id) {
                Ok(_) => {}
                Err(error) if error.downcast_ref::<Gone>().is_some() => {}
                Err(error) => {
                    log::debug!("cannot refresh the shortcut target {id}: {error:#}");
                    return;
                }
            }
        }
    }

    /// Fetches an item BoxBox holds again, keeping its duplicate-name hint,
    /// which only its own folder's listing knows. One that is gone is forgotten.
    fn reread(&self, id: &str) -> Result<Known> {
        let twin = self.known().get(id).and_then(|held| held.twin.clone());
        let file = self.engine.get(id).inspect_err(|error| {
            if error.downcast_ref::<Gone>().is_some() {
                self.known().remove(id);
            }
        })?;
        let (fresh, _, mut entry) = check("", file)?;
        anyhow::ensure!(fresh == id, "Google Drive answered for {id} with another item");
        entry.twin = twin;
        remember(&mut self.known(), fresh, entry.clone());
        Ok(entry)
    }

    pub(super) fn stat(&self, path: &str) -> Result<FileInfo> {
        let Some((parent, _)) = path.rsplit_once('/') else { anyhow::bail!("{path} is a drive, not an entry") };
        let (id, item, entry) = check(parent, self.engine.get(item_id(path)?)?)?;
        remember(&mut self.known(), id, entry);
        Ok(item)
    }

    /// The name of the item `path` ends in, as the last listing or lookup gave it.
    pub(super) fn label(&self, path: &str) -> Option<String> {
        if path == MY_DRIVE {
            return Some(MY_DRIVE_LABEL.into());
        }
        let id = path.strip_prefix(MY_DRIVE)?.strip_prefix('/')?.rsplit('/').next()?;
        self.known().get(id).map(|known| known.name.clone())
    }

    /// Looks up the folders on `path` whose names no listing brought, as when
    /// a typed path opens. Blocks on the network.
    pub(super) fn resolve_labels(&self, path: &str) -> Result<()> {
        self.look_up_labels(path, |id| !self.known().contains_key(id)).map(|_| ())
    }

    /// Looks up every folder on `path` again, as Refresh asks: a listing
    /// brings only a folder's items, so one renamed since would keep its old
    /// name. Returns whether a name changed. Blocks on the network.
    pub(super) fn refresh_labels(&self, path: &str) -> Result<bool> {
        self.look_up_labels(path, |_| true)
    }

    /// Looks up the folders on `path` that `wanted` picks, and returns whether a name changed.
    fn look_up_labels(&self, path: &str, wanted: impl Fn(&str) -> bool) -> Result<bool> {
        let Some(below) = path.strip_prefix(MY_DRIVE).and_then(|rest| rest.strip_prefix('/')) else { return Ok(false) };
        let mut changed = false;
        for id in below.split('/').filter(|id| valid_id(id) && wanted(id)) {
            let previous = self.known().get(id).map(|known| (known.name.clone(), known.twin.clone()));
            let (id, _, mut entry) = check("", self.engine.get(id)?)?;
            let name = entry.name.clone();
            if let Some((old_name, twin)) = previous {
                entry.twin = twin;
                changed |= old_name != name;
            } else {
                changed = true;
            }
            remember(&mut self.known(), id, entry);
        }
        Ok(changed)
    }

    /// Where the item opens in Google Drive.
    pub(super) fn web_link(&self, path: &str) -> Option<String> {
        self.known_at(path)?.web_view_link
    }

    /// Drive's facts about an item that its listing row does not show.
    pub(super) fn facts(&self, path: &str) -> Vec<(&'static str, String)> {
        let Some(known) = self.known_at(path) else { return Vec::new() };
        let mut facts = Vec::new();
        if let Some(kind) = google_kind(&known.mime_type) {
            facts.push(("Kind", kind.to_string()));
        }
        if !known.owners.is_empty() {
            facts.push(("Owner", known.owners.join(", ")));
        }
        if let Some(shortcut) = &known.shortcut {
            let target = self.known().get(&shortcut.target_id).map_or_else(|| shortcut.target_id.clone(), |target| target.name.clone());
            let folder = shortcut.target_mime_type.as_deref() == Some(FOLDER);
            facts.push(("Shortcut to", if folder { format!("{target} (folder)") } else { target }));
        }
        if !known.can_download {
            facts.push(("Download", "Turned off by its owner".into()));
        }
        if known.twin.is_some() {
            facts.push(("Drive ID", path.rsplit('/').next().unwrap_or_default().to_string()));
        }
        facts
    }

    /// What the item gives for `purpose`, from what listings brought. A
    /// shortcut gives its target, under its own name.
    pub(super) fn representation(&self, item: &FileInfo, purpose: Purpose) -> Representation {
        let Some(known) = self.known_at(&item.path) else {
            let mime_type = if item.is_dir { FOLDER } else { "application/octet-stream" };
            return formats::represent(&formats::Facts { name: &item.name, extension: None, mime_type, can_download: true, too_large: &[] }, purpose);
        };
        let Some(shortcut) = &known.shortcut else { return formats::represent(&known.facts(), purpose) };
        match self.known().get(&shortcut.target_id) {
            // Under its own name, with its target's extension for files, so its app opens it.
            Some(target) => {
                let extension = (target.mime_type != FOLDER).then(|| formats::extension_of(&target.name)).flatten();
                let facts = formats::Facts { name: &known.name, extension, ..target.facts() };
                // Using it reads the target again (`source`), which then decides.
                let facts = if target.unchecked { formats::Facts { can_download: true, too_large: &[], ..facts } } else { facts };
                formats::represent(&facts, purpose)
            }
            None => {
                let mime_type = shortcut.target_mime_type.as_deref().unwrap_or("application/octet-stream");
                formats::represent(&formats::Facts { name: &known.name, extension: None, mime_type, can_download: true, too_large: &[] }, purpose)
            }
        }
    }

    pub(super) fn shortcut(&self, path: &str) -> Option<ShortcutTo> {
        let known = self.known_at(path).filter(Known::is_shortcut)?;
        let Some(shortcut) = known.shortcut else { return Some(ShortcutTo { folder: false, target: None }) };
        let target = self.known().get(&shortcut.target_id).map(|target| target.name.clone());
        Some(ShortcutTo { folder: shortcut.target_mime_type.as_deref() == Some(FOLDER), target })
    }

    /// `item` as its shortcut's target, fetched by ID; any other item as it is.
    pub(super) fn resolve(&self, item: &FileInfo) -> Result<FileInfo> {
        let id = item_id(&item.path)?;
        if !self.known_at(&item.path).is_some_and(|known| known.is_shortcut()) {
            return Ok(item.clone());
        }
        let (_, target) = self.source(id)?;
        Ok(FileInfo { size: target.size.unwrap_or(0), is_dir: target.mime_type == FOLDER, mod_time: target.modified, ..item.clone() })
    }

    /// The Drive ID of the folder `path` shows: a shortcut's target's, `root` for My Drive.
    pub(super) fn folder_identity(&self, path: &str) -> Option<String> {
        let id = item_id(path).ok()?;
        let known = self.known().get(id).cloned();
        Some(known.and_then(|known| known.shortcut).map_or_else(|| id.to_string(), |shortcut| shortcut.target_id))
    }

    pub(super) fn twin(&self, path: &str) -> Option<Twin> {
        self.known_at(path)?.twin
    }

    /// Writes the item's bytes for `purpose` into `dir` under `item.name`,
    /// which the caller has made its representation's name. At most `limit`
    /// bytes are taken, in chunks, stopping when the transfer is cancelled;
    /// a file not wholly written is removed.
    pub(super) fn download(&self, item: &FileInfo, purpose: Purpose, dir: &Path, limit: Option<u64>) -> Result<PathBuf> {
        anyhow::ensure!(!item.is_dir, "a Google Drive folder is copied item by item");
        anyhow::ensure!(!matches!(item.name.as_str(), "" | "." | "..") && !item.name.contains(['/', '\\', '\0']), "{:?} is not a safe file name", item.name);
        let own_id = item_id(&item.path)?;
        let (id, known) = self.source(own_id)?;
        let representation = formats::represent(&known.facts(), purpose);
        let export = match representation.form {
            Form::Own => None,
            Form::Export => representation.mime_type.as_deref(),
            Form::WebOnly(reason) => return Err(Unavailable::WebOnly(reason).into()),
        };
        // A conversion's size is known only as it arrives, so the transfer
        // shows its bytes so far, from the request on: Google may take a while.
        if export.is_some() {
            crate::progress::arriving();
        }
        let mut reader = match self.engine.open(&id, export) {
            Ok(reader) => reader,
            Err(error) => {
                if super::unavailable(&error) == Some(Unavailable::WebOnly(super::WebOnly::TooLargeToExport)) {
                    if let (Some(known), Some(refused)) = (self.known().get_mut(&id), export) {
                        if !known.too_large.iter().any(|earlier| earlier == refused) {
                            known.too_large.push(refused.to_string());
                        }
                    }
                }
                // A shortcut's target went since it was looked up: asked again next time.
                if id != own_id && error.downcast_ref::<Gone>().is_some() {
                    self.known().remove(&id);
                    return Err(Unavailable::BrokenShortcut.into());
                }
                return Err(error);
            }
        };
        let target = dir.join(&item.name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&target).with_context(|| format!("cannot create {} without overwriting an existing file", target.display()))?;
        let converted = export.is_some();
        let copied = crate::progress::attempt(|| -> Result<()> {
            let mut buffer = vec![0u8; CHUNK];
            let mut written = 0u64;
            loop {
                crate::progress::check()?;
                let read = reader.read(&mut buffer).context("the download from Google Drive stopped")?;
                if read == 0 {
                    return Ok(());
                }
                written += read as u64;
                if let Some(limit) = limit.filter(|limit| written > *limit) {
                    anyhow::bail!("the file is larger than {}", crate::format::file_size(limit));
                }
                file.write_all(&buffer[..read])?;
                match converted {
                    true => crate::progress::arrived(read as u64),
                    false => crate::progress::advance(read as u64),
                }
            }
        });
        if let Err(error) = copied {
            drop(file);
            let _ = fs::remove_file(&target);
            return Err(error).with_context(|| format!("cannot download {}", item.name));
        }
        Ok(target)
    }

    /// Whether this item may have a Drive thumbnail to fetch (its own, or a
    /// file shortcut's target's), regardless of whether its name has an extension.
    pub(super) fn has_thumbnail(&self, path: &str) -> bool {
        let Some(known) = self.known_at(path) else { return false };
        if known.mime_type == FOLDER {
            return false;
        }
        if known.thumbnail_link.is_some() {
            return true;
        }
        let Some(shortcut) = known.shortcut else { return false };
        if shortcut.target_mime_type.as_deref() == Some(FOLDER) {
            return false;
        }
        match self.known().get(&shortcut.target_id) {
            Some(target) => target.thumbnail_link.is_some(),
            None => true,
        }
    }

    /// The modification time and size that identify an item's current preview:
    /// for a file shortcut whose target is cached, the target's own values, so
    /// refreshing after the target changes invalidates the Details preview.
    pub(super) fn preview_stamp(&self, item: &FileInfo) -> (Option<i64>, u64) {
        let Some(known) = self.known_at(&item.path) else { return (item.mod_time, item.size) };
        if let Some(shortcut) = &known.shortcut {
            if shortcut.target_mime_type.as_deref() != Some(FOLDER) {
                if let Some(target) = self.known().get(&shortcut.target_id) {
                    return (target.modified, target.size.unwrap_or(0));
                }
            }
        }
        (item.mod_time, item.size)
    }

    /// The thumbnail Drive made of the item. A shortcut shows its own when
    /// Drive has one, else its target's, which is looked up by ID when no
    /// listing brought it: one request for a tile on screen, as the
    /// thumbnail itself is.
    pub(super) fn thumbnail(&self, path: &str, edge: u32) -> Result<Vec<u8>> {
        let known = self.known_at(path).context("Google Drive has not listed this item")?;
        let link = match (&known.shortcut, known.thumbnail_link) {
            (Some(shortcut), None) => {
                // Not in the match: its lock would be held while the lookup takes it again.
                let held = self.known().get(&shortcut.target_id).cloned();
                match held {
                    Some(target) => target.thumbnail_link,
                    None => self.reread(&shortcut.target_id)?.thumbnail_link,
                }
            }
            (_, link) => link,
        };
        self.engine.thumbnail(&link.context("Google Drive has no thumbnail of this item")?, edge)
    }

    /// The folder a path's last ID lists: a folder shortcut's target.
    fn folder(&self, id: &str) -> Result<String> {
        if id == ROOT_ID {
            return Ok(id.to_string());
        }
        // Not in the match: its lock would be held while the lookup takes it again.
        let cached = self.known().get(id).cloned();
        let known = match cached {
            Some(known) => known,
            None => self.lookup(id)?,
        };
        if !known.is_shortcut() {
            return Ok(id.to_string());
        }
        Ok(self.source(id)?.0)
    }

    /// The item whose bytes `id` stands for, by ID: itself, or a shortcut's
    /// target, looked up once. A target that is gone or no longer shared is
    /// a `BrokenShortcut`.
    fn source(&self, id: &str) -> Result<(String, Known)> {
        // Not in the match: its lock would be held while the lookup takes it again.
        let cached = self.known().get(id).cloned();
        let known = match cached {
            Some(known) => known,
            None => self.lookup(id)?,
        };
        if !known.is_shortcut() {
            return Ok((id.to_string(), known));
        }
        let Some(shortcut) = known.shortcut else { return Err(Unavailable::BrokenShortcut.into()) };
        if let Some(target) = self.known().get(&shortcut.target_id).filter(|target| !target.unchecked).cloned() {
            return Ok((shortcut.target_id, target));
        }
        match self.reread(&shortcut.target_id) {
            Ok(target) => Ok((shortcut.target_id, target)),
            Err(error) if error.downcast_ref::<Gone>().is_some() => Err(Unavailable::BrokenShortcut.into()),
            Err(error) => Err(error),
        }
    }

    /// Fetches one item and keeps what it says.
    fn lookup(&self, id: &str) -> Result<Known> {
        let (id, _, entry) = check("", self.engine.get(id)?)?;
        remember(&mut self.known(), id, entry.clone());
        Ok(entry)
    }

    fn known_at(&self, path: &str) -> Option<Known> {
        let id = path.strip_prefix(MY_DRIVE)?.strip_prefix('/')?.rsplit('/').next()?;
        self.known().get(id).cloned()
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps what Drive now says of the item `id`. Refusals to convert it for
/// their size, which Google gives only when asked, last while the item is
/// unchanged, so a refresh does not ask again.
fn remember(cache: &mut HashMap<String, Known>, id: String, mut entry: Known) {
    if let Some(old) = cache.remove(&id).filter(|old| old.modified == entry.modified) {
        entry.too_large = old.too_large;
    }
    cache.insert(id, entry);
}

/// The Drive ID a virtual path ends in: `root` for My Drive itself.
fn item_id(path: &str) -> Result<&str> {
    let mut segments = path.split('/');
    anyhow::ensure!(segments.next() == Some(MY_DRIVE), "{path} is not in My Drive");
    let mut id = ROOT_ID;
    for segment in segments {
        anyhow::ensure!(valid_id(segment), "{path} is not a Google Drive location");
        id = segment;
    }
    Ok(id)
}

/// Drive IDs are letters, digits, `-` and `_`, so one is safe in a path, a
/// URL and a Drive query.
fn valid_id(id: &str) -> bool {
    (1..=256).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// An engine's item as BoxBox lists it under `parent`. A folder shortcut
/// lists as a folder, which opens its target.
fn check(parent: &str, file: DriveFile) -> Result<(String, FileInfo, Known)> {
    anyhow::ensure!(valid_id(&file.id), "Google Drive sent an item with the ID {:?}", file.id);
    let name = display_name(&file.name);
    let shortcut = file.shortcut.filter(|shortcut| valid_id(&shortcut.target_id));
    let to_folder = shortcut.as_ref().is_some_and(|shortcut| shortcut.target_mime_type.as_deref() == Some(FOLDER));
    let item = FileInfo {
        name: name.clone(),
        path: format!("{parent}/{}", file.id),
        size: file.size.unwrap_or(0),
        is_dir: file.mime_type == FOLDER || (file.mime_type == formats::SHORTCUT && to_folder),
        hidden: Hidden::No,
        mod_time: file.modified,
    };
    let https = |link: Option<String>| link.filter(|link| link.starts_with("https://") && !link.chars().any(|letter| letter.is_control() || letter.is_whitespace()));
    let known = Known {
        name,
        size: file.size,
        modified: file.modified,
        web_view_link: https(file.web_view_link),
        thumbnail_link: file.thumbnail_link.filter(|link| !link.chars().any(|letter| letter.is_control() || letter.is_whitespace())),
        owners: file.owners.iter().map(|owner| display_name(owner)).collect(),
        can_download: file.can_download,
        shortcut,
        too_large: Vec::new(),
        twin: None,
        unchecked: false,
        mime_type: file.mime_type,
    };
    Ok((file.id, item, known))
}

/// A name as BoxBox shows it. Control and bidirectional-override characters
/// become U+FFFD and a slash becomes U+2215, so a name cannot break a line,
/// reorder what follows it, or pass for a path. Names that match stay as
/// they are; their IDs keep them apart.
fn display_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .map(|letter| match letter {
            '/' => '\u{2215}',
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
            letter if letter.is_control() => '\u{fffd}',
            letter => letter,
        })
        .collect();
    if name.trim().is_empty() { "Untitled".into() } else { name }
}

/// What a Google-made item is, as Drive names it.
fn google_kind(mime_type: &str) -> Option<&'static str> {
    Some(match mime_type.strip_prefix("application/vnd.google-apps.")? {
        "folder" => return None,
        "document" => "Google Docs document",
        "spreadsheet" => "Google Sheets spreadsheet",
        "presentation" => "Google Slides presentation",
        "drawing" => "Google Drawings drawing",
        "form" => "Google Forms form",
        "shortcut" => "Shortcut",
        _ => "Google Drive item",
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::google::fake::{FakeServer, Reply};
    use crate::google::oauth::AccessToken;
    use crate::google::Endpoints;

    pub(crate) fn file(id: &str, name: &str, folder: bool) -> String {
        let mime = if folder { FOLDER } else { "application/pdf" };
        let name = serde_json::to_string(name).unwrap();
        format!(r#"{{"id":"{id}","name":{name},"mimeType":"{mime}","size":"12","modifiedTime":"2026-01-02T03:04:05.000Z","webViewLink":"https://drive.google.com/file/d/{id}/view","owners":[{{"displayName":"Ann"}}],"capabilities":{{"canDownload":true}}}}"#)
    }

    /// A Drive provider on a fake Google that answers `reply`, already signed in.
    pub(crate) fn drive(reply: impl Fn(&crate::google::fake::Request) -> Reply + Send + 'static) -> (FakeServer, DriveApi) {
        let server = FakeServer::start(reply);
        let endpoints = Endpoints { authorize: String::new(), token: format!("{}/token", server.url), revoke: String::new(), drive: format!("{}/drive/v3", server.url) };
        let access = AccessToken { value: "token".into(), expires: Instant::now() + Duration::from_secs(3600) };
        let engine = crate::google::drive::DriveV3::new(Arc::new(crate::google::session::signed_in(endpoints, "refresh", Some(access))));
        (server, DriveApi::new("drive-1".into(), "ann@example.com".into(), Box::new(engine)))
    }

    fn names(items: &[FileInfo]) -> Vec<(&str, &str)> {
        items.iter().map(|item| (item.name.as_str(), item.path.as_str())).collect()
    }

    #[test]
    fn a_folder_is_listed_by_id_across_its_pages() {
        let (google, drive) = drive(|request| match request.query("pageToken").as_deref() {
            None => Reply::json(format!(r#"{{"nextPageToken":"page-2","files":[{}]}}"#, file("f1", "a.txt", false))),
            Some("page-2") => Reply::json(format!(r#"{{"files":[{},{}]}}"#, file("d1", "Docs", true), file("f2", "b.txt", false))),
            Some(_) => Reply::status(400, "{}"),
        });
        let items = drive.list(MY_DRIVE).unwrap();
        assert_eq!(names(&items), [("a.txt", "my-drive/f1"), ("Docs", "my-drive/d1"), ("b.txt", "my-drive/f2")]);
        assert!(items[1].is_dir && !items[0].is_dir);
        assert_eq!((items[0].size, items[0].mod_time), (12, Some(1_767_323_045_000)));
        google.with_requests(|requests| {
            assert_eq!(requests.len(), 2);
            for request in requests {
                assert_eq!(request.path(), "/drive/v3/files");
                assert_eq!(request.query("q").as_deref(), Some("'root' in parents and trashed = false"));
                assert!(request.query("fields").unwrap().starts_with("nextPageToken,files(id,name,"));
                assert_eq!(request.header("authorization"), Some("Bearer token"));
            }
        });
        // Inside a folder, its own ID is the parent.
        drive.list("my-drive/d1").unwrap();
        google.with_requests(|requests| assert_eq!(requests[2].query("q").as_deref(), Some("'d1' in parents and trashed = false")));
    }

    #[test]
    fn two_files_with_one_name_are_two_paths() {
        let (_google, drive) = drive(|_| Reply::json(format!(r#"{{"files":[{},{}]}}"#, file("first", "report.pdf", false), file("second", "report.pdf", false))));
        let items = drive.list(MY_DRIVE).unwrap();
        assert_eq!(names(&items), [("report.pdf", "my-drive/first"), ("report.pdf", "my-drive/second")], "neither is renamed");
        assert_eq!(drive.web_link("my-drive/second").as_deref(), Some("https://drive.google.com/file/d/second/view"));
    }

    #[test]
    fn listed_names_label_the_path_and_missing_ones_are_looked_up_once() {
        let (google, drive) = drive(|request| match request.path() {
            "/drive/v3/files" => Reply::json(format!(r#"{{"files":[{}]}}"#, file("d1", "Docs", true))),
            "/drive/v3/files/d9" => Reply::json(file("d9", "Typed", true)),
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found: x."}}"#),
        });
        assert_eq!(drive.label(MY_DRIVE).as_deref(), Some("My Drive"));
        assert_eq!(drive.label("my-drive/d1"), None);
        drive.list(MY_DRIVE).unwrap();
        assert_eq!(drive.label("my-drive/d1").as_deref(), Some("Docs"));
        drive.resolve_labels("my-drive/d1/d9").unwrap();
        drive.resolve_labels("my-drive/d1/d9").unwrap();
        assert_eq!(drive.label("my-drive/d1/d9").as_deref(), Some("Typed"));
        assert_eq!(google.lines().iter().filter(|line| line.starts_with("GET /drive/v3/files/d9?")).count(), 1, "looked up once");
        let error = drive.resolve_labels("my-drive/gone").unwrap_err();
        assert!(format!("{error:#}").contains("File not found"), "{error:#}");
    }

    #[test]
    fn refresh_reads_every_folder_name_on_the_path_again() {
        let renamed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let name = renamed.clone();
        let (google, drive) = drive(move |request| {
            let docs = if name.load(std::sync::atomic::Ordering::SeqCst) { "Papers" } else { "Docs" };
            match request.path() {
                "/drive/v3/files" => match request.query("q").as_deref() {
                    Some("'root' in parents and trashed = false") => Reply::json(format!(r#"{{"files":[{}]}}"#, file("d1", docs, true))),
                    Some("'d1' in parents and trashed = false") => Reply::json(format!(r#"{{"files":[{}]}}"#, file("d2", "Inner", true))),
                    _ => Reply::json(r#"{"files":[]}"#),
                },
                "/drive/v3/files/d1" => Reply::json(file("d1", docs, true)),
                "/drive/v3/files/d2" => Reply::json(file("d2", "Inner", true)),
                _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found: x."}}"#),
            }
        });
        drive.list(MY_DRIVE).unwrap();
        drive.list("my-drive/d1").unwrap();
        renamed.store(true, std::sync::atomic::Ordering::SeqCst);
        // Opening the folders again keeps the names listings brought.
        drive.resolve_labels("my-drive/d1/d2").unwrap();
        drive.list("my-drive/d1/d2").unwrap();
        assert_eq!(drive.label("my-drive/d1").as_deref(), Some("Docs"));
        let asked = google.lines().len();
        assert!(drive.refresh_labels("my-drive/d1/d2").unwrap(), "a name changed");
        assert_eq!(drive.label("my-drive/d1").as_deref(), Some("Papers"));
        assert_eq!(drive.label("my-drive/d1/d2").as_deref(), Some("Inner"));
        let lines: Vec<_> = google.lines()[asked..].iter().map(|line| line.split('?').next().unwrap().to_string()).collect();
        assert_eq!(lines, ["GET /drive/v3/files/d1", "GET /drive/v3/files/d2"], "one lookup per folder");
        assert!(!drive.refresh_labels("my-drive/d1/d2").unwrap(), "no name changed");
        assert!(!drive.refresh_labels(MY_DRIVE).unwrap());
        assert_eq!(google.lines().len(), asked + 4, "My Drive's own name is not asked for");
    }

    #[test]
    fn hostile_names_and_ids_are_made_safe_or_refused() {
        let (_google, drive) = drive(|request| match request.query("q").as_deref() {
            Some("'root' in parents and trashed = false") => Reply::json(format!(
                r#"{{"files":[{},{}]}}"#,
                file("f1", "a/b\u{0}\u{202e}fdp.exe\n", false),
                file("f2", " ", false)
            )),
            _ => Reply::json(format!(r#"{{"files":[{}]}}"#, file("../escape", "x", false))),
        });
        let items = drive.list(MY_DRIVE).unwrap();
        assert_eq!(names(&items), [("a\u{2215}b\u{fffd}\u{fffd}fdp.exe\u{fffd}", "my-drive/f1"), ("Untitled", "my-drive/f2")]);
        assert!(drive.list("my-drive/f1").is_err(), "an ID that could leave its folder is refused");
        for path in ["my-drive/..", "my-drive/a b", "other/f1", "my-drive//f1"] {
            assert!(drive.list(path).is_err(), "{path}");
        }
    }

    #[test]
    fn only_https_links_open_and_facts_come_from_drive() {
        let (_google, drive) = drive(|_| {
            Reply::json(r#"{"files":[
                {"id":"s1","name":"Link","mimeType":"application/vnd.google-apps.shortcut","webViewLink":"javascript:alert(1)","shortcutDetails":{"targetId":"d1","targetMimeType":"application/vnd.google-apps.folder"},"owners":[{"emailAddress":"bo@example.org"}]},
                {"id":"g1","name":"Plan","mimeType":"application/vnd.google-apps.document","webViewLink":"https://docs.google.com/document/d/g1/edit","capabilities":{"canDownload":false}}]}"#)
        });
        drive.list(MY_DRIVE).unwrap();
        assert_eq!(drive.web_link("my-drive/s1"), None);
        assert_eq!(drive.facts("my-drive/s1"), [("Kind", "Shortcut".into()), ("Owner", "bo@example.org".into()), ("Shortcut to", "d1 (folder)".into())]);
        assert_eq!(drive.facts("my-drive/g1"), [("Kind", "Google Docs document".into()), ("Download", "Turned off by its owner".into())]);
    }

    #[test]
    fn my_drive_is_the_one_read_only_drive() {
        let (_google, drive) = drive(|_| Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"250"}}"#));
        let stats = drive.drives().unwrap();
        assert_eq!((stats[0].name.as_str(), stats[0].display_name(), stats[0].free_bytes, stats[0].used_pct, stats[0].read_only), (MY_DRIVE, "My Drive", 750, 25., true));
        assert_eq!(drive.roots()[0].name, MY_DRIVE);
        assert!(drive.stat(MY_DRIVE).is_err(), "a drive is not an entry");
    }
}
