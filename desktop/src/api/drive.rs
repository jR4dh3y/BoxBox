//! Google Drive as a provider, by ID: `my-drive/<folderId>/…/<fileId>`, so
//! two files with one name are two paths. An engine does the talking
//! (`DriveEngine`: Drive's own API in `google::drive`, or a remote rclone on
//! this computer has, in `rclone::drive`). This side keeps the
//! paths, the names listings bring for this account, and what BoxBox shows:
//! shortcuts stand for their targets, Google's own documents are converted
//! (`formats`), and items that share a name are told apart (`twins`). Drive's
//! own search (`search`) places each result by its folders. Nothing in Drive
//! is renamed or deleted; files and folders are added once the engine and
//! the sign-in allow it.

pub(super) mod formats;
pub(crate) mod search;
mod twins;
#[cfg(test)]
pub(crate) mod files_test;
#[cfg(test)]
mod results_test;

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::{Context as _, Result};

pub(crate) use formats::{FOLDER, SHORTCUT};
use search::{Filters, Results, Scope};
pub(crate) use twins::Twin;

use super::{DriveStats, FileInfo, Form, Hidden, MountPoint, Purpose, Representation, RootKind, ShortcutTo, Unavailable, Upload};
use crate::search::Run;

/// The one drive a Google account has here.
pub(crate) const MY_DRIVE: &str = "my-drive";
const MY_DRIVE_LABEL: &str = "My Drive";
/// What others shared with the account, as Drive's own Shared with me lists
/// it. Search results that are not in My Drive sit below it.
pub(crate) const SHARED_WITH_ME: &str = "shared-with-me";
const SHARED_WITH_ME_LABEL: &str = "Shared with me";
/// The top of search results whose way up a search did not read to My
/// Drive or Shared with me: it stopped looking up folders, for its budget,
/// or a folder on the way is gone. Their paths start at the highest folder
/// it read.
const UNKNOWN_FOLDER: &str = "unknown-folder";
const UNKNOWN_FOLDER_LABEL: &str = "Unknown folder";
/// Drive's own name for the top of My Drive.
const ROOT_ID: &str = "root";
/// Drive nests folders at most 100 deep.
const MAX_DEPTH: usize = 100;
/// Folder lookups sent at once while search results are placed.
const LOOKUPS: usize = 8;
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
    /// Everything Shared with me lists, across all pages.
    fn shared_with_me(&self) -> Result<Vec<DriveFile>>;
    /// One page of what matches `query`, from where `page` says the last one ended.
    fn search(&self, query: &search::Query, page: Option<&str>) -> Result<search::Page>;
    /// One item. One that is gone, or not shared with this account, fails with `Gone`.
    fn get(&self, id: &str) -> Result<DriveFile>;
    fn quota(&self) -> Result<Quota>;
    /// The item's bytes: its own, or converted to the `export` type, for a
    /// file in `dir`. A refusal that a retry does not change is an
    /// `Unavailable`; an item Drive no longer has fails with `Gone`.
    fn open(&self, id: &str, export: Option<&str>, dir: &Path) -> Result<Bytes>;
    /// The picture Drive keeps of an item at its thumbnail link, about `edge` pixels across.
    fn thumbnail(&self, link: &str, edge: u32) -> Result<Vec<u8>>;
    /// What it can do beyond listing and fetching bytes, so the window offers only that.
    fn offers(&self) -> Offers;
    /// The items in the folder named exactly `name`, not in the trash.
    fn named(&self, _folder: &str, _name: &str) -> Result<Vec<DriveFile>> {
        anyhow::bail!(NO_UPLOADS)
    }
    fn create_folder(&self, _parent: &str, _name: &str) -> Result<DriveFile> {
        anyhow::bail!(NO_UPLOADS)
    }
    /// The file at `source` uploaded, once Drive confirms its size and MD5.
    fn upload(&self, _source: &Path, _to: UploadTo<'_>) -> Result<DriveFile> {
        anyhow::bail!(NO_UPLOADS)
    }
}

const NO_UPLOADS: &str = "BoxBox cannot add files here";

/// Where an upload goes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum UploadTo<'a> {
    /// A new file `name` in the folder `parent`, by its ID.
    New { parent: &'a str, name: &'a str },
    /// The next version of the file `id`, which keeps its ID and name.
    Version { id: &'a str },
}

/// How an engine gives an item's bytes.
pub(crate) enum Bytes {
    /// As they stream in, for BoxBox to write.
    Stream(Box<dyn Read + Send>),
    /// In a file the engine writes itself, in the folder they are for, so
    /// the finished file is moved into place instead of copied.
    File(Box<dyn Filling>),
}

/// A file an engine is writing.
pub(crate) trait Filling: Send {
    /// Waits until the file has grown, and says by how many bytes: 0 once it is complete.
    fn grow(&mut self) -> Result<u64>;
    /// Moves the complete file to `target`, in place of what is there.
    fn keep(self: Box<Self>, target: &Path) -> Result<()>;
}

/// What an engine can do beyond listing and fetching bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Offers {
    pub thumbnails: bool,
    /// Pages of results for words and filters, bounded and scoped as asked.
    pub search: bool,
    /// Whether files can be added (`named`, `create_folder`, `upload`). An
    /// engine that cannot ask for that says `Upload::No` and stays read-only.
    pub upload: Upload,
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
#[derive(Clone)]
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
    /// The folder it is in, when this account can see it; `root` or My
    /// Drive's own ID at the top of My Drive.
    pub parent: Option<String>,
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
    /// As `DriveFile::parent`.
    parent: Option<String>,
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

    /// Whether it lists as a folder: one, or a shortcut to one.
    fn is_dir(&self) -> bool {
        self.mime_type == FOLDER || (self.is_shortcut() && self.shortcut.as_ref().is_some_and(|shortcut| shortcut.target_mime_type.as_deref() == Some(FOLDER)))
    }

    /// The item `id` as telling it apart from same-named ones goes.
    fn twin_entry<'a>(&'a self, id: &'a str) -> twins::Entry<'a> {
        let size = (!self.is_dir()).then_some(self.size.unwrap_or(0));
        twins::Entry { id, name: &self.name, modified: self.modified, size, owner: self.owners.first().map_or("", String::as_str) }
    }
}

/// Where an item sits, as far as what BoxBox knows tells.
enum Place {
    /// The IDs from the top of My Drive down to the item.
    MyDrive(Vec<String>),
    /// The same from the highest folder this account can see, outside My Drive.
    Shared(Vec<String>),
    /// `folder` on the way has not been read: not looked up, or gone;
    /// `below` are the IDs from the folder under it down to the item.
    Unknown { folder: String, below: Vec<String> },
}

pub(super) struct DriveApi {
    connection: String,
    account: String,
    /// What the top of the drive is called: My Drive, or an rclone remote's name.
    top: String,
    engine: Box<dyn DriveEngine>,
    known: Mutex<HashMap<String, Known>>,
    /// My Drive's own ID, which parents name in place of `root`.
    root: Mutex<Option<String>>,
}

impl DriveApi {
    pub(super) fn new(connection: String, account: String, engine: Box<dyn DriveEngine>) -> Self {
        Self { connection, account, top: MY_DRIVE_LABEL.into(), engine, known: Mutex::default(), root: Mutex::default() }
    }

    /// The drive with its top called `top`.
    pub(super) fn with_top(self, top: String) -> Self {
        Self { top, ..self }
    }

    pub(super) fn offers(&self) -> Offers {
        self.engine.offers()
    }

    pub(super) fn connection(&self) -> &str {
        &self.connection
    }

    pub(super) fn account(&self) -> &str {
        &self.account
    }

    pub(super) fn roots(&self) -> Vec<MountPoint> {
        vec![MountPoint { name: MY_DRIVE.into(), label: Some(self.top.clone()), kind: RootKind::Drive }]
    }

    pub(super) fn drives(&self) -> Result<Vec<DriveStats>> {
        let quota = self.engine.quota()?;
        let total = quota.limit.unwrap_or(0);
        let used_pct = if total > 0 { quota.usage as f64 * 100. / total as f64 } else { 0. };
        Ok(vec![DriveStats {
            name: MY_DRIVE.into(),
            label: Some(self.top.clone()),
            device: None,
            fs_type: None,
            total_bytes: total,
            free_bytes: total.saturating_sub(quota.usage),
            used_bytes: quota.usage,
            used_pct,
            read_only: self.uploads() == Upload::No,
        }])
    }

    pub(super) fn uploads(&self) -> Upload {
        self.engine.offers().upload
    }

    /// Makes a folder `name` in the folder at `parent`; a folder shortcut adds to its target.
    pub(super) fn create_directory(&self, parent: &str, name: &str) -> Result<FileInfo> {
        let folder = self.writable_folder(parent)?;
        self.keep(parent, self.engine.create_folder(&folder, name)?)
    }

    /// Uploads `source` into the folder at `parent`, under the file's own name.
    pub(super) fn import_file(&self, source: &Path, parent: &str) -> Result<FileInfo> {
        let name = source.file_name().and_then(|name| name.to_str()).context("the file has no name BoxBox can upload")?;
        let folder = self.writable_folder(parent)?;
        self.keep(parent, self.engine.upload(source, UploadTo::New { parent: &folder, name })?)
    }

    /// Uploads `source` as the next version of the file at `existing`.
    pub(super) fn replace_file(&self, source: &Path, existing: &str) -> Result<FileInfo> {
        let (parent, _) = existing.rsplit_once('/').context("a drive is not a file")?;
        let id = folder_id(existing)?;
        anyhow::ensure!(self.uploads() == Upload::Yes, NOT_ALLOWED);
        anyhow::ensure!(self.has_own_bytes(existing), "Only a file with bytes of its own can get a new version");
        self.keep(parent, self.engine.upload(source, UploadTo::Version { id })?)
    }

    /// The item named `name` in the folder at `parent`, a folder or not as
    /// `is_dir` says: in Drive a file and a folder can share a name. Of two
    /// that match, the first.
    pub(super) fn existing(&self, parent: &str, name: &str, is_dir: bool) -> Result<Option<FileInfo>> {
        let folder = self.folder(folder_id(parent)?)?;
        for file in self.engine.named(&folder, name)? {
            let (id, item, entry) = check(parent, file)?;
            remember(&mut self.known(), id, entry);
            if item.is_dir == is_dir {
                return Ok(Some(item));
            }
        }
        Ok(None)
    }

    /// Whether the item at `path` is a file with bytes of its own, which a
    /// new version can replace: not a folder, a shortcut or a Google document.
    pub(super) fn has_own_bytes(&self, path: &str) -> bool {
        self.known_at(path).is_some_and(|known| own_bytes(&known))
    }

    /// The Drive ID of the folder at `parent` that new items go into, once
    /// the sign-in allows adding them.
    fn writable_folder(&self, parent: &str) -> Result<String> {
        anyhow::ensure!(self.uploads() == Upload::Yes, NOT_ALLOWED);
        self.folder(folder_id(parent)?)
    }

    /// Keeps what Drive said of an item it just made in `parent`.
    fn keep(&self, parent: &str, made: DriveFile) -> Result<FileInfo> {
        let (id, item, entry) = check(parent, made)?;
        remember(&mut self.known(), id, entry);
        Ok(item)
    }

    /// A folder's items; a folder shortcut lists its target's.
    pub(super) fn list(&self, path: &str) -> Result<Vec<FileInfo>> {
        let listed = match item_id(path)? {
            Some(id) => self.engine.list(&self.folder(id)?)?,
            None => self.engine.shared_with_me()?,
        };
        let mut items = Vec::with_capacity(listed.len());
        let mut known = Vec::with_capacity(listed.len());
        for file in listed {
            let (id, item, entry) = check(path, file)?;
            items.push(item);
            known.push((id, entry));
        }
        let entries: Vec<twins::Entry<'_>> = known.iter().map(|(id, entry)| entry.twin_entry(id)).collect();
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
        let (Some((parent, _)), Some(id)) = (path.rsplit_once('/'), item_id(path)?) else { anyhow::bail!("{path} is a drive, not an entry") };
        let (id, item, entry) = check(parent, self.engine.get(id)?)?;
        remember(&mut self.known(), id, entry);
        Ok(item)
    }

    /// Whether a search from `path` can keep to that folder. Shared with me
    /// is a list, not a folder.
    pub(super) fn searches_folder(&self, path: &str) -> bool {
        matches!(item_id(path), Ok(Some(_)))
    }

    /// One page of Drive's matches for `text` and `filters`, searched from the
    /// folder at `path`. A result's path runs from the top of My Drive, or of
    /// Shared with me, through its folders, so it opens as it does from its
    /// folder; a folder-only search's results sit in `path`, as a listing's
    /// do. `run` is this search's own, from its first page on: it is read
    /// before every request, keeps which items the search has read, and
    /// holds what is left of its budget for folder and shortcut target
    /// lookups. A page Drive sends empty comes back as it is, with its
    /// token. Blocks on the network.
    pub(super) fn search(&self, path: &str, text: &str, filters: &Filters, now: chrono::DateTime<chrono::Local>, page: Option<&str>, run: &Run) -> Result<Results> {
        let folder = match filters.scope {
            Scope::Everywhere => None,
            // Inside a folder shortcut, its target's children.
            Scope::ThisFolder => match item_id(path)? {
                Some(_) => self.folder_identity(path),
                None => anyhow::bail!("{SHARED_WITH_ME_LABEL} is a list, not a folder to search in"),
            },
        };
        let query = filters.query(text, folder.as_deref(), now);
        running(run)?;
        let found = self.engine.search(&query, page)?;
        let items = match folder {
            Some(_) => {
                let mut items = Vec::with_capacity(found.files.len());
                for file in found.files {
                    let (id, item, entry) = check(path, file)?;
                    self.learn_placed(run, id, entry);
                    items.push(item);
                }
                items
            }
            None => self.place(path, found.files, run)?,
        };
        self.refresh_result_targets(&items, run)?;
        self.tell_apart(run);
        Ok(Results { items, next: found.next })
    }

    /// Reads again the targets BoxBox holds of file shortcuts among `items`,
    /// as a listing does, so a result whose target's owner turned
    /// downloading back on opens. The first results go first, from what is
    /// left of `run`'s budget. A target the budget does not reach, or that
    /// Google does not answer, is forgotten, so opening its shortcut asks.
    fn refresh_result_targets(&self, items: &[FileInfo], run: &Run) -> Result<()> {
        let targets: Vec<String> = {
            let (known, placed) = (self.known(), run.placed());
            let mut seen = HashSet::new();
            items
                .iter()
                .filter_map(|item| known.get(last_id(&item.path)?)?.shortcut.as_ref())
                .map(|shortcut| shortcut.target_id.as_str())
                .filter(|target| known.get(*target).is_some_and(|held| held.mime_type != FOLDER) && !placed.contains(*target) && seen.insert(*target))
                .map(str::to_string)
                .collect()
        };
        let allowed = run.spend(targets.len());
        let read = match self.fetch(&targets[..allowed], run) {
            Ok(read) => read,
            // The results stand without fresh targets, but not past a stop or a refused sign-in.
            Err(error) if !run.stopped() && !super::stopped(&error) => {
                log::debug!("cannot refresh the shortcut targets of search results: {error:#}");
                Vec::new()
            }
            Err(error) => return Err(error),
        };
        for (id, _, entry) in read.into_iter().filter_map(|file| check("", file).ok()) {
            if targets.contains(&id) {
                self.learn_placed(run, id, entry);
            }
        }
        let (mut known, placed) = (self.known(), run.placed());
        for id in targets.iter().filter(|id| !placed.contains(*id)) {
            if let Some(entry) = known.get_mut(id) {
                entry.unchecked = true;
            }
        }
        Ok(())
    }

    /// Search results with their paths, from the parents Drive gave. Folders
    /// on the way that this search has not read are looked up, a round at a
    /// time, while its budget lasts; the first results get it first, as
    /// Drive ranks them. A result whose way up was not all read sits under
    /// Unknown folder, from the highest folder that was. So does one below a
    /// folder Drive no longer has for this account, deleted or unshared since
    /// the search answered: only its own results move, and the search asks
    /// for that folder once. A result inside a dot-named folder below
    /// `searched` hides with that folder (`Hidden::Inside`), as it does while
    /// browsing; a folder shortcut on `searched` counts as its target, which
    /// browsing opened.
    fn place(&self, searched: &str, files: Vec<DriveFile>, run: &Run) -> Result<Vec<FileInfo>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Vec::with_capacity(files.len());
        for file in files {
            let (id, item, entry) = check("", file)?;
            self.learn_placed(run, id.clone(), entry);
            found.push((id, item));
        }
        let root = self.root_id()?;
        for _ in 0..=MAX_DEPTH {
            let missing: Vec<String> = {
                let (known, placed, gone) = (self.known(), run.placed(), run.gone());
                let mut seen = HashSet::new();
                found
                    .iter()
                    .filter_map(|(id, _)| match locate(&known, &placed, &root, id) {
                        Place::Unknown { folder, .. } if !gone.contains(&folder) => seen.insert(folder.clone()).then_some(folder),
                        Place::Unknown { .. } | Place::MyDrive(_) | Place::Shared(_) => None,
                    })
                    .collect()
            };
            let allowed = run.spend(missing.len());
            if allowed == 0 {
                break;
            }
            for file in self.fetch(&missing[..allowed], run)? {
                let (id, _, entry) = check("", file)?;
                self.learn_placed(run, id, entry);
            }
        }
        let (known, placed) = (self.known(), run.placed());
        let searched: HashSet<&str> = below_top(searched)
            .into_iter()
            .flat_map(|below| below.split('/'))
            .flat_map(|id| [Some(id), known.get(id).and_then(|entry| entry.shortcut.as_ref()).map(|shortcut| shortcut.target_id.as_str())])
            .flatten()
            .collect();
        let items = found
            .into_iter()
            .map(|(id, item)| {
                let (top, chain) = match locate(&known, &placed, &root, &id) {
                    Place::MyDrive(chain) => (MY_DRIVE, chain),
                    Place::Shared(chain) => (SHARED_WITH_ME, chain),
                    Place::Unknown { below, .. } => (UNKNOWN_FOLDER, below),
                };
                let folders = chain.split_last().map_or(&[][..], |(_, folders)| folders);
                let inside = folders
                    .iter()
                    .rev()
                    .take_while(|folder| !searched.contains(folder.as_str()))
                    .any(|folder| known.get(folder).is_some_and(|entry| entry.name.starts_with('.')));
                let hidden = if inside { Hidden::Inside } else { item.hidden };
                FileInfo { path: format!("{top}/{}", chain.join("/")), hidden, ..item }
            })
            .collect();
        Ok(items)
    }

    /// Keeps what a search read of an item, parent and all. What its
    /// folder's listing told apart stays, as that listing saw the whole folder.
    fn learn_placed(&self, run: &Run, id: String, mut entry: Known) {
        run.placed().insert(id.clone());
        let mut known = self.known();
        entry.twin = known.get(&id).filter(|old| old.owners == entry.owners).and_then(|old| old.twin.clone());
        remember(&mut known, id, entry);
    }

    /// Tells apart what this search has read that shares a name and a
    /// folder, as that folder's listing does, for the items no listing told
    /// apart yet. Results on different pages are told apart too.
    fn tell_apart(&self, run: &Run) {
        let (mut known, placed) = (self.known(), run.placed());
        let found: Vec<(String, Twin)> = {
            let mut folders: HashMap<&str, Vec<twins::Entry<'_>>> = HashMap::new();
            for (id, entry) in placed.iter().filter_map(|id| Some((id, known.get(id)?))) {
                let folder = folders.entry(entry.parent.as_deref().unwrap_or_default()).or_default();
                folder.push(entry.twin_entry(id));
            }
            folders.values().flat_map(|entries| twins::twins(entries)).collect()
        };
        for (id, twin) in found {
            if let Some(entry) = known.get_mut(&id) {
                entry.twin.get_or_insert(twin);
            }
        }
    }

    /// Looks up `ids`, a few at once, until `run` is stopped. One that Drive
    /// no longer has for this account is kept in `run` as gone, and the rest
    /// still come back; any other failure fails them all.
    fn fetch(&self, ids: &[String], run: &Run) -> Result<Vec<DriveFile>> {
        let engine = &*self.engine;
        let share = ids.len().div_ceil(LOOKUPS).max(1);
        std::thread::scope(|scope| {
            let workers: Vec<_> = ids
                .chunks(share)
                .map(|ids| {
                    scope.spawn(move || -> Result<Vec<DriveFile>> {
                        let mut files = Vec::with_capacity(ids.len());
                        for id in ids {
                            running(run)?;
                            match engine.get(id) {
                                Ok(file) => files.push(file),
                                Err(error) if error.downcast_ref::<Gone>().is_some() => {
                                    run.gone().insert(id.clone());
                                }
                                Err(error) => return Err(error),
                            }
                        }
                        Ok(files)
                    })
                })
                .collect();
            let mut files = Vec::with_capacity(ids.len());
            for worker in workers {
                files.extend(worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?);
            }
            Ok(files)
        })
    }

    /// My Drive's own ID, looked up once.
    fn root_id(&self) -> Result<String> {
        if let Some(root) = self.root.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            return Ok(root);
        }
        let root = self.engine.get(ROOT_ID)?.id;
        *self.root.lock().unwrap_or_else(PoisonError::into_inner) = Some(root.clone());
        Ok(root)
    }

    /// The name of the item `path` ends in, as the last listing or lookup gave it.
    pub(super) fn label(&self, path: &str) -> Option<String> {
        match path {
            MY_DRIVE => Some(self.top.clone()),
            SHARED_WITH_ME => Some(SHARED_WITH_ME_LABEL.into()),
            UNKNOWN_FOLDER => Some(UNKNOWN_FOLDER_LABEL.into()),
            _ => self.known().get(last_id(path)?).map(|known| known.name.clone()),
        }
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
        let Some(below) = below_top(path) else { return Ok(false) };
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
            // Under its own name, with its target's extension for files, so its app opens it: from the
            // target's name, or from its type where its name has none or is not known.
            Some(target) => {
                let extension = (target.mime_type != FOLDER).then(|| formats::extension_of(&target.name).or_else(|| formats::type_extension(&target.mime_type))).flatten();
                let facts = formats::Facts { name: &known.name, extension, ..target.facts() };
                // Using it reads the target again (`source`), which then decides.
                let facts = if target.unchecked { formats::Facts { can_download: true, too_large: &[], ..facts } } else { facts };
                formats::represent(&facts, purpose)
            }
            None => {
                let mime_type = shortcut.target_mime_type.as_deref().unwrap_or("application/octet-stream");
                formats::represent(&formats::Facts { name: &known.name, extension: formats::type_extension(mime_type), mime_type, can_download: true, too_large: &[] }, purpose)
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
        let Some(id) = item_id(&item.path)? else { return Ok(item.clone()) };
        if !self.known_at(&item.path).is_some_and(|known| known.is_shortcut()) {
            return Ok(item.clone());
        }
        let (_, target) = self.source(id)?;
        Ok(FileInfo { size: target.size.unwrap_or(0), is_dir: target.mime_type == FOLDER, mod_time: target.modified, ..item.clone() })
    }

    /// The Drive ID of the folder `path` shows: a shortcut's target's, `root` for My Drive.
    pub(super) fn folder_identity(&self, path: &str) -> Option<String> {
        let id = item_id(path).ok().flatten()?;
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
        let own_id = item_id(&item.path)?.context("Shared with me is a list, not a file")?;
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
        let mut bytes = match self.engine.open(&id, export, dir) {
            Ok(bytes) => bytes,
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
            let mut buffer = match bytes {
                Bytes::Stream(_) => vec![0u8; CHUNK],
                Bytes::File(_) => Vec::new(),
            };
            let mut written = 0u64;
            loop {
                crate::progress::check()?;
                let read = match &mut bytes {
                    Bytes::Stream(reader) => reader.read(&mut buffer).map(|read| read as u64).map_err(anyhow::Error::from),
                    Bytes::File(filling) => filling.grow(),
                }
                .context("the download from Google Drive stopped")?;
                if read == 0 {
                    return Ok(());
                }
                written += read;
                if let Some(limit) = limit.filter(|limit| written > *limit) {
                    anyhow::bail!("the file is larger than {}", crate::format::file_size(limit));
                }
                if let Bytes::Stream(_) = bytes {
                    file.write_all(&buffer[..read as usize])?;
                }
                match converted {
                    true => crate::progress::arrived(read),
                    false => crate::progress::advance(read),
                }
            }
        });
        drop(file);
        // The engine's own file takes the place kept for it.
        let placed = copied.and_then(|()| match bytes {
            Bytes::Stream(_) => Ok(()),
            Bytes::File(filling) => filling.keep(&target),
        });
        if let Err(error) = placed {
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
        self.known().get(last_id(path)?).cloned()
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Fails once a search was replaced or left, so it sends Google nothing more.
fn running(run: &Run) -> Result<()> {
    anyhow::ensure!(!run.stopped(), "the search was stopped");
    Ok(())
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

const NOT_ALLOWED: &str = "BoxBox is not allowed to add files to this Google Drive yet";

fn own_bytes(known: &Known) -> bool {
    !known.mime_type.starts_with("application/vnd.google-apps.")
}

/// The Drive ID of the item or folder at `path`, which files are added to
/// or replace: Shared with me is a list, and has none.
fn folder_id(path: &str) -> Result<&str> {
    item_id(path)?.with_context(|| format!("{SHARED_WITH_ME_LABEL} is a list, not a folder to add files to"))
}

/// The Drive ID a virtual path ends in: `root` for My Drive itself, and
/// none for Shared with me, which is a list rather than a folder. Unknown
/// folder itself is neither, as nobody looked up what it is.
fn item_id(path: &str) -> Result<Option<&str>> {
    let mut segments = path.split('/');
    let mut id = match segments.next() {
        Some(MY_DRIVE) => Some(ROOT_ID),
        Some(SHARED_WITH_ME) => None,
        Some(UNKNOWN_FOLDER) if path != UNKNOWN_FOLDER => None,
        Some(UNKNOWN_FOLDER) => anyhow::bail!("BoxBox does not know which folder this is in"),
        _ => anyhow::bail!("{path} is not in Google Drive"),
    };
    for segment in segments {
        anyhow::ensure!(valid_id(segment), "{path} is not a Google Drive location");
        id = Some(segment);
    }
    Ok(id)
}

/// What `path` holds below My Drive, Shared with me or Unknown folder.
fn below_top(path: &str) -> Option<&str> {
    [MY_DRIVE, SHARED_WITH_ME, UNKNOWN_FOLDER].into_iter().find_map(|top| path.strip_prefix(top)?.strip_prefix('/'))
}

/// The ID `path` ends in, below one of the tops.
fn last_id(path: &str) -> Option<&str> {
    below_top(path)?.rsplit('/').next()
}

/// Where `id` sits, by the parents `known` holds for the items in `placed`:
/// only those a search read itself, as a folder may have moved since it was listed.
fn locate<'a>(known: &'a HashMap<String, Known>, placed: &HashSet<String>, root: &str, id: &'a str) -> Place {
    // From the item up: the item itself plus up to MAX_DEPTH parent folders.
    let mut chain = vec![id];
    while chain.len() <= MAX_DEPTH + 1 {
        let current = chain[chain.len() - 1];
        let Some(entry) = known.get(current).filter(|_| placed.contains(current)) else {
            let below = chain[..chain.len() - 1].iter().rev().map(|id| id.to_string()).collect();
            return Place::Unknown { folder: current.to_string(), below };
        };
        match entry.parent.as_deref() {
            Some(parent) if parent == ROOT_ID || parent == root => return Place::MyDrive(chain.iter().rev().map(|id| id.to_string()).collect()),
            // Drive sends no loops; one would end where it closes.
            Some(parent) if !chain.contains(&parent) => chain.push(parent),
            _ => return Place::Shared(chain.iter().rev().map(|id| id.to_string()).collect()),
        }
    }
    let folder = chain[chain.len() - 1].to_string();
    let below = chain[..chain.len() - 1].iter().rev().map(|id| id.to_string()).collect();
    Place::Unknown { folder, below }
}

/// Drive IDs are letters, digits, `-` and `_`, so one is safe in a path, a
/// URL, a Drive query and an rclone connection string.
pub(crate) fn valid_id(id: &str) -> bool {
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
        parent: file.parent.filter(|parent| valid_id(parent)),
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
pub(super) fn display_name(raw: &str) -> String {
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::google::fake::{FakeServer, Reply};
    use crate::google::oauth::AccessToken;
    use crate::google::Endpoints;

    pub(crate) fn file(id: &str, name: &str, folder: bool) -> String {
        let mime = if folder { FOLDER } else { "application/pdf" };
        let name = serde_json::to_string(name).unwrap();
        format!(r#"{{"id":"{id}","name":{name},"mimeType":"{mime}","size":"12","modifiedTime":"2026-01-02T03:04:05.000Z","webViewLink":"https://drive.google.com/file/d/{id}/view","owners":[{{"displayName":"Ann"}}],"capabilities":{{"canDownload":true}}}}"#)
    }

    /// Drive's own API on a fake Google that answers `reply`, already signed in.
    fn engine(reply: impl Fn(&crate::google::fake::Request) -> Reply + Send + 'static) -> (FakeServer, crate::google::drive::DriveV3) {
        let server = FakeServer::start(reply);
        let endpoints = Endpoints::fake(&server.url);
        let access = AccessToken::test("token", crate::google::Scope::Read);
        (server, crate::google::drive::DriveV3::new(Arc::new(crate::google::session::signed_in(endpoints, "refresh", Some(access)))))
    }

    /// A Drive provider on a fake Google that answers `reply`, already signed in.
    pub(crate) fn drive(reply: impl Fn(&crate::google::fake::Request) -> Reply + Send + 'static) -> (FakeServer, DriveApi) {
        let (server, engine) = engine(reply);
        (server, DriveApi::new("drive-1".into(), "ann@example.com".into(), Box::new(engine)))
    }

    pub(crate) fn names(items: &[FileInfo]) -> Vec<(&str, &str)> {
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
    fn my_drive_is_the_one_drive_and_takes_files_once_allowed() {
        let (_google, drive) = drive(|_| Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"250"}}"#));
        let stats = drive.drives().unwrap();
        assert_eq!((stats[0].name.as_str(), stats[0].display_name(), stats[0].free_bytes, stats[0].used_pct, stats[0].read_only), (MY_DRIVE, "My Drive", 750, 25., false));
        assert_eq!(drive.uploads(), Upload::AfterConsent, "read access only: the first copy in asks");
        assert!(drive.create_directory(MY_DRIVE, "New").is_err(), "nothing is made before that");
        assert_eq!(drive.roots()[0].name, MY_DRIVE);
        assert!(drive.stat(MY_DRIVE).is_err(), "a drive is not an entry");
    }

    /// `file` with the folder Drive says it is in.
    pub(crate) fn child(id: &str, name: &str, folder: bool, parent: Option<&str>) -> String {
        let file = file(id, name, folder);
        match parent {
            Some(parent) => format!(r#"{},"parents":["{parent}"]}}"#, &file[..file.len() - 1]),
            None => file,
        }
    }

    /// A page of the search `run`, which its earlier pages shared.
    pub(crate) fn search(drive: &DriveApi, path: &str, text: &str, filters: Filters, page: Option<&str>, run: &Run) -> Result<Results> {
        drive.search(path, text, &filters, chrono::Local::now(), page, run)
    }

    pub(crate) fn files(files: &[String], next: Option<&str>) -> Reply {
        let next = next.map_or_else(String::new, |next| format!(r#""nextPageToken":"{next}","#));
        Reply::json(format!(r#"{{{next}"files":[{}]}}"#, files.join(",")))
    }

    /// My Drive (`0Aroot`) holds Work, which holds 2024; Team plan was shared
    /// with this account from a folder it cannot see.
    fn placed_google(request: &crate::google::fake::Request) -> Reply {
        match (request.path(), request.query("pageToken").as_deref()) {
            ("/drive/v3/files", None) => files(&[child("r1", "report.txt", false, Some("y2024")), child("s1", "Team plan", false, None)], Some("p2")),
            ("/drive/v3/files", Some("p2")) => files(&[child("r2", "report.txt", false, Some("work"))], None),
            ("/drive/v3/files/root", _) => Reply::json(child("0Aroot", "My Drive", true, None)),
            ("/drive/v3/files/work", _) => Reply::json(child("work", "Work", true, Some("0Aroot"))),
            ("/drive/v3/files/y2024", _) => Reply::json(child("y2024", "2024", true, Some("work"))),
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
        }
    }

    #[test]
    fn a_search_pages_through_drive_and_places_each_result_by_its_folders() {
        let (google, drive) = drive(placed_google);
        let run = Run::default();
        let first = search(&drive, "my-drive/work", "report", Filters::default(), None, &run).unwrap();
        assert_eq!(names(&first.items), [("report.txt", "my-drive/work/y2024/r1"), ("Team plan", "shared-with-me/s1")]);
        assert_eq!(first.next.as_deref(), Some("p2"));
        // The folders on the way are named, for the path bar and the result's location.
        assert_eq!(drive.label("my-drive/work/y2024").as_deref(), Some("2024"));
        assert_eq!(drive.label("shared-with-me").as_deref(), Some("Shared with me"));
        let paths = |google: &FakeServer| google.lines().iter().map(|line| line.split('?').next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(paths(&google), ["GET /drive/v3/files", "GET /drive/v3/files/root", "GET /drive/v3/files/y2024", "GET /drive/v3/files/work"], "a folder at a time, upwards");
        google.with_requests(|requests| {
            let search = &requests[0];
            assert_eq!(search.query("q").as_deref(), Some("(name contains 'report' or fullText contains 'report') and trashed = false"));
            assert_eq!(search.query("pageSize").as_deref(), Some("100"));
            assert_eq!(search.query("pageToken"), None);
            let fields = search.query("fields").unwrap();
            assert!(fields.starts_with("nextPageToken,files(id,name,") && fields.contains("parents"), "{fields}");
        });

        // The next page goes on from Drive's token, and what is known is not looked up again.
        let second = search(&drive, "my-drive/work", "report", Filters::default(), first.next.as_deref(), &run).unwrap();
        assert_eq!(names(&second.items), [("report.txt", "my-drive/work/r2")]);
        assert_eq!(second.next, None);
        assert_eq!(paths(&google)[4..], ["GET /drive/v3/files"]);
        google.with_requests(|requests| assert_eq!(requests[4].query("pageToken").as_deref(), Some("p2")));
    }

    #[test]
    fn an_empty_page_comes_back_with_its_token() {
        // Drive may send a page with nothing on it; the pane decides whether to ask for the next.
        let (google, drive) = drive(|request| match request.query("pageToken").as_deref() {
            None => files(&[], Some("p2")),
            Some("p2") => files(&[child("r1", "report.txt", false, Some("root"))], Some("p3")),
            Some(_) => Reply::status(400, "{}"),
        });
        let only = Filters { scope: Scope::ThisFolder, ..Filters::default() };
        let run = Run::default();
        let empty = search(&drive, MY_DRIVE, "report", only, None, &run).unwrap();
        assert!(empty.items.is_empty());
        assert_eq!(empty.next.as_deref(), Some("p2"));
        assert_eq!(google.lines().len(), 1, "no page is asked for on its own");
        let found = search(&drive, MY_DRIVE, "report", only, empty.next.as_deref(), &run).unwrap();
        assert_eq!(names(&found.items), [("report.txt", "my-drive/r1")]);
        assert_eq!(found.next.as_deref(), Some("p3"));
        assert_eq!(google.lines().len(), 2);
    }

    #[test]
    fn this_folder_only_asks_for_its_own_children() {
        let (google, drive) = drive(|_| files(&[child("r1", "report.txt", false, Some("work"))], None));
        let only = Filters { scope: Scope::ThisFolder, ..Filters::default() };
        let found = search(&drive, "my-drive/work", "report", only, None, &Run::default()).unwrap();
        assert_eq!(names(&found.items), [("report.txt", "my-drive/work/r1")]);
        search(&drive, MY_DRIVE, "report", only, None, &Run::default()).unwrap();
        google.with_requests(|requests| {
            assert_eq!(requests.len(), 2, "no folder is looked up");
            assert_eq!(requests[0].query("q").as_deref(), Some("(name contains 'report' or fullText contains 'report') and 'work' in parents and trashed = false"));
            assert_eq!(requests[1].query("q").as_deref(), Some("(name contains 'report' or fullText contains 'report') and 'root' in parents and trashed = false"));
        });
        assert!(drive.searches_folder("my-drive/work") && drive.searches_folder(MY_DRIVE) && !drive.searches_folder(SHARED_WITH_ME));
        assert!(search(&drive, SHARED_WITH_ME, "report", only, None, &Run::default()).is_err(), "Shared with me is no folder");
    }

    #[test]
    fn this_folder_only_sends_a_shared_folders_resource_key() {
        // Team was shared by link; without its key Drive leaves out what is in it.
        let team = file("s1", "Team", true);
        let team = format!(r#"{},"resourceKey":"key-9"}}"#, &team[..team.len() - 1]);
        let (google, drive) = drive(move |request| {
            let keyed = request.header("x-goog-drive-resource-keys") == Some("s1/key-9");
            match request.query("q").as_deref() {
                Some("sharedWithMe = true and trashed = false") => files(std::slice::from_ref(&team), None),
                Some(q) if q.contains("'s1' in parents") && keyed => files(&[child("n1", "notes.txt", false, Some("s1"))], None),
                _ => files(&[], None),
            }
        });
        drive.list(SHARED_WITH_ME).unwrap();
        let only = Filters { scope: Scope::ThisFolder, ..Filters::default() };
        let found = search(&drive, "shared-with-me/s1", "notes", only, None, &Run::default()).unwrap();
        assert_eq!(names(&found.items), [("notes.txt", "shared-with-me/s1/n1")]);
        google.with_requests(|requests| assert_eq!(requests[1].header("x-goog-drive-resource-keys"), Some("s1/key-9")));
    }

    #[test]
    fn two_results_with_one_name_stay_two_items() {
        let (_google, drive) = drive(|request| match request.path() {
            "/drive/v3/files/root" => Reply::json(child("0Aroot", "My Drive", true, None)),
            _ => files(&[child("first", "report.pdf", false, Some("0Aroot")), child("second", "report.pdf", false, Some("0Aroot"))], None),
        });
        let found = search(&drive, MY_DRIVE, "report", Filters::default(), None, &Run::default()).unwrap();
        assert_eq!(names(&found.items), [("report.pdf", "my-drive/first"), ("report.pdf", "my-drive/second")], "neither is renamed");
        assert_eq!(drive.web_link(&found.items[1].path).as_deref(), Some("https://drive.google.com/file/d/second/view"));
    }

    #[test]
    fn a_refused_token_is_renewed_and_the_search_sent_again() {
        let (google, drive) = drive(|request| match request.path() {
            "/token" => Reply::json(r#"{"access_token":"fresh","expires_in":3600}"#),
            _ if request.header("authorization") == Some("Bearer fresh") => files(&[child("r1", "report.txt", false, Some("d1"))], None),
            _ => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
        });
        let found = search(&drive, "my-drive/d1", "report", Filters { scope: Scope::ThisFolder, ..Filters::default() }, None, &Run::default()).unwrap();
        assert_eq!(names(&found.items), [("report.txt", "my-drive/d1/r1")]);
        let lines: Vec<_> = google.lines().iter().map(|line| line.split('?').next().unwrap().to_string()).collect();
        assert_eq!(lines, ["GET /drive/v3/files", "POST /token", "GET /drive/v3/files"]);
    }

    #[test]
    fn a_new_search_reads_again_where_a_moved_folder_is() {
        // 2024 sits in Work until it is moved to Archive, between two searches.
        let moved = Arc::new(AtomicBool::new(false));
        let (google, drive) = drive({
            let moved = moved.clone();
            move |request| match request.path() {
                "/drive/v3/files" => files(&[child("r1", "report.txt", false, Some("y2024"))], request.query("pageToken").is_none().then_some("p2")),
                "/drive/v3/files/root" => Reply::json(child("0Aroot", "My Drive", true, None)),
                "/drive/v3/files/y2024" => Reply::json(child("y2024", "2024", true, Some(if moved.load(Ordering::SeqCst) { "archive" } else { "work" }))),
                "/drive/v3/files/work" => Reply::json(child("work", "Work", true, Some("0Aroot"))),
                "/drive/v3/files/archive" => Reply::json(child("archive", "Archive", true, Some("0Aroot"))),
                _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
            }
        });
        let lookups = |google: &FakeServer| google.lines().into_iter().filter(|line| line.starts_with("GET /drive/v3/files/")).map(|line| line.split('?').next().unwrap().to_string()).collect::<Vec<_>>();
        let run = Run::default();
        let first = search(&drive, MY_DRIVE, "report", Filters::default(), None, &run).unwrap();
        assert_eq!(names(&first.items), [("report.txt", "my-drive/work/y2024/r1")]);
        // The search's next page goes on from what it read.
        search(&drive, MY_DRIVE, "report", Filters::default(), first.next.as_deref(), &run).unwrap();
        assert_eq!(lookups(&google), ["GET /drive/v3/files/root", "GET /drive/v3/files/y2024", "GET /drive/v3/files/work"]);

        moved.store(true, Ordering::SeqCst);
        let again = search(&drive, MY_DRIVE, "report", Filters::default(), None, &Run::default()).unwrap();
        assert_eq!(names(&again.items), [("report.txt", "my-drive/archive/y2024/r1")], "the path, breadcrumb and Up follow the move");
        assert_eq!(drive.label("my-drive/archive").as_deref(), Some("Archive"));
        assert_eq!(lookups(&google)[3..], ["GET /drive/v3/files/y2024", "GET /drive/v3/files/archive"], "each folder on the way once; My Drive's ID does not change");
    }

    #[test]
    fn a_result_inside_a_dot_named_folder_hides_with_it() {
        // My Drive holds Work, which holds .secret, which holds Deep.
        let (_google, drive) = drive(|request| match request.path() {
            "/drive/v3/files" => files(&[child("n1", "notes.txt", false, Some("deep")), child("n2", "notes.txt", false, Some("work")), child("secret", ".secret", true, Some("work"))], None),
            "/drive/v3/files/root" => Reply::json(child("0Aroot", "My Drive", true, None)),
            "/drive/v3/files/deep" => Reply::json(child("deep", "Deep", true, Some("secret"))),
            "/drive/v3/files/work" => Reply::json(child("work", "Work", true, Some("0Aroot"))),
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
        });
        let hidden = |items: &[FileInfo]| items.iter().map(|item| (item.path.clone(), item.hidden, item.is_hidden())).collect::<Vec<_>>();
        let found = search(&drive, MY_DRIVE, "notes", Filters::default(), None, &Run::default()).unwrap();
        assert_eq!(hidden(&found.items), [
            ("my-drive/work/secret/deep/n1".to_string(), Hidden::Inside, true),
            ("my-drive/work/n2".to_string(), Hidden::No, false),
            ("my-drive/work/secret".to_string(), Hidden::No, true),
        ]);
        // Searched from inside .secret, what it holds shows, as its listing does.
        let inside = search(&drive, "my-drive/work/secret", "notes", Filters::default(), None, &Run::default()).unwrap();
        assert_eq!(hidden(&inside.items)[0], ("my-drive/work/secret/deep/n1".to_string(), Hidden::No, false));
    }

    #[test]
    fn a_search_whose_text_changes_asks_google_nothing_more() {
        use crate::pane::{Pane, ViewMode};
        use std::sync::mpsc;

        // Google holds its answer to 2024's lookup until the text has changed.
        let (asked, arrived) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        let (google, engine) = engine(move |request| {
            if request.path() == "/drive/v3/files/y2024" {
                asked.send(()).ok();
                answers.recv().ok();
            }
            match (request.path(), request.query("pageToken")) {
                ("/drive/v3/files", Some(token)) => files(&[], Some(&format!("{token}+"))),
                ("/drive/v3/files", None) if request.query("q").unwrap_or_default().contains("'pages'") => files(&[], Some("p2")),
                ("/drive/v3/files", None) => files(&[child("r1", "report.txt", false, Some("y2024"))], None),
                ("/drive/v3/files/root", _) => Reply::json(child("0Aroot", "My Drive", true, None)),
                ("/drive/v3/files/y2024", _) => Reply::json(child("y2024", "2024", true, Some("work"))),
                ("/drive/v3/files/work", _) => Reply::json(child("work", "Work", true, Some("0Aroot"))),
                _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
            }
        });
        let api = Arc::new(crate::api::Api::google_drive("drive-1".into(), "ann@example.com".into(), Box::new(engine)));
        let mut pane = Pane::with_api(0, MY_DRIVE.into(), api.clone(), false, crate::sort::Sort::default(), ViewMode::List);
        let now = chrono::Local::now();

        // The next page of an older text is not sent.
        pane.set_search_input("pages".into());
        let (_, query, stop) = pane.begin_search().unwrap();
        let first = api.search_page(MY_DRIVE, &query, &Filters::default(), now, None, &stop).unwrap();
        pane.set_search_input("pages plan".into());
        let error = api.search_page(MY_DRIVE, &query, &Filters::default(), now, first.next.as_deref(), &stop).map(|_| ()).unwrap_err();
        assert_eq!(format!("{error:#}"), "the search was stopped");

        // Nor the folder lookups past the one on its way when the text changed.
        pane.set_search_input("report".into());
        let (_, query, stop) = pane.begin_search().unwrap();
        let search = std::thread::spawn({
            let api = api.clone();
            move || api.search_page(MY_DRIVE, &query, &Filters::default(), now, None, &stop).map(|_| ())
        });
        arrived.recv().unwrap();
        pane.set_search_input("report plan".into());
        answer.send(()).unwrap();
        let error = search.join().unwrap().unwrap_err();
        assert_eq!(format!("{error:#}"), "the search was stopped");

        let lines: Vec<String> = google.lines().into_iter().map(|line| line.split('?').next().unwrap().to_string()).collect();
        assert_eq!(lines, ["GET /drive/v3/files", "GET /drive/v3/files", "GET /drive/v3/files/root", "GET /drive/v3/files/y2024"], "no second page, and not Work above 2024");
    }

    /// Google for `a_search_looks_up_no_more_folders_than_its_budget`: the
    /// folder `d<n>-<k>` is in `d<n>-<k+1>`, up to `DEEP` folders, the
    /// highest shared with this account from a folder it cannot see.
    const DEEP: usize = 90;

    fn deep_google(request: &crate::google::fake::Request) -> Reply {
        let deep = |n: usize| child(&format!("d{n}"), &format!("report {n}.txt"), false, Some(&format!("d{n}-1")));
        match (request.path(), request.query("pageToken").as_deref()) {
            ("/drive/v3/files", None) => {
                let mut found = vec![child("report", "report.txt", false, Some("work")), child("plan", "Team plan", false, Some("team"))];
                found.extend((1..=4).map(deep));
                files(&found, Some("p2"))
            }
            ("/drive/v3/files", Some("p2")) => files(&[child("again", "report again.txt", false, Some("work")), child("late", "late report.txt", false, Some("elsewhere"))], None),
            ("/drive/v3/files/root", _) => Reply::json(child("0Aroot", "My Drive", true, None)),
            ("/drive/v3/files/work", _) => Reply::json(child("work", "Work", true, Some("0Aroot"))),
            ("/drive/v3/files/team", _) => Reply::json(child("team", "Team", true, None)),
            (path, _) => {
                let level = path.strip_prefix("/drive/v3/files/d").and_then(|rest| rest.split_once('-')).and_then(|(n, k)| Some((n.parse::<usize>().ok()?, k.parse::<usize>().ok()?)));
                match level {
                    Some((n, k)) => Reply::json(child(&format!("d{n}-{k}"), &format!("Level {k}"), true, (k < DEEP).then(|| format!("d{n}-{}", k + 1)).as_deref())),
                    None => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
                }
            }
        }
    }

    #[test]
    fn a_search_looks_up_no_more_folders_than_its_budget() {
        use crate::search::BUDGET;

        let (google, engine) = engine(deep_google);
        let api = crate::api::Api::google_drive("drive-1".into(), "ann@example.com".into(), Box::new(engine));
        let lookups = |google: &FakeServer| google.lines().iter().filter(|line| line.starts_with("GET /drive/v3/files/") && !line.starts_with("GET /drive/v3/files/root?")).count();
        let run = Run::default();
        let first = api.search_page(MY_DRIVE, "report", &Filters::default(), chrono::Local::now(), None, &run).unwrap();
        assert_eq!(lookups(&google), BUDGET, "the search stops looking up folders, and does not fail");

        // Work, Team and each deep result's folder come first, then one more level of each deep chain a round.
        let rounds = (BUDGET - 6) / 4;
        let read = |n: usize| 1 + rounds + usize::from(n <= (BUDGET - 6) % 4);
        assert!(read(1) < DEEP, "the chains reach past the budget");
        let unknown = |n: usize| format!("{UNKNOWN_FOLDER}/{}/d{n}", (1..=read(n)).rev().map(|k| format!("d{n}-{k}")).collect::<Vec<_>>().join("/"));
        let paths: Vec<&str> = first.items.iter().map(|item| item.path.as_str()).collect();
        assert_eq!(paths, ["my-drive/work/report".to_string(), "shared-with-me/team/plan".into(), unknown(1), unknown(2), unknown(3), unknown(4)]);
        assert!(first.items.iter().all(|item| item.hidden == Hidden::No));
        // Each says where it is, as far as the search read.
        let location = |path: &str| api.result_location(MY_DRIVE, path);
        assert_eq!((location(paths[0]), location(paths[1])), ("Work".to_string(), "Shared with me/Team".to_string()));
        assert!(location(paths[2]).starts_with(&format!("Unknown folder/Level {}/Level ", read(1))) && location(paths[2]).ends_with("/Level 1"));

        // The next page places what the search read, and looks up nothing more.
        let second = api.search_page(MY_DRIVE, "report", &Filters::default(), chrono::Local::now(), first.next.as_deref(), &run).unwrap();
        assert_eq!(names(&second.items), [("report again.txt", "my-drive/work/again"), ("late report.txt", "unknown-folder/late")]);
        assert_eq!(location("unknown-folder/late"), "Unknown folder");
        assert_eq!(lookups(&google), BUDGET);

        // A result's own folders open by ID; above them is honestly unknown.
        assert!(api.searches_folder(&format!("{UNKNOWN_FOLDER}/d1-{}", read(1))));
        let error = api.list(UNKNOWN_FOLDER).unwrap_err();
        assert_eq!(format!("{error:#}"), "BoxBox does not know which folder this is in");

        // A new search has a budget of its own.
        api.search_page(MY_DRIVE, "report", &Filters::default(), chrono::Local::now(), None, &Run::default()).unwrap();
        assert_eq!(lookups(&google), 2 * BUDGET);
    }

    #[test]
    fn a_folder_gone_mid_search_moves_only_its_own_results() {
        // Trip was deleted after Drive answered the search, and Old, above
        // Photos, stopped being shared; Drive answers 404 for both.
        let (google, engine) = engine(|request| match (request.path(), request.query("q"), request.query("pageToken").as_deref()) {
            ("/drive/v3/files", Some(q), _) if q.contains("'broken'") => files(&[child("b1", "broken report.txt", false, Some("busy"))], None),
            ("/drive/v3/files", _, None) => files(
                &[
                    child("r1", "report.txt", false, Some("work")),
                    child("r2", "trip report.txt", false, Some("trip")),
                    child("r3", "report.jpg", false, Some("photos")),
                    child("r4", "old report.txt", false, Some("0Aroot")),
                ],
                Some("p2"),
            ),
            ("/drive/v3/files", _, Some("p2")) => files(&[child("r5", "trip report 2.txt", false, Some("trip"))], None),
            ("/drive/v3/files/root", _, _) => Reply::json(child("0Aroot", "My Drive", true, None)),
            ("/drive/v3/files/work", _, _) => Reply::json(child("work", "Work", true, Some("0Aroot"))),
            ("/drive/v3/files/photos", _, _) => Reply::json(child("photos", "Photos", true, Some("old"))),
            ("/drive/v3/files/busy", _, _) => Reply::status(500, r#"{"error":{"code":500,"message":"Backend Error"}}"#),
            _ => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
        });
        let api = crate::api::Api::google_drive("drive-1".into(), "ann@example.com".into(), Box::new(engine));
        let run = Run::default();
        let first = api.search_page(MY_DRIVE, "report", &Filters::default(), chrono::Local::now(), None, &run).unwrap();
        assert_eq!(
            names(&first.items),
            [("report.txt", "my-drive/work/r1"), ("trip report.txt", "unknown-folder/r2"), ("report.jpg", "unknown-folder/photos/r3"), ("old report.txt", "my-drive/r4")],
            "the page shows, and only the results below a gone folder move"
        );
        let location = |path: &str| api.result_location(MY_DRIVE, path);
        assert_eq!((location("unknown-folder/r2"), location("unknown-folder/photos/r3")), ("Unknown folder".to_string(), "Unknown folder/Photos".to_string()));
        assert!(api.searches_folder("unknown-folder/photos"), "Photos still opens by ID");

        // The next page places its result below Trip without asking for Trip again.
        let second = api.search_page(MY_DRIVE, "report", &Filters::default(), chrono::Local::now(), first.next.as_deref(), &run).unwrap();
        assert_eq!(names(&second.items), [("trip report 2.txt", "unknown-folder/r5")]);
        let asked = |id: &str| google.lines().iter().filter(|line| line.starts_with(&format!("GET /drive/v3/files/{id}?"))).count();
        assert_eq!((asked("trip"), asked("old")), (1, 1), "a gone folder is asked for once a search");

        // Google failing is not a folder gone: the page still fails, and offers Retry.
        let error = api.search_page(MY_DRIVE, "broken", &Filters::default(), chrono::Local::now(), None, &Run::default()).map(|_| ()).unwrap_err();
        assert!(format!("{error:#}").contains("Backend Error"), "{error:#}");
    }

    #[test]
    fn shared_with_me_lists_what_others_shared() {
        let (google, drive) = drive(|request| match request.query("q").as_deref() {
            Some("sharedWithMe = true and trashed = false") => files(&[child("s1", "Team", true, None)], None),
            Some("'s1' in parents and trashed = false") => files(&[child("n1", "notes.txt", false, Some("s1"))], None),
            _ => Reply::status(400, "{}"),
        });
        assert_eq!(names(&drive.list(SHARED_WITH_ME).unwrap()), [("Team", "shared-with-me/s1")]);
        assert_eq!(names(&drive.list("shared-with-me/s1").unwrap()), [("notes.txt", "shared-with-me/s1/n1")]);
        assert_eq!(drive.label("shared-with-me/s1").as_deref(), Some("Team"));
        assert_eq!(drive.web_link("shared-with-me/s1/n1").as_deref(), Some("https://drive.google.com/file/d/n1/view"));
        assert!(drive.stat(SHARED_WITH_ME).is_err(), "a list, not an entry");
        assert_eq!(google.lines().len(), 2);
    }
}
