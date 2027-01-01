//! File-manager operations backed by a native filesystem, a remote BoxBox
//! HTTP server, or a Google Drive or S3-compatible bucket reached directly
//! from this device, Google Drive through Google's API or through rclone.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::local::{Identity, LocalFiles};

pub(crate) mod bucket;
pub(crate) mod drive;
mod http;
mod representation;
use bucket::BucketApi;
use drive::{DriveApi, DriveEngine};
use http::RemoteApi;
pub(crate) use drive::Twin;
pub(crate) use crate::s3::client::Version;
pub use representation::{unavailable, Form, Purpose, Representation, ShortcutTo, Unavailable, WebOnly};

/// Returned by `Api::move_to_trash` when the server refuses Trash recovery (disabled policy or
/// item exceeds Trash byte budget) and requires explicit permanent-delete confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryUnavailable {
    pub reason: String,
}

impl std::fmt::Display for RecoveryUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for RecoveryUnavailable {}

#[derive(Clone, Debug, Deserialize)]
#[serde(from = "WireFileInfo")]
pub struct FileInfo {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
    pub hidden: Hidden,
    /// Milliseconds since the Unix epoch. A number, not the server's RFC 3339
    /// text: a 20,000-entry folder sorted by date parsed every one of them.
    pub mod_time: Option<i64>,
}

/// How an entry is hidden besides by a dot name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hidden {
    #[default]
    No,
    /// Named in its folder's `.hidden` file, or carrying Windows' hidden
    /// attribute: what Hide sets and Unhide clears.
    Marked,
    /// A Windows system file, hidden whatever its hidden attribute says.
    #[cfg_attr(not(windows), allow(dead_code))]
    System,
    /// A search result inside a hidden folder below the one searched, which
    /// shows and hides with that folder.
    Inside,
}

/// An entry as a server sends it, with a flag for each way it is hidden.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireFileInfo {
    name: String,
    /// Not sent by the list endpoint; `list` joins it from the directory path.
    #[serde(default)]
    path: String,
    size: u64,
    is_dir: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    inside_hidden: bool,
    #[serde(default, deserialize_with = "rfc3339_millis")]
    mod_time: Option<i64>,
}

impl From<WireFileInfo> for FileInfo {
    fn from(wire: WireFileInfo) -> Self {
        let hidden = match (wire.inside_hidden, wire.hidden) {
            (true, _) => Hidden::Inside,
            (false, true) => Hidden::Marked,
            (false, false) => Hidden::No,
        };
        Self { name: wire.name, path: wire.path, size: wire.size, is_dir: wire.is_dir, hidden, mod_time: wire.mod_time }
    }
}

impl FileInfo {
    pub fn is_hidden(&self) -> bool {
        self.hidden != Hidden::No || self.name.starts_with('.')
    }

    /// Whether Unhide shows it again; a dot name stays hidden until it is renamed.
    pub fn can_unhide(&self) -> bool {
        self.hidden == Hidden::Marked && !self.name.starts_with('.')
    }
}

/// What the item menu's Hide or Unhide does to a selection: Hide while any item
/// is shown, as Pin does for a folder, else Unhide; with the paths it changes.
#[derive(Debug, PartialEq, Eq)]
pub enum HiddenChange {
    Hide(Vec<String>),
    Unhide(Vec<String>),
}

impl HiddenChange {
    pub fn of(items: &[FileInfo]) -> Self {
        let paths = |keep: fn(&FileInfo) -> bool| items.iter().filter(|item| keep(item)).map(|item| item.path.clone()).collect::<Vec<_>>();
        let shown = paths(|item| !item.is_hidden());
        if shown.is_empty() {
            Self::Unhide(paths(FileInfo::can_unhide))
        } else {
            Self::Hide(shown)
        }
    }

    pub fn paths(&self) -> &[String] {
        match self {
            Self::Hide(paths) | Self::Unhide(paths) => paths,
        }
    }
}

pub fn mod_time(time: std::time::SystemTime) -> Option<i64> {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).ok(),
        Err(before) => i64::try_from(before.duration().as_millis()).ok().map(|millis| -millis),
    }
}

fn rfc3339_millis<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.and_then(|text| chrono::DateTime::parse_from_rfc3339(&text).ok()).map(|date| date.timestamp_millis()))
}

#[derive(Debug, Deserialize)]
struct FileList {
    path: String,
    items: Vec<FileInfo>,
}

/// `GET /search`: the server echoes the request so a response can be matched to it.
#[derive(Debug, Deserialize)]
struct SearchResponse {
    path: String,
    query: String,
    results: Vec<FileInfo>,
    count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RootKind {
    #[default]
    Drive,
    Place,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MountPoint {
    pub name: String,
    pub label: Option<String>,
    #[serde(default, deserialize_with = "root_kind")]
    pub kind: RootKind,
}

impl MountPoint {
    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

/// The server sends `""` for drives, so anything but "place" is a drive.
fn root_kind<'de, D: serde::Deserializer<'de>>(de: D) -> Result<RootKind, D::Error> {
    let raw = Option::<String>::deserialize(de)?;
    Ok(match raw.as_deref() {
        Some("place") => RootKind::Place,
        _ => RootKind::Drive,
    })
}

fn deserialize_expiry<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<String>, D::Error> {
    let raw = Option::<String>::deserialize(de)?;
    Ok(raw.filter(|value| !value.is_empty()))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    pub original_path: String,
    pub deleted_at: String,
    pub is_dir: bool,
    pub can_restore: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteIdentity {
    pub username: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub server_name: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccessEntry {
    pub path: String,
    pub mount_name: String,
    pub name: String,
    pub is_dir: bool,
    pub level: String,
    pub source: String,
    #[serde(default)]
    pub granted_by: Option<String>,
    pub available: bool,
    #[serde(default)]
    pub capabilities: RemoteCapabilities,
    #[serde(default)]
    pub read_only_reason: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RemoteCapabilities {
    pub view: bool,
    pub download: bool,
    pub upload: bool,
    pub edit: bool,
    pub delete: bool,
    pub manage: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirectShare {
    pub id: String,
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub recipient: String,
    pub granted_by: String,
    pub level: String,
    pub available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteTrashRestoreConflict {
    Fail,
    KeepBoth,
    Replace,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharePermissions {
    pub view: bool,
    pub download: bool,
    pub upload: bool,
    pub delete: bool,
    pub manage: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareSummary {
    pub id: String,
    pub token: String,
    pub url: String,
    pub file_name: String,
    pub path: String,
    pub permissions: SharePermissions,
    pub max_upload_bytes: i64,
    pub is_folder: bool,
    pub created_at: String,
    #[serde(default, deserialize_with = "deserialize_expiry")]
    pub expires_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveStats {
    pub name: String,
    pub label: Option<String>,
    pub device: Option<String>,
    pub fs_type: Option<String>,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub used_pct: f64,
    #[serde(default)]
    pub read_only: bool,
}

impl DriveStats {
    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Deserialize)]
struct RootsResponse {
    roots: Vec<MountPoint>,
}

#[derive(Deserialize)]
struct DriveStatsResponse {
    drives: Vec<DriveStats>,
}

/// Which provider an `Api` reaches. Two handles to one provider are equal;
/// two Google accounts, or Google Drive and this computer, are not.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProviderId {
    Local,
    /// A BoxBox server by its credential-free URL; empty when the URL is invalid.
    Server { url: String },
    /// A Google Drive connection by its saved id: an account signed in here,
    /// or an rclone remote used as a location.
    GoogleDrive { connection: String },
    /// An S3-compatible bucket by its saved connection's id.
    Bucket { connection: String },
}

impl ProviderId {
    /// `path` made unique across providers, for what is kept by path: this
    /// computer's paths as they are, another provider's after its name.
    pub fn scoped(&self, path: &str) -> String {
        match self {
            Self::Local => path.to_string(),
            Self::Server { url } => format!("{url} {path}"),
            Self::GoogleDrive { connection } => format!("google-drive:{connection} {path}"),
            Self::Bucket { connection } => format!("bucket:{connection} {path}"),
        }
    }
}

/// Where a bucket's item really is: its endpoint, bucket and full key.
/// Providers are told apart by connection, but two saved buckets can reach
/// one object by two paths, as when one shows all of a bucket and the
/// other only its `shared` folder. A transfer compares these to know an
/// item from its own source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectLocation {
    endpoint: String,
    bucket: String,
    /// The key without a trailing `/`; a connection's top is its folder's, empty for all of the bucket.
    key: String,
}

impl ObjectLocation {
    /// Whether this is `folder` itself or lies inside it.
    pub fn within(&self, folder: &Self) -> bool {
        let below = folder.key.is_empty() || self.key.strip_prefix(&folder.key).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        self.endpoint == folder.endpoint && self.bucket == folder.bucket && below
    }
}

/// Whether `error` says the provider stopped serving this computer: Google
/// refused its sign-in, the account was disconnected, the rclone location
/// was removed, or the bucket was. Nothing after it can work, so a transfer
/// ends rather than asking about each item. A download cut off part way
/// carries it inside its read error.
pub fn stopped(error: &anyhow::Error) -> bool {
    let ended = |cause: &(dyn std::error::Error + 'static)| {
        cause.is::<crate::google::Refused>()
            || cause.is::<crate::google::Disconnected>()
            || cause.is::<crate::rclone::Removed>()
            || cause.downcast_ref::<crate::s3::Problem>() == Some(&crate::s3::Problem::Removed)
    };
    error.chain().any(|cause| ended(cause) || cause.downcast_ref::<std::io::Error>().and_then(std::io::Error::get_ref).is_some_and(|inner| ended(inner)))
}

/// Tells the item a move copied from one that took its path since, so the
/// move deletes only what it copied.
#[derive(Debug, PartialEq, Eq)]
pub enum Fingerprint {
    /// An entry on this computer.
    Local(Identity),
    /// An item on a server, by its size and modification time.
    Listed { size: u64, modified: Option<i64> },
    /// A bucket pins and checks its original by ETag through `version` and `delete_original`.
    Bucket,
}

/// What a provider can do, so the window offers only that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// New items, renames and deletions in its folders.
    pub writable: bool,
    /// Whether copies, pastes and drops land in its folders.
    pub upload: Upload,
    /// What Replace does to an item a copy meets.
    pub replace: Replace,
    /// A Trash that deleted items go to.
    pub trash: bool,
    /// Public share links.
    pub shares: bool,
    pub thumbnails: bool,
    /// Its files' bytes, for copies out, previews and drags to other apps.
    pub download: bool,
    /// A search box: by name below a folder, or the provider's own search.
    pub search: bool,
    /// Searching is the provider's own, a page at a time, with filters for
    /// contents, type, date and owner.
    pub filters: bool,
    /// Two items in one folder never show one name. Drive's can, and a
    /// bucket's can once made safe, so a copy out of either walks folders
    /// item by item and asks where names meet; a copy into either walks
    /// them too, so each item is its own step.
    pub unique_names: bool,
    /// A folder can hold two items with one name, as Google Drive's can:
    /// Keep both for a copy into it keeps the name.
    pub duplicate_names: bool,
    /// Hide and Unhide.
    pub hide: bool,
    /// Renames and moves copy each item, then delete the original, as a
    /// bucket has no rename.
    pub copy_then_delete: bool,
}

impl Capabilities {
    /// Whether files can be copied in, perhaps once the person allows it.
    pub fn takes_copies(&self) -> bool {
        self.upload != Upload::No
    }
}

/// Whether files can be copied into a provider's folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upload {
    Yes,
    /// Once the person allows BoxBox to add files, which the first copy in asks.
    AfterConsent,
    No,
}

/// What Replace does to the item already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replace {
    /// Deletes it, then copies the new one in.
    Delete,
    /// Keeps it and uploads the new bytes as its next version, as Google Drive keeps them.
    NewVersion,
}

enum Provider {
    Local(LocalFiles),
    Remote(RemoteApi),
    Drive(DriveApi),
    Bucket(BucketApi),
}

pub struct Api {
    provider: Provider,
}

/// What a Drive pane never asks for, as its capabilities say.
const DRIVE_READ_ONLY: &str = "BoxBox does not change items in Google Drive";
const DRIVE_CANNOT: &str = "BoxBox cannot do this with Google Drive yet";
/// What a bucket's pane never asks for: buckets have no search, Hide or thumbnails.
const BUCKET_CANNOT: &str = "BoxBox cannot do this in a bucket";

impl Api {
    /// `base` is the server origin, e.g. `http://127.0.0.1:8080`.
    ///
    /// This always constructs a remote provider, including when the URL is invalid.
    pub fn new(base: &str, token: Option<String>) -> Self {
        Self {
            provider: Provider::Remote(RemoteApi::new(base, token)),
        }
    }

    pub fn local() -> Result<Self> {
        Ok(Self {
            provider: Provider::Local(LocalFiles::new()?),
        })
    }

    pub fn local_with_root(root: PathBuf) -> Result<Self> {
        Ok(Self {
            provider: Provider::Local(LocalFiles::with_root(root)?),
        })
    }

    /// A Google Drive account, read through `engine`.
    pub(crate) fn google_drive(connection: String, account: String, engine: Box<dyn DriveEngine>) -> Self {
        Self {
            provider: Provider::Drive(DriveApi::new(connection, account, engine)),
        }
    }

    /// An S3-compatible bucket, reached through `client`, showing `folder` of it (all of it when empty).
    pub(crate) fn bucket(connection: String, client: crate::s3::Client, folder: &str) -> Self {
        Self {
            provider: Provider::Bucket(BucketApi::new(connection, client, folder)),
        }
    }

    /// A Google Drive remote of rclone's, read through `engine`; its top is
    /// called after the remote.
    pub(crate) fn rclone_drive(connection: String, remote: String, engine: Box<dyn DriveEngine>) -> Self {
        Self {
            provider: Provider::Drive(DriveApi::new(connection, format!("rclone remote “{remote}”"), engine).with_top(remote)),
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(&self.provider, Provider::Local(_))
    }

    pub fn identity(&self) -> ProviderId {
        match &self.provider {
            Provider::Local(_) => ProviderId::Local,
            Provider::Remote(remote) => ProviderId::Server { url: remote.server_url().unwrap_or_default().to_string() },
            Provider::Drive(drive) => ProviderId::GoogleDrive { connection: drive.connection().to_string() },
            Provider::Bucket(bucket) => ProviderId::Bucket { connection: bucket.connection().to_string() },
        }
    }

    /// Where `path` really is, for a bucket; `None` elsewhere, where the provider and the path say it.
    pub fn object_location(&self, path: &str) -> Option<ObjectLocation> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Drive(_) => None,
            Provider::Bucket(bucket) => bucket.location(path),
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        match &self.provider {
            Provider::Local(_) => Capabilities {
                writable: true,
                upload: Upload::Yes,
                replace: Replace::Delete,
                trash: true,
                shares: false,
                thumbnails: true,
                download: true,
                search: true,
                filters: false,
                unique_names: true,
                duplicate_names: false,
                hide: true,
                copy_then_delete: false,
            },
            Provider::Remote(_) => Capabilities {
                writable: true,
                upload: Upload::Yes,
                replace: Replace::Delete,
                trash: true,
                shares: true,
                thumbnails: true,
                download: true,
                search: true,
                filters: false,
                unique_names: true,
                duplicate_names: false,
                hide: true,
                copy_then_delete: false,
            },
            // Files are looked at, copied out, copied in where the engine can,
            // and found by Drive's own search where it can; nothing there is
            // renamed or deleted.
            Provider::Drive(drive) => {
                let offers = drive.offers();
                Capabilities {
                    writable: false,
                    upload: offers.upload,
                    replace: Replace::NewVersion,
                    trash: false,
                    shares: false,
                    thumbnails: offers.thumbnails,
                    download: true,
                    search: offers.search,
                    filters: offers.search,
                    unique_names: false,
                    duplicate_names: true,
                    hide: false,
                    copy_then_delete: false,
                }
            }
            // Names shown can meet once made safe, so folders are walked item
            // by item; keys cannot, so Keep both into a bucket renames.
            Provider::Bucket(_) => Capabilities {
                writable: true,
                upload: Upload::Yes,
                replace: Replace::Delete,
                trash: false,
                shares: false,
                thumbnails: false,
                download: true,
                search: false,
                filters: false,
                unique_names: false,
                duplicate_names: false,
                hide: false,
                copy_then_delete: true,
            },
        }
    }

    /// How Properties names where an item is: a server by its address, a
    /// Drive by its account; this computer needs no name.
    pub fn origin(&self) -> Option<(&'static str, String)> {
        match &self.provider {
            Provider::Local(_) => None,
            Provider::Remote(remote) => Some(("Server", remote.server_url().unwrap_or_default().to_string())),
            Provider::Drive(drive) => Some(("Account", format!("Google Drive · {}", drive.account()))),
            Provider::Bucket(bucket) => Some(("Bucket", format!("{} · {}", bucket.name(), bucket.host()))),
        }
    }

    /// The name of the item `path` names, where it differs from the path's
    /// last segment: a Drive item's path holds its ID.
    pub fn label(&self, path: &str) -> Option<String> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) => None,
            Provider::Drive(drive) => drive.label(path),
            Provider::Bucket(bucket) => bucket.label(path),
        }
    }

    /// `path` as a person reads it, each segment by its label.
    pub fn display_path(&self, path: &str) -> String {
        let mut prefix = String::new();
        let mut shown = Vec::new();
        for segment in path.split('/') {
            prefix = if prefix.is_empty() { segment.to_string() } else { format!("{prefix}/{segment}") };
            shown.push(self.label(&prefix).unwrap_or_else(|| segment.to_string()));
        }
        shown.join("/")
    }

    /// Learns the labels of the folders on `path` that no listing brought.
    /// Blocks on the network, so call it off the UI thread.
    pub fn resolve_labels(&self, path: &str) -> Result<()> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => Ok(()),
            Provider::Drive(drive) => drive.resolve_labels(path),
        }
    }

    /// Reads the labels of every folder on `path` again, as Refresh asks,
    /// and says whether one changed. Blocks on the network, so call it off
    /// the UI thread.
    pub fn refresh_labels(&self, path: &str) -> Result<bool> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => Ok(false),
            Provider::Drive(drive) => drive.refresh_labels(path),
        }
    }

    /// The folder a search result is in, as its row shows it: below the
    /// searched folder, the way from there; elsewhere, the whole way.
    pub fn result_location(&self, searched: &str, result: &str) -> String {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => crate::search::location(searched, result).to_string(),
            // Segments are IDs, named one prefix at a time.
            Provider::Drive(_) => {
                let Some((parent, _)) = result.rsplit_once('/') else { return String::new() };
                if parent == searched {
                    return String::new();
                }
                let names = self.display_path(parent);
                let Some(below) = parent.strip_prefix(searched).and_then(|rest| rest.strip_prefix('/')) else { return names };
                let skip = names.split('/').count().saturating_sub(below.split('/').count());
                names.split('/').skip(skip).collect::<Vec<_>>().join("/")
            }
        }
    }

    /// Whether a search can keep to the folder at `path`, for a provider whose
    /// search covers everything by default.
    pub fn searches_folder(&self, path: &str) -> bool {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => false,
            Provider::Drive(drive) => drive.searches_folder(path),
        }
    }

    /// One page of the provider's own search, as `filters` narrow it, from the
    /// folder at `path`; `page` is where the last page said to go on. Every
    /// page of one search shares its `run`, and sends nothing more once it
    /// is stopped.
    pub(crate) fn search_page(&self, path: &str, text: &str, filters: &drive::search::Filters, now: chrono::DateTime<chrono::Local>, page: Option<&str>, run: &crate::search::Run) -> Result<drive::search::Results> {
        let _span = crate::profile::span("api.search_page").with(|| path.to_string());
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) => anyhow::bail!("this location searches by name"),
            Provider::Drive(drive) => drive.search(path, text, filters, now, page, run),
            Provider::Bucket(_) => anyhow::bail!(BUCKET_CANNOT),
        }
    }

    /// Where the item opens on the provider's own website.
    pub fn web_link(&self, path: &str) -> Option<String> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => None,
            Provider::Drive(drive) => drive.web_link(path),
        }
    }

    /// The provider's own facts about an item, for Properties.
    pub fn facts(&self, path: &str) -> Vec<(&'static str, String)> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => Vec::new(),
            Provider::Drive(drive) => drive.facts(path),
        }
    }

    /// What `item` gives when it is previewed or copied out, from what is
    /// known already; nothing is fetched.
    pub fn representation(&self, item: &FileInfo, purpose: Purpose) -> Representation {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) => Representation::own(&item.name),
            Provider::Drive(drive) => drive.representation(item, purpose),
            Provider::Bucket(bucket) => bucket.representation(item),
        }
    }

    /// The shortcut `path` is, if it is one.
    pub fn shortcut(&self, path: &str) -> Option<ShortcutTo> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => None,
            Provider::Drive(drive) => drive.shortcut(path),
        }
    }

    /// `item` as what it stands for: a shortcut's target, fetched by ID,
    /// under the shortcut's name. Blocks on the network.
    pub fn resolve(&self, item: &FileInfo) -> Result<FileInfo> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => Ok(item.clone()),
            Provider::Drive(drive) => drive.resolve(item),
        }
    }

    /// What names the folder at `path` whichever way it was reached, so a
    /// walk that meets it again knows; `None` where paths alone say it.
    pub fn folder_identity(&self, path: &str) -> Option<String> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => None,
            Provider::Drive(drive) => drive.folder_identity(path),
        }
    }

    /// What tells the item apart from others with its name in its folder.
    pub(crate) fn twin(&self, path: &str) -> Option<Twin> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => None,
            Provider::Drive(drive) => drive.twin(path),
        }
    }

    /// Pairs with a server by the code its Settings show, returning the credential.
    pub fn redeem(base: &str, code: &str, client_name: &str) -> Result<String> {
        RemoteApi::new(base, None).redeem(code, client_name)
    }

    /// Asks the server to forget this computer's credential.
    pub fn revoke_self(&self) -> Result<()> {
        match &self.provider {
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(()),
            Provider::Remote(remote) => remote.revoke_self(),
        }
    }

    /// The configured, credential-free server base URL; local mode has no server URL.
    pub fn server_url(&self) -> Option<&str> {
        match &self.provider {
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
            Provider::Remote(remote) => remote.server_url(),
        }
    }

    /// The parent listing describes a server entry itself, including links.
    /// A direct file share can omit the parent, so it uses `shared_file`.
    pub fn stat(&self, path: &str) -> Result<FileInfo> {
        let _span = crate::profile::span("api.stat").with(|| path.to_string());
        match &self.provider {
            Provider::Local(local) => local.stat(path),
            Provider::Remote(remote) => {
                let (parent, name) = path.rsplit_once('/').with_context(|| format!("{path} is a drive, not an entry"))?;
                remote.list(parent)?.into_iter().find(|item| item.name == name).with_context(|| format!("{path} does not exist"))
            }
            Provider::Drive(drive) => drive.stat(path),
            Provider::Bucket(bucket) => bucket.stat(path),
        }
    }

    /// The virtual path of a real local path, for a local provider that can reach it.
    pub fn virtual_path(&self, real: &std::path::Path) -> Option<String> {
        match &self.provider {
            Provider::Local(local) => local.virtual_path(real),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
        }
    }

    /// The folder that holds a place such as Downloads, as Home or a drive reaches it.
    pub fn place_parent(&self, name: &str) -> Option<String> {
        match &self.provider {
            Provider::Local(local) => local.place_parent(name),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
        }
    }

    /// Like `virtual_path`, but a final link or junction names itself, not its target.
    pub fn virtual_entry_path(&self, real: &std::path::Path) -> Option<String> {
        match &self.provider {
            Provider::Local(local) => local.virtual_entry_path(real),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
        }
    }

    /// Virtual paths of the home and XDG user folders with their theme icons.
    /// Reads `user-dirs.dirs`, so call it off the UI thread.
    pub fn special_folders(&self) -> Vec<(String, &'static str)> {
        match &self.provider {
            Provider::Local(local) => local.special_folders(),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => Vec::new(),
        }
    }

    pub fn local_path(&self, path: &str) -> Result<Option<PathBuf>> {
        match &self.provider {
            Provider::Local(local) => local.local_path(path).map(Some),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(None),
        }
    }

    /// The real path a local virtual path names, worked out without touching the disk.
    pub fn lexical_path(&self, path: &str) -> Option<PathBuf> {
        match &self.provider {
            Provider::Local(local) => local.lexical_path(path),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
        }
    }

    /// What a move checks its original against before deleting it: a local
    /// entry as it is now, a server's item as its listing showed it.
    pub fn fingerprint(&self, item: &FileInfo) -> Result<Fingerprint> {
        match &self.provider {
            Provider::Local(local) => local.identity(&item.path).map(Fingerprint::Local),
            Provider::Remote(_) => Ok(Fingerprint::Listed { size: item.size, modified: item.mod_time }),
            Provider::Bucket(_) => Ok(Fingerprint::Bucket),
            // A move never deletes from Google Drive.
            Provider::Drive(_) => anyhow::bail!(DRIVE_CANNOT),
        }
    }

    /// A move rechecks the source after copying, before removing the original.
    pub fn unchanged(&self, item: &FileInfo, before: &Fingerprint) -> Result<bool> {
        let now = match &self.provider {
            Provider::Local(local) => Fingerprint::Local(local.identity(&item.path)?),
            Provider::Remote(remote) => {
                let fresh = match remote.entries(&[&item.path])? {
                    Some(mut entries) if entries.len() == 1 => entries.remove(0),
                    Some(_) => return Ok(false),
                    None => self.stat(&item.path)?,
                };
                if fresh.path != item.path || fresh.is_dir != item.is_dir { return Ok(false); }
                Fingerprint::Listed { size: fresh.size, modified: fresh.mod_time }
            }
            Provider::Bucket(_) => Fingerprint::Bucket,
            Provider::Drive(_) => anyhow::bail!(DRIVE_CANNOT),
        };
        Ok(now == *before)
    }

    /// Like `local_path`, but a final symbolic link names the link, not its target.
    pub fn entry_path(&self, path: &str) -> Result<Option<PathBuf>> {
        match &self.provider {
            Provider::Local(local) => local.entry_path(path).map(Some),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(None),
        }
    }

    pub fn roots(&self) -> Result<Vec<MountPoint>> {
        let _span = crate::profile::span("api.roots");
        match &self.provider {
            Provider::Local(local) => local.roots(),
            Provider::Remote(remote) => remote.roots(),
            Provider::Drive(drive) => Ok(drive.roots()),
            Provider::Bucket(bucket) => Ok(bucket.roots()),
        }
    }

    pub fn drives(&self) -> Result<Vec<DriveStats>> {
        let _span = crate::profile::span("api.drives");
        match &self.provider {
            Provider::Local(local) => local.drives(),
            Provider::Remote(remote) => remote.drives(),
            Provider::Drive(drive) => drive.drives(),
            Provider::Bucket(bucket) => Ok(bucket.drives()),
        }
    }

    pub fn trash(&self) -> Result<Vec<TrashItem>> {
        let _span = crate::profile::span("api.trash");
        match &self.provider {
            Provider::Local(local) => local.trash(),
            Provider::Remote(remote) => remote.trash(),
            Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Trash is available only for local storage and BoxBox servers"),
        }
    }

    pub fn move_to_trash(&self, path: &str) -> Result<TrashItem> {
        let _span = crate::profile::span("api.move_to_trash").with(|| path.to_string());
        match &self.provider {
            Provider::Local(local) => local.move_to_trash(path),
            Provider::Remote(remote) => remote.move_to_trash(path),
            Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Trash is available only for local storage and BoxBox servers"),
        }
    }

    pub fn remote_identity(&self) -> Result<Option<RemoteIdentity>> {
        match &self.provider {
            Provider::Remote(remote) => remote.me().map(Some),
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(None),
        }
    }

    pub fn my_access(&self) -> Result<Vec<RemoteAccessEntry>> {
        match &self.provider {
            Provider::Remote(remote) => remote.my_access(),
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(Vec::new()),
        }
    }

    pub(crate) fn shared_file(&self, path: &str) -> Result<FileInfo> {
        match &self.provider {
            Provider::Remote(remote) => remote.file_info(path),
            _ => self.stat(path),
        }
    }

    /// Server entries in request order, omitting missing paths. None requires a listing.
    pub(crate) fn server_entries(&self, paths: &[&str]) -> Result<Option<Vec<FileInfo>>> {
        match &self.provider {
            Provider::Remote(remote) => remote.entries(paths),
            _ => Ok(None),
        }
    }

    pub fn shared_with_me(&self) -> Result<Vec<RemoteDirectShare>> {
        match &self.provider {
            Provider::Remote(remote) => remote.shared_with_me(),
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(Vec::new()),
        }
    }

    pub fn rescan_storage(&self) -> Result<()> {
        match &self.provider {
            Provider::Remote(remote) => remote.rescan_storage(),
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => Ok(()),
        }
    }

    pub fn compress(&self, paths: &[String], destination: &str) -> Result<()> {
        let _span = crate::profile::span("api.compress").with(|| destination.to_string());
        match &self.provider {
            Provider::Local(local) => local.compress(paths, destination),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Compress is available only for local files"),
        }
    }

    /// Extracts the archive at `path` into `folder`; returns what it made there.
    pub fn extract(&self, path: &str, folder: &str) -> Result<String> {
        let _span = crate::profile::span("api.extract").with(|| path.to_string());
        match &self.provider {
            Provider::Local(local) => local.extract(path, folder),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Extracting is available only for local files"),
        }
    }

    pub fn create_link(&self, target: &str, link: &str) -> Result<()> {
        let _span = crate::profile::span("api.create_link").with(|| link.to_string());
        match &self.provider {
            Provider::Local(local) => local.create_link(target, link),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Links are available only for local files"),
        }
    }

    pub fn trash_has_items(&self) -> bool {
        let _span = crate::profile::span("api.trash_has_items");
        match &self.provider {
            Provider::Local(local) => local.trash_has_items(),
            Provider::Remote(remote) => remote.trash_has_items(),
            Provider::Drive(_) | Provider::Bucket(_) => false,
        }
    }

    /// Deletes everything in Trash; returns how many items there were.
    pub fn empty_trash(&self) -> Result<usize> {
        let _span = crate::profile::span("api.empty_trash");
        match &self.provider {
            Provider::Local(local) => local.empty_trash(),
            Provider::Remote(remote) => remote.empty_trash(),
            Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Trash is available only for local storage and BoxBox servers"),
        }
    }

    pub fn trash_files(&self) -> Option<PathBuf> {
        match &self.provider {
            Provider::Local(local) => Some(local.trash_files()),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
        }
    }

    pub fn restore_trash(&self, id: &str) -> Result<()> {
        self.restore_trash_with_conflict(id, RemoteTrashRestoreConflict::Fail)
    }

    pub fn restore_trash_with_conflict(&self, id: &str, conflict: RemoteTrashRestoreConflict) -> Result<()> {
        let _span = crate::profile::span("api.restore_trash").with(|| id.to_string());
        match &self.provider {
            Provider::Local(local) => local.restore_trash(id),
            Provider::Remote(remote) => remote.restore_trash(id, conflict),
            Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Trash is available only for local storage and BoxBox servers"),
        }
    }

    pub fn delete_trash(&self, id: &str) -> Result<()> {
        let _span = crate::profile::span("api.delete_trash").with(|| id.to_string());
        match &self.provider {
            Provider::Local(local) => local.delete_trash(id),
            Provider::Remote(remote) => remote.delete_trash(id),
            Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("Trash is available only for local storage and BoxBox servers"),
        }
    }

    pub fn list(&self, path: &str) -> Result<Vec<FileInfo>> {
        let _span = crate::profile::span("api.list").with(|| path.to_string());
        match &self.provider {
            Provider::Local(local) => local.list(path),
            Provider::Remote(remote) => remote.list(path),
            Provider::Drive(drive) => drive.list(path),
            Provider::Bucket(bucket) => bucket.list(path),
        }
    }

    /// As `list`, with the version each file was listed at where its
    /// provider tells versions apart, for a move that walks the folder.
    pub fn list_versions(&self, path: &str) -> Result<Vec<(FileInfo, Option<Version>)>> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Drive(_) => Ok(self.list(path)?.into_iter().map(|item| (item, None)).collect()),
            Provider::Bucket(bucket) => bucket.list_versions(path),
        }
    }

    /// The version of the file at `path` there now, where its provider
    /// tells versions apart, for a move to another provider. Blocks on the network.
    pub fn version(&self, path: &str) -> Result<Option<Version>> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Drive(_) => Ok(None),
            Provider::Bucket(bucket) => bucket.version(path).map(Some),
        }
    }

    /// The best name matches below a folder, best first. A local search reports
    /// its matches so far through `progress`; a server answers once.
    pub fn search(&self, request: &crate::search::Request, progress: &mut dyn FnMut(Vec<FileInfo>)) -> Result<Vec<FileInfo>> {
        let _span = crate::profile::span("api.search").with(|| request.path.to_string());
        match &self.provider {
            Provider::Local(local) => local.search(request, progress),
            Provider::Remote(remote) => remote.search(request),
            // Google Drive searches a page at a time, through `search_page`.
            Provider::Drive(_) => anyhow::bail!(DRIVE_CANNOT),
            Provider::Bucket(_) => anyhow::bail!(BUCKET_CANNOT),
        }
    }

    pub fn create_directory(&self, parent: &str, name: &str) -> Result<FileInfo> {
        let _span = crate::profile::span("api.create_directory").with(|| parent.to_string());
        match &self.provider {
            Provider::Local(local) => local.create_directory(parent, name),
            Provider::Remote(remote) => remote.create_directory(parent, name),
            Provider::Drive(drive) => drive.create_directory(parent, name),
            Provider::Bucket(bucket) => bucket.create_directory(parent, name),
        }
    }

    /// The item named `name` in `parent`, where a copy of that name would
    /// meet it; in Google Drive only one of the same kind, file or folder.
    /// A filesystem or server that cannot find it has none; a bucket's
    /// lookup that fails is an error, as Drive's is. Blocks on the network.
    pub fn existing(&self, parent: &str, name: &str, is_dir: bool) -> Result<Option<FileInfo>> {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) => {
                let path = if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") };
                Ok(self.stat(&path).ok())
            }
            Provider::Drive(drive) => drive.existing(parent, name, is_dir),
            Provider::Bucket(bucket) => bucket.existing(parent, name),
        }
    }

    /// Whether Replace can give the item at `path` new bytes: with
    /// `Replace::NewVersion`, only a file that has its own.
    pub fn replaceable(&self, item: &FileInfo) -> bool {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => true,
            Provider::Drive(drive) => !item.is_dir && drive.has_own_bytes(&item.path),
        }
    }

    /// Uploads `source` as the next version of the file at `existing`, for
    /// a provider whose Replace keeps versions.
    pub fn replace_file(&self, source: &Path, existing: &str) -> Result<FileInfo> {
        let _span = crate::profile::span("api.replace_file").with(|| existing.to_string());
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => anyhow::bail!("Replace deletes the item here before copying"),
            Provider::Drive(drive) => drive.replace_file(source, existing),
        }
    }

    /// A folder for a copy of one of this computer's folders to fill, which
    /// only this user can open until `set_permissions`; elsewhere, as
    /// `create_directory`.
    pub fn create_private_directory(&self, parent: &str, name: &str) -> Result<FileInfo> {
        match &self.provider {
            Provider::Local(local) => local.create_private_directory(parent, name),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => self.create_directory(parent, name),
        }
    }

    /// The permissions of this computer's entry at `path`; `None` for a
    /// provider whose entries have none.
    pub fn permissions(&self, path: &str) -> Option<std::fs::Permissions> {
        match &self.provider {
            Provider::Local(local) => local.permissions(path).ok(),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => None,
        }
    }

    /// Gives this computer's folder at `path` the permissions its copy's source had.
    pub fn set_permissions(&self, path: &str, permissions: std::fs::Permissions) -> Result<()> {
        match &self.provider {
            Provider::Local(local) => local.set_permissions(path, permissions),
            Provider::Remote(_) | Provider::Drive(_) | Provider::Bucket(_) => anyhow::bail!("{path} has no permissions here"),
        }
    }

    pub fn create_file(&self, parent: &str, name: &str, content: &str) -> Result<FileInfo> {
        let _span = crate::profile::span("api.create_file").with(|| parent.to_string());
        match &self.provider {
            Provider::Local(local) => local.create_file(parent, name, content),
            Provider::Remote(remote) => remote.create_file(parent, name, content),
            Provider::Drive(_) => anyhow::bail!(DRIVE_READ_ONLY),
            Provider::Bucket(bucket) => bucket.create_file(parent, name, content),
        }
    }

    pub fn rename(&self, old_path: &str, new_path: &str) -> Result<FileInfo> {
        let _span = crate::profile::span("api.rename").with(|| old_path.to_string());
        match &self.provider {
            Provider::Local(local) => local.rename(old_path, new_path),
            Provider::Remote(remote) => remote.rename(old_path, new_path),
            Provider::Drive(_) => anyhow::bail!(DRIVE_READ_ONLY),
            Provider::Bucket(bucket) => bucket.rename(old_path, new_path),
        }
    }

    /// Hides or shows entries without renaming them: by their folder's `.hidden`
    /// on Linux and on a server, by the hidden attribute on Windows.
    pub fn set_hidden(&self, paths: &[String], hidden: bool) -> Result<()> {
        let _span = crate::profile::span("api.set_hidden").with(|| paths.len().to_string());
        match &self.provider {
            Provider::Local(local) => local.set_hidden(paths, hidden),
            Provider::Remote(remote) => paths.iter().try_for_each(|path| remote.set_hidden(path, hidden)),
            Provider::Drive(_) => anyhow::bail!(DRIVE_READ_ONLY),
            Provider::Bucket(_) => anyhow::bail!(BUCKET_CANNOT),
        }
    }

    pub fn delete(&self, path: &str, confirm: bool) -> Result<()> {
        let _span = crate::profile::span("api.delete").with(|| path.to_string());
        match &self.provider {
            Provider::Local(local) => local.delete(path, confirm),
            Provider::Remote(remote) => remote.delete(path, confirm),
            Provider::Drive(_) => anyhow::bail!(DRIVE_READ_ONLY),
            Provider::Bucket(bucket) => bucket.delete(path),
        }
    }

    /// Deletes the original of a file moved to another provider, only while
    /// it is still the `version` the move read, where it names one; else as
    /// `delete`.
    pub fn delete_original(&self, path: &str, version: Option<&Version>) -> Result<()> {
        match (&self.provider, version) {
            (Provider::Bucket(bucket), Some(version)) => bucket.delete_original(path, version),
            _ => self.delete(path, true),
        }
    }

    pub fn remove_empty_directory(&self, path: &str) -> Result<()> {
        match &self.provider {
            Provider::Local(local) => local.remove_empty_directory(path),
            Provider::Remote(remote) => remote.remove_empty_directory(path),
            Provider::Drive(_) => anyhow::bail!(DRIVE_READ_ONLY),
            Provider::Bucket(bucket) => bucket.remove_empty_directory(path),
        }
    }

    /// Writes the item into `dir` as `item.name`, for a copy.
    pub fn download(&self, item: &FileInfo, dir: &Path) -> Result<PathBuf> {
        self.download_at_most(item, Purpose::Copy, dir, None)
    }

    /// As `download`, of the `version` a move reads, where it names one: a
    /// file that is no longer that version fails.
    pub fn download_version(&self, item: &FileInfo, version: Option<&Version>, dir: &Path) -> Result<PathBuf> {
        match (&self.provider, version) {
            (Provider::Bucket(bucket), Some(_)) => {
                let _span = crate::profile::span("api.download").with(|| item.path.to_string());
                bucket.download(item, version, dir, None)
            }
            _ => self.download(item, dir),
        }
    }

    /// As `download`, for `purpose`, stopping a provider's file at `limit` bytes.
    pub fn download_at_most(&self, item: &FileInfo, purpose: Purpose, dir: &Path, limit: Option<u64>) -> Result<PathBuf> {
        let _span = crate::profile::span("api.download").with(|| item.path.to_string());
        match &self.provider {
            Provider::Local(local) => local.download(item, dir),
            Provider::Remote(remote) => remote.download(item, dir, limit),
            Provider::Drive(drive) => drive.download(item, purpose, dir, limit),
            Provider::Bucket(bucket) => bucket.download(item, None, dir, limit),
        }
    }

    /// Copies `source` to the exact virtual destination path, including its new name.
    pub fn copy(&self, source: &str, destination: &str) -> Result<()> {
        let _span = crate::profile::span("api.copy").with(|| source.to_string());
        match &self.provider {
            Provider::Local(local) => local.copy(source, destination),
            Provider::Remote(remote) => remote.copy(source, destination),
            Provider::Drive(_) => anyhow::bail!(DRIVE_READ_ONLY),
            Provider::Bucket(bucket) => bucket.copy(source, destination),
        }
    }

    pub fn import_file(&self, source: &Path, parent: &str) -> Result<FileInfo> {
        let _span = crate::profile::span("api.import_file").with(|| source.display().to_string());
        match &self.provider {
            Provider::Local(local) => local.import_file(source, parent),
            Provider::Remote(remote) => remote.import_file(source, parent),
            Provider::Drive(drive) => drive.import_file(source, parent),
            Provider::Bucket(bucket) => bucket.import_file(source, parent),
        }
    }

    /// Whether a tile can ask this provider for a thumbnail of `item`.
    pub fn has_thumbnail(&self, item: &FileInfo) -> bool {
        if item.is_dir || !self.capabilities().thumbnails {
            return false;
        }
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => crate::workspace::thumbnails::has_inline_thumbnail(&item.name),
            Provider::Drive(drive) => drive.has_thumbnail(&item.path),
        }
    }

    /// Modification time and size that identify `item`'s current preview.
    pub fn preview_stamp(&self, item: &FileInfo) -> (Option<i64>, u64) {
        match &self.provider {
            Provider::Local(_) | Provider::Remote(_) | Provider::Bucket(_) => (item.mod_time, item.size),
            Provider::Drive(drive) => drive.preview_stamp(item),
        }
    }

    pub fn thumbnail(&self, path: &str, width: u32, height: u32) -> Result<Vec<u8>> {
        let _span = crate::profile::span("api.thumbnail").with(|| path.to_string());
        match &self.provider {
            Provider::Local(local) => {
                let path = local.local_path(path)?;
                boxbox_thumbnail::thumbnail_path(&path, width, height)
                    .map_err(anyhow::Error::new)
            }
            Provider::Remote(remote) => remote.thumbnail(path, width, height),
            Provider::Drive(drive) => drive.thumbnail(path, width.max(height)),
            Provider::Bucket(_) => anyhow::bail!(BUCKET_CANNOT),
        }
    }

    pub fn list_shares(&self) -> Result<Vec<ShareSummary>> {
        let _span = crate::profile::span("api.list_shares");
        match &self.provider {
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => {
                anyhow::bail!("Public sharing requires a BoxBox server")
            }
            Provider::Remote(remote) => remote.list_shares(),
        }
    }

    pub fn create_share(
        &self,
        path: &str,
        permissions: SharePermissions,
        expires_in_seconds: Option<i64>,
    ) -> Result<ShareSummary> {
        let _span = crate::profile::span("api.create_share").with(|| path.to_string());
        match &self.provider {
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => {
                anyhow::bail!("Public sharing requires a BoxBox server")
            }
            Provider::Remote(remote) => {
                remote.create_share(path, permissions, expires_in_seconds)
            }
        }
    }

    pub fn update_share(
        &self,
        id: &str,
        permissions: SharePermissions,
        max_upload_bytes: Option<i64>,
    ) -> Result<ShareSummary> {
        let _span = crate::profile::span("api.update_share").with(|| id.to_string());
        match &self.provider {
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => {
                anyhow::bail!("Public sharing requires a BoxBox server")
            }
            Provider::Remote(remote) => remote.update_share(id, permissions, max_upload_bytes),
        }
    }

    pub fn revoke_share(&self, id: &str) -> Result<()> {
        let _span = crate::profile::span("api.revoke_share").with(|| id.to_string());
        match &self.provider {
            Provider::Local(_) | Provider::Drive(_) | Provider::Bucket(_) => {
                anyhow::bail!("Public sharing requires a BoxBox server")
            }
            Provider::Remote(remote) => remote.revoke_share(id),
        }
    }
}

/// `parseDirectory`: entries carry only names under the shared parent path, so a name that
/// could escape or nest under that path is rejected.
fn parse_directory(listing: FileList) -> Result<Vec<FileInfo>> {
    anyhow::ensure!(!listing.path.is_empty(), "invalid directory path");
    listing
        .items
        .into_iter()
        .map(|item| {
            let valid =
                !matches!(item.name.as_str(), "" | "." | "..") && !item.name.contains(['/', '\0']);
            anyhow::ensure!(valid, "invalid directory entry {:?}", item.name);
            Ok(FileInfo {
                path: format!("{}/{}", listing.path, item.name),
                ..item
            })
        })
        .collect()
}

/// Unlike a listing, search entries arrive with their own path, which must stay below the
/// folder that was searched.
fn parse_search(response: SearchResponse, path: &str, query: &str) -> Result<Vec<FileInfo>> {
    anyhow::ensure!(
        response.path == path && response.query == query,
        "search response does not match the request"
    );
    anyhow::ensure!(
        response.count == response.results.len(),
        "invalid search response"
    );
    let prefix = format!("{}/", path.trim_end_matches('/'));
    response
        .results
        .into_iter()
        .map(|item| {
            let name_valid =
                !matches!(item.name.as_str(), "" | "." | "..") && !item.name.contains(['/', '\0']);
            let path_valid = item.path.starts_with(&prefix)
                && item.path.ends_with(&format!("/{}", item.name))
                && !item.path.split('/').any(|segment| segment == "..");
            anyhow::ensure!(
                name_valid && path_valid,
                "invalid search result {:?}",
                item.path
            );
            Ok(item)
        })
        .collect()
}

/// The server refused this computer's credential: it expired, was revoked, or
/// was never given. Pairing again fixes it.
#[derive(Debug)]
pub struct Unauthorized(pub String);

impl std::fmt::Display for Unauthorized {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Unauthorized {}

fn server_message(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct ErrorBody {
        error: String,
    }
    serde_json::from_str::<ErrorBody>(body)
        .ok()
        .map(|body| body.error)
}

/// `encodeRoutePath`: each segment percent-encoded like `encodeURIComponent`.
fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

/// `encodeURIComponent`, which also serves query-string values.
fn encode_component(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> FileInfo {
        FileInfo {
            name: name.into(),
            path: String::new(),
            size: 12,
            is_dir: false,
            hidden: Hidden::No,
            mod_time: None,
        }
    }

    #[test]
    fn joins_entry_paths_under_the_listing() {
        let items = parse_directory(FileList {
            path: "media/My Photos".into(),
            items: vec![entry("été #1.txt")],
        })
        .unwrap();
        assert_eq!(items[0].path, "media/My Photos/été #1.txt");
    }

    #[test]
    fn reads_the_servers_modified_time() {
        let item: FileInfo = serde_json::from_str(r#"{"name":"a","size":1,"isDir":false,"modTime":"2024-11-05T10:20:30.5+01:00"}"#).unwrap();
        assert_eq!(item.mod_time, Some(1_730_798_430_500));
        let item: FileInfo = serde_json::from_str(r#"{"name":"a","size":1,"isDir":false,"modTime":""}"#).unwrap();
        assert_eq!(item.mod_time, None);
        let item: FileInfo = serde_json::from_str(r#"{"name":"a","size":1,"isDir":false}"#).unwrap();
        assert_eq!(item.mod_time, None);
        assert_eq!(mod_time(std::time::UNIX_EPOCH - std::time::Duration::from_millis(5)), Some(-5));
    }

    #[test]
    fn a_servers_hidden_flag_is_a_mark_unhide_takes_back() {
        let listed: FileInfo = serde_json::from_str(r#"{"name":"a","size":1,"isDir":false,"hidden":true}"#).unwrap();
        let plain: FileInfo = serde_json::from_str(r#"{"name":"b","size":1,"isDir":false}"#).unwrap();
        let inside: FileInfo = serde_json::from_str(r#"{"name":"c","size":1,"isDir":false,"hidden":true,"insideHidden":true}"#).unwrap();
        assert_eq!((listed.hidden, plain.hidden, inside.hidden), (Hidden::Marked, Hidden::No, Hidden::Inside));
        assert!(inside.is_hidden() && !inside.can_unhide());
        let item = |name: &str, hidden| FileInfo { path: format!("home/{name}"), hidden, ..entry(name) };
        let (shown, marked, dotted, system) = (item("a", Hidden::No), item("b", Hidden::Marked), item(".c", Hidden::Marked), item("d", Hidden::System));
        assert_eq!(HiddenChange::of(&[shown.clone(), marked.clone()]), HiddenChange::Hide(vec!["home/a".into()]));
        // A dot name and a system file stay hidden whatever Unhide does, so it leaves them alone.
        assert_eq!(HiddenChange::of(&[marked, dotted.clone(), system.clone()]), HiddenChange::Unhide(vec!["home/b".into()]));
        assert_eq!(HiddenChange::of(&[dotted, system]), HiddenChange::Unhide(Vec::new()));
    }

    #[test]
    fn rejects_unsafe_entry_names() {
        for name in ["", ".", "..", "nested/file", "bad\0name"] {
            assert!(
                parse_directory(FileList {
                    path: "media".into(),
                    items: vec![entry(name)]
                })
                .is_err(),
                "{name:?}"
            );
        }
        assert!(parse_directory(FileList {
            path: String::new(),
            items: vec![]
        })
        .is_err());
    }

    #[test]
    fn encodes_each_segment_like_encode_uri_component() {
        assert_eq!(
            encode_path("media/My Photos/été #1?.txt"),
            "media/My%20Photos/%C3%A9t%C3%A9%20%231%3F.txt"
        );
        assert_eq!(encode_path("a/(b)!~*'"), "a/(b)!~*'");
    }

    fn found(path: &str, name: &str) -> FileInfo {
        FileInfo {
            path: path.into(),
            ..entry(name)
        }
    }

    fn response(results: Vec<FileInfo>) -> SearchResponse {
        SearchResponse {
            path: "media".into(),
            query: "cat".into(),
            count: results.len(),
            results,
        }
    }

    #[test]
    fn parses_the_search_contract() {
        let body = r#"{"path":"media","query":"cat","count":1,"results":[
            {"name":"cat.png","path":"media/pets/cat.png","size":5,"isDir":false,
             "modTime":"2026-01-01T00:00:00Z","permissions":"-rw-r--r--","mimeType":"image/png"}]}"#;
        let parsed: SearchResponse = serde_json::from_str(body).unwrap();
        let items = parse_search(parsed, "media", "cat").unwrap();
        assert_eq!(items[0].path, "media/pets/cat.png");
        assert_eq!(items[0].size, 5);
    }

    #[test]
    fn keeps_results_below_the_searched_folder() {
        let ok = response(vec![found("media/a/cat.txt", "cat.txt")]);
        assert_eq!(parse_search(ok, "media", "cat").unwrap().len(), 1);

        for (path, name) in [
            ("", "cat.txt"),
            ("other/cat.txt", "cat.txt"),
            ("media-x/cat.txt", "cat.txt"),
            ("media/../cat.txt", "cat.txt"),
            ("media/dog.txt", "cat.txt"),
            ("media/cat.txt", "../cat.txt"),
            ("media/a/b", "a/b"),
        ] {
            let bad = response(vec![found(path, name)]);
            assert!(parse_search(bad, "media", "cat").is_err(), "{path} {name}");
        }
    }

    #[test]
    fn rejects_a_response_for_another_request() {
        let ok = || response(vec![found("media/cat", "cat")]);
        assert!(parse_search(ok(), "media", "dog").is_err());
        assert!(parse_search(ok(), "music", "cat").is_err());
        let mut miscounted = ok();
        miscounted.count = 2;
        assert!(parse_search(miscounted, "media", "cat").is_err());
    }

    struct NoEngine;

    impl DriveEngine for NoEngine {
        fn list(&self, _: &str) -> Result<Vec<drive::DriveFile>> {
            anyhow::bail!("offline")
        }
        fn shared_with_me(&self) -> Result<Vec<drive::DriveFile>> {
            anyhow::bail!("offline")
        }
        fn search(&self, _: &drive::search::Query, _: Option<&str>) -> Result<drive::search::Page> {
            anyhow::bail!("offline")
        }
        fn get(&self, _: &str) -> Result<drive::DriveFile> {
            anyhow::bail!("offline")
        }
        fn quota(&self) -> Result<drive::Quota> {
            anyhow::bail!("offline")
        }
        fn open(&self, _: &str, _: Option<&str>, _: &std::path::Path) -> Result<drive::Bytes> {
            anyhow::bail!("offline")
        }
        fn thumbnail(&self, _: &str, _: u32) -> Result<Vec<u8>> {
            anyhow::bail!("offline")
        }
        fn offers(&self) -> drive::Offers {
            drive::Offers { thumbnails: true, search: true, upload: Upload::No }
        }
    }

    fn google(connection: &str) -> Api {
        Api::google_drive(connection.into(), format!("{connection}@example.com"), Box::new(NoEngine))
    }

    #[test]
    fn providers_compare_by_identity() {
        let local = Api::local_with_root(std::env::temp_dir()).unwrap();
        let (first, second) = (google("a"), google("b"));
        assert_eq!(first.identity(), google("a").identity(), "one account is one provider");
        assert_ne!(first.identity(), second.identity(), "two accounts are two providers");
        assert_ne!(first.identity(), local.identity(), "Google Drive is not this computer");
        assert_eq!(first.server_url(), None);
        assert_eq!(Api::new("http://nas:8080/", None).identity(), ProviderId::Server { url: "http://nas:8080".into() });
        assert_eq!(local.identity().scoped("home/a"), "home/a");
        assert_eq!(Api::new("http://nas:8080", None).identity().scoped("media"), "http://nas:8080 media");
        assert_eq!(first.identity().scoped("my-drive"), "google-drive:a my-drive");
    }

    #[test]
    fn capabilities_follow_the_provider() {
        let local = Api::local_with_root(std::env::temp_dir()).unwrap().capabilities();
        assert!(local.writable && local.trash && local.download && !local.shares);
        let server = Api::new("http://nas:8080", None).capabilities();
        assert!(server.writable && server.trash && server.shares && server.download);
        assert_eq!((local.upload, local.replace, server.upload, server.replace), (Upload::Yes, Replace::Delete, Upload::Yes, Replace::Delete));
        // An engine that cannot ask for more, as an rclone remote, stays read-only.
        let drive = google("a").capabilities();
        assert!(!drive.writable && !drive.trash && !drive.shares, "nothing there changes");
        assert!(drive.download && drive.thumbnails && !drive.unique_names, "files are looked at and copied out");
        assert_eq!((drive.upload, drive.replace, drive.takes_copies()), (Upload::No, Replace::NewVersion, false));
        assert!(drive.search && drive.filters, "Drive's own search");
        assert!(!local.filters && !server.filters, "a search by name");
        assert!(local.unique_names && server.unique_names);
        assert!(google("a").create_directory("my-drive", "x").is_err());
    }

    #[test]
    fn a_result_location_names_the_folders_on_the_way() {
        let local = Api::local_with_root(std::env::temp_dir()).unwrap();
        assert_eq!(local.result_location("home/docs", "home/docs/tax/2024/a.txt"), "tax/2024");
        assert_eq!(local.result_location("home/docs", "home/docs/a.txt"), "");
        let drive = google("a");
        // Unlisted IDs show as they are; a listing would have named them.
        assert_eq!(drive.result_location("my-drive/d1", "my-drive/d1/d2/f"), "d2");
        assert_eq!(drive.result_location("my-drive/d1", "my-drive/d1/f"), "");
        assert_eq!(drive.result_location("my-drive/d1", "my-drive/d10/f"), "My Drive/d10", "d10 is not below d1");
        assert_eq!(drive.result_location("my-drive/d1", "shared-with-me/s1/f"), "Shared with me/s1");
    }

    #[test]
    fn query_values_escape_separators() {
        assert_eq!(encode_component("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }
}
