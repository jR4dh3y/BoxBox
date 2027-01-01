//! An S3-compatible bucket as a provider, reached from this computer. Paths
//! are object keys under `bucket/`, and prefixes show as folders:
//! `bucket/2024/a.jpg` is the key `<folder>2024/a.jpg`, where the folder is
//! the part of the bucket the connection shows. A key that no path can name
//! without doubt (one with an empty, `.` or `..` step) is left out, and a
//! folder hides a file of its own name. Buckets cannot rename or move, so
//! both copy on the provider and then delete the original, unless another
//! app changed it meanwhile; a move to another place downloads one version
//! and deletes it on the same terms. Buckets have no Trash, so a deletion is
//! final. No write replaces what is there: a taken name, or one the keys may
//! not look at, is refused.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::drive::{display_name, formats};
use super::{DriveStats, FileInfo, Hidden, MountPoint, ObjectLocation, Representation, RootKind};
use crate::s3::client::Version;
use crate::s3::{Client, Problem};

/// The one drive a bucket has here.
pub(crate) const ROOT: &str = "bucket";
/// Bytes are read in chunks this large, so memory stays flat and a cancel lands between chunks.
const CHUNK: usize = 1024 * 1024;

pub(super) struct BucketApi {
    connection: String,
    client: Client,
    /// The keys' start for what this connection shows, ending in `/`; empty for the whole bucket.
    prefix: String,
}

/// What a copy on the provider copied.
struct Copied {
    /// Each original's key, and the version of it the copy read.
    originals: Vec<(String, Version)>,
    folder: bool,
    size: u64,
    modified: Option<i64>,
}

/// The keys' start for a connection's folder: `photos/2024/`, or empty for the whole bucket.
pub(crate) fn root_prefix(folder: &str) -> String {
    let folder = folder.trim_matches('/');
    if folder.is_empty() { String::new() } else { format!("{folder}/") }
}

/// A step of a key that a path can name: not empty, `.` or `..`, and no NUL.
pub(crate) fn valid_step(step: &str) -> bool {
    !matches!(step, "" | "." | "..") && !step.contains(['/', '\0'])
}

impl BucketApi {
    pub(super) fn new(connection: String, client: Client, folder: &str) -> Self {
        Self { connection, client, prefix: root_prefix(folder) }
    }

    pub(super) fn connection(&self) -> &str {
        &self.connection
    }

    pub(super) fn name(&self) -> &str {
        self.client.bucket().name()
    }

    pub(super) fn host(&self) -> &str {
        self.client.bucket().host()
    }

    /// The object or folder `path` names, as any connection to this bucket would reach it.
    pub(super) fn location(&self, path: &str) -> Option<ObjectLocation> {
        let key = match path == ROOT {
            true => self.prefix.trim_end_matches('/').to_string(),
            false => self.key(path).ok()?,
        };
        let bucket = self.client.bucket();
        Some(ObjectLocation { endpoint: bucket.endpoint(), bucket: bucket.name().to_string(), key })
    }

    pub(super) fn roots(&self) -> Vec<MountPoint> {
        vec![MountPoint { name: ROOT.into(), label: Some(self.name().into()), kind: RootKind::Drive }]
    }

    /// A bucket reports no space; it holds what is paid for.
    pub(super) fn drives(&self) -> Vec<DriveStats> {
        vec![DriveStats {
            name: ROOT.into(),
            label: Some(self.name().into()),
            device: Some(self.host().into()),
            fs_type: None,
            total_bytes: 0,
            free_bytes: 0,
            used_bytes: 0,
            used_pct: 0.,
            read_only: false,
        }]
    }

    /// The bucket's name for the root; a key's step as it is shown, where that differs.
    pub(super) fn label(&self, path: &str) -> Option<String> {
        if path == ROOT {
            return Some(self.name().to_string());
        }
        let step = path.strip_prefix(ROOT)?.strip_prefix('/')?.rsplit('/').next()?;
        let shown = display_name(step);
        (shown != step).then_some(shown)
    }

    /// What is directly inside the folder `path`, across every page.
    pub(super) fn list(&self, path: &str) -> Result<Vec<FileInfo>> {
        Ok(self.list_versions(path)?.into_iter().map(|(item, _)| item).collect())
    }

    /// As `list`, with the version each file was listed at.
    pub(super) fn list_versions(&self, path: &str) -> Result<Vec<(FileInfo, Option<Version>)>> {
        let folder = self.folder(path)?;
        let listed = self.client.list(&folder, true)?;
        let mut folders = HashSet::new();
        let mut items = Vec::with_capacity(listed.prefixes.len() + listed.objects.len());
        for prefix in &listed.prefixes {
            let Some(name) = prefix.strip_prefix(&folder).and_then(|rest| rest.strip_suffix('/')).filter(|name| valid_step(name)) else { continue };
            folders.insert(name.to_string());
            items.push((FileInfo { name: display_name(name), path: format!("{path}/{name}"), size: 0, is_dir: true, hidden: Hidden::No, mod_time: None }, None));
        }
        for object in &listed.objects {
            // The folder's own marker has no name left, and a folder hides a file of its name.
            let Some(name) = object.key.strip_prefix(&folder).filter(|name| valid_step(name) && !folders.contains(*name)) else { continue };
            let item = FileInfo { name: display_name(name), path: format!("{path}/{name}"), size: object.size, is_dir: false, hidden: Hidden::No, mod_time: object.modified };
            items.push((item, Some(Version { etag: object.etag.clone() })));
        }
        Ok(items)
    }

    /// A folder if anything is inside it, else the object.
    pub(super) fn stat(&self, path: &str) -> Result<FileInfo> {
        anyhow::ensure!(path != ROOT, "{path} is a drive, not an entry");
        let name = display_name(path.rsplit('/').next().unwrap_or_default());
        self.at(path)?.with_context(|| format!("“{name}” is not in the bucket"))
    }

    /// The version of the file at `path` there now, which a move to another
    /// place downloads.
    pub(super) fn version(&self, path: &str) -> Result<Version> {
        Ok(self.client.head(&self.key(path)?)?.ok_or(Problem::Gone)?.version)
    }

    /// What a copy named `name` would meet in the folder `parent`. A lookup
    /// that fails is an error, never a free name.
    pub(super) fn existing(&self, parent: &str, name: &str) -> Result<Option<FileInfo>> {
        self.at(&format!("{parent}/{name}"))
    }

    /// The folder at `path` if anything is inside it, else the object, else nothing.
    fn at(&self, path: &str) -> Result<Option<FileInfo>> {
        let key = self.key(path)?;
        let name = display_name(path.rsplit('/').next().unwrap_or_default());
        if self.is_folder(&key)? {
            return Ok(Some(FileInfo { name, path: path.into(), size: 0, is_dir: true, hidden: Hidden::No, mod_time: None }));
        }
        let head = self.client.head(&key)?;
        Ok(head.map(|head| FileInfo { name, path: path.into(), size: head.size, is_dir: false, hidden: Hidden::No, mod_time: head.modified }))
    }

    /// An object arrives as it is kept, under a name safe here.
    pub(super) fn representation(&self, item: &FileInfo) -> Representation {
        Representation::own(&formats::file_name(&item.name, None))
    }

    /// Writes the object's bytes into `dir` under `item.name`, which the
    /// caller has made its representation's name. At most `limit` bytes are
    /// taken, in chunks, stopping when the transfer is cancelled; a file not
    /// wholly written is removed. A move names the `version` it reads, and
    /// one that changed since fails before any byte arrives.
    pub(super) fn download(&self, item: &FileInfo, version: Option<&Version>, dir: &Path, limit: Option<u64>) -> Result<PathBuf> {
        anyhow::ensure!(!item.is_dir, "a bucket's folder is copied item by item");
        anyhow::ensure!(!matches!(item.name.as_str(), "" | "." | "..") && !item.name.contains(['/', '\\', '\0']), "{:?} is not a safe file name", item.name);
        let key = self.key(&item.path)?;
        let mut reader = self.client.get(&key, version.unwrap_or(&Version::default())).map_err(|error| copy_failed(error, &key, true))?;
        let target = dir.join(&item.name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&target).with_context(|| format!("cannot create {} without overwriting an existing file", target.display()))?;
        let copied = crate::progress::attempt(|| -> Result<()> {
            let mut buffer = vec![0u8; CHUNK];
            let mut written = 0u64;
            loop {
                crate::progress::check()?;
                let read = reader.read(&mut buffer).context("the download from the bucket stopped")?;
                if read == 0 {
                    return Ok(());
                }
                written += read as u64;
                if let Some(limit) = limit.filter(|limit| written > *limit) {
                    anyhow::bail!("the file is larger than {}", crate::format::file_size(limit));
                }
                file.write_all(&buffer[..read])?;
                crate::progress::advance(read as u64);
            }
        });
        if let Err(error) = copied {
            drop(file);
            let _ = fs::remove_file(&target);
            return Err(error).with_context(|| format!("cannot download {}", item.name));
        }
        Ok(target)
    }

    /// Uploads a file on this computer into the folder `parent`, under its own name.
    pub(super) fn import_file(&self, source: &Path, parent: &str) -> Result<FileInfo> {
        let name = source.file_name().and_then(|name| name.to_str()).filter(|name| valid_step(name)).with_context(|| format!("{} has no name a bucket can keep", source.display()))?;
        let metadata = fs::symlink_metadata(source).with_context(|| format!("cannot inspect {}", source.display()))?;
        anyhow::ensure!(metadata.is_file(), "{} is not a file", source.display());
        let path = format!("{parent}/{name}");
        let key = self.key(&path)?;
        self.ensure_free(&key, name)?;
        let mut file = fs::File::open(source).with_context(|| format!("cannot open {}", source.display()))?;
        self.client.upload(&key, &mut file, metadata.len())?;
        Ok(FileInfo { name: display_name(name), path, size: metadata.len(), is_dir: false, hidden: Hidden::No, mod_time: super::mod_time(std::time::SystemTime::now()) })
    }

    /// A folder is an empty object named for it, ending in `/`.
    pub(super) fn create_directory(&self, parent: &str, name: &str) -> Result<FileInfo> {
        let key = self.free_key(parent, name)?;
        self.client.put(&format!("{key}/"), &[])?;
        Ok(FileInfo { name: display_name(name), path: format!("{parent}/{name}"), size: 0, is_dir: true, hidden: Hidden::No, mod_time: None })
    }

    pub(super) fn create_file(&self, parent: &str, name: &str, content: &str) -> Result<FileInfo> {
        let key = self.free_key(parent, name)?;
        self.client.put(&key, content.as_bytes())?;
        let modified = super::mod_time(std::time::SystemTime::now());
        Ok(FileInfo { name: display_name(name), path: format!("{parent}/{name}"), size: content.len() as u64, is_dir: false, hidden: Hidden::No, mod_time: modified })
    }

    /// Copies the object or folder at `from` to `to`, on the provider.
    pub(super) fn copy(&self, from: &str, to: &str) -> Result<()> {
        self.copy_keys(from, to, false).map(drop)
    }

    /// A copy to the new name, then the original's deletion: a bucket has
    /// no rename. Each original goes only once every copy is confirmed,
    /// none after a cancel, and none that changed since its copy read it.
    pub(super) fn rename(&self, from: &str, to: &str) -> Result<FileInfo> {
        let copied = self.copy_keys(from, to, true)?;
        for (key, version) in &copied.originals {
            crate::progress::check()?;
            self.client.delete_original(key, version).map_err(|error| match changed(&error) {
                true => original_kept(key),
                false => error.context("the copy under the new name is made, but the original could not be deleted"),
            })?;
        }
        let name = display_name(to.rsplit('/').next().unwrap_or_default());
        Ok(FileInfo { name, path: to.into(), size: copied.size, is_dir: copied.folder, hidden: Hidden::No, mod_time: copied.modified })
    }

    /// Deletes the file at `path` that a move to another place read as
    /// `version`, only while it is still that one.
    pub(super) fn delete_original(&self, path: &str, version: &Version) -> Result<()> {
        let key = self.key(path)?;
        self.client.delete_original(&key, version).map_err(|error| if changed(&error) { original_kept(&key) } else { error })
    }

    /// Deletes the object, or everything in the folder, for good.
    pub(super) fn delete(&self, path: &str) -> Result<()> {
        let key = self.key(path)?;
        let folder = format!("{key}/");
        let inside = self.client.list(&folder, false)?.objects;
        reachable(path, &folder, inside.iter().map(|object| object.key.as_str()))?;
        if inside.is_empty() {
            return self.client.delete(&key);
        }
        for object in inside {
            crate::progress::check()?;
            self.client.delete(&object.key)?;
        }
        Ok(())
    }

    /// A folder left with nothing in it keeps only its marker, if it has one.
    pub(super) fn remove_empty_directory(&self, path: &str) -> Result<()> {
        self.client.delete(&format!("{}/", self.key(path)?))
    }

    /// Every key of the object or folder at `from`, copied to `to`. Keys
    /// no path names are copied too, so a renamed folder loses nothing.
    /// Each copy reads the version listed or found, and stops at one that
    /// changed, saying so for a move when `moving`.
    fn copy_keys(&self, from: &str, to: &str, moving: bool) -> Result<Copied> {
        let (source, target) = (self.key(from)?, self.key(to)?);
        let folder = format!("{source}/");
        anyhow::ensure!(source != target && !target.starts_with(&folder), "“{}” cannot go inside itself", display_name(from.rsplit('/').next().unwrap_or_default()));
        self.ensure_free(&target, to.rsplit('/').next().unwrap_or_default())?;
        let inside = self.client.list(&folder, false)?.objects;
        reachable(from, &folder, inside.iter().map(|object| object.key.as_str()))?;
        if inside.is_empty() {
            let head = self.client.head(&source)?.ok_or(Problem::Gone)?;
            let version = self.client.copy(&source, &head.version, &target, head.size).map_err(|error| copy_failed(error, &source, moving))?;
            return Ok(Copied { originals: vec![(source, version)], folder: false, size: head.size, modified: head.modified });
        }
        let mut originals = Vec::with_capacity(inside.len());
        let mut created: Vec<(String, Version)> = Vec::with_capacity(inside.len());
        // Clean up only keys created by this attempt that still match the version
        // BoxBox wrote, so a replacement by another app is never deleted.
        let cleanup = |created: Vec<(String, Version)>| {
            for (key, version) in created.into_iter().rev() {
                if version.etag.is_none() {
                    continue;
                }
                if let Err(clean) = self.client.delete_original(&key, &version) {
                    log::warn!("could not clean up partial bucket copy {key}: {clean:#}");
                }
            }
        };
        for object in inside {
            if let Err(error) = crate::progress::check() {
                cleanup(created);
                return Err(error);
            }
            // `Client::page` keeps only keys under `folder`; a slice would abort the app if one slipped by.
            let rest = match object.key.strip_prefix(&folder).with_context(|| format!("the storage provider listed {:?} inside {folder:?}", object.key)) {
                Ok(rest) => rest,
                Err(error) => {
                    cleanup(created);
                    return Err(error);
                }
            };
            let listed = Version { etag: object.etag };
            let dest = format!("{target}/{rest}");
            match self.client.copy_with_dest(&object.key, &listed, &dest, object.size) {
                Ok((version, dest_version)) => {
                    created.push((dest, dest_version));
                    originals.push((object.key, version));
                }
                Err(error) => {
                    cleanup(created);
                    return Err(copy_failed(error, &object.key, moving));
                }
            }
        }
        Ok(Copied { originals, folder: true, size: 0, modified: None })
    }

    /// The key for `name` in `parent`, which nothing holds yet.
    fn free_key(&self, parent: &str, name: &str) -> Result<String> {
        anyhow::ensure!(valid_step(name), "“{name}” cannot be a name in a bucket");
        let key = self.key(&format!("{parent}/{name}"))?;
        self.ensure_free(&key, name)?;
        Ok(key)
    }

    /// Refuses `key`, named `name`, unless the bucket says it holds neither
    /// an object nor a folder there, right before a write. A HeadObject the
    /// keys may not make refuses too: a lookup that failed proves nothing.
    fn ensure_free(&self, key: &str, name: &str) -> Result<()> {
        anyhow::ensure!(!self.is_folder(key)? && self.client.head(key)?.is_none(), "“{}” already exists", display_name(name));
        Ok(())
    }

    fn is_folder(&self, key: &str) -> Result<bool> {
        let page = self.client.page(&format!("{key}/"), false, None, Some(1))?;
        Ok(!page.objects.is_empty() || !page.prefixes.is_empty())
    }

    /// The key `path` names, below the root.
    fn key(&self, path: &str) -> Result<String> {
        let below = path.strip_prefix(ROOT).and_then(|rest| rest.strip_prefix('/')).with_context(|| format!("{path} is not in this bucket"))?;
        anyhow::ensure!(below.split('/').all(valid_step), "{path} is not a place in this bucket");
        Ok(format!("{}{below}", self.prefix))
    }

    /// The keys' start for what is inside the folder `path`.
    fn folder(&self, path: &str) -> Result<String> {
        match path == ROOT {
            true => Ok(self.prefix.clone()),
            false => Ok(format!("{}/", self.key(path)?)),
        }
    }
}

/// Whether a request failed because the object is no longer the version
/// it was meant to read or delete.
fn changed(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Problem>() == Some(&Problem::Changed)
}

/// A copy refused because its original at `key` changed, naming it. A move
/// stops there, before any original is deleted.
fn copy_failed(error: anyhow::Error, key: &str, moving: bool) -> anyhow::Error {
    match (changed(&error), moving) {
        (false, _) => error,
        (true, true) => anyhow::anyhow!("“{}” changed while BoxBox was copying it. Nothing was moved.", key_name(key)),
        (true, false) => anyhow::anyhow!("“{}” changed while BoxBox was copying it, so it was not copied.", key_name(key)),
    }
}

/// A move's original at `key` that another app changed after its copy read
/// it, so its deletion kept it.
fn original_kept(key: &str) -> anyhow::Error {
    anyhow::anyhow!("“{}” changed while BoxBox was moving it, so the original was kept. The copy may be out of date.", key_name(key))
}

/// A key's last step, as it is shown.
fn key_name(key: &str) -> String {
    display_name(key.trim_end_matches('/').rsplit('/').next().unwrap_or_default())
}

/// Refuses a folder holding a key with a `.` or `..` step below `folder`,
/// before anything in it changes: a URL folds such steps, so no request
/// reaches that key.
fn reachable<'a>(path: &str, folder: &str, keys: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let unreachable = keys.into_iter().filter_map(|key| key.strip_prefix(folder)).find(|rest| rest.split('/').any(|step| matches!(step, "." | "..")));
    match unreachable {
        Some(rest) => anyhow::bail!("“{}” holds {rest:?}, a name with a . or .. step that BoxBox cannot reach, so nothing in it was changed", display_name(path.rsplit('/').next().unwrap_or_default())),
        None => Ok(()),
    }
}

#[cfg(test)]
mod provider_test;
