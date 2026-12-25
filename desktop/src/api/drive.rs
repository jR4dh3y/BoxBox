//! Google Drive as a read-only provider, by ID: `my-drive/<folderId>/…/<fileId>`,
//! so two files with one name are two paths. An engine does the talking
//! (`DriveEngine`; Drive's own API in `google::drive`). This side keeps the
//! paths, the names listings bring for this account, and what BoxBox shows.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;

use super::{DriveStats, FileInfo, Hidden, MountPoint, RootKind};

/// The one drive a Google account has here.
pub(crate) const MY_DRIVE: &str = "my-drive";
const MY_DRIVE_LABEL: &str = "My Drive";
/// Drive's own name for the top of My Drive.
const ROOT_ID: &str = "root";
const FOLDER: &str = "application/vnd.google-apps.folder";

/// What BoxBox asks of a Drive engine, by Drive ID.
pub(crate) trait DriveEngine: Send + Sync {
    /// Every item in the folder that is not in the trash, across all pages.
    fn list(&self, folder: &str) -> Result<Vec<DriveFile>>;
    fn get(&self, id: &str) -> Result<DriveFile>;
    fn quota(&self) -> Result<Quota>;
}

/// An item as an engine reports it, before BoxBox checks it.
pub(crate) struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<i64>,
    pub web_view_link: Option<String>,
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
    /// Always https.
    web_view_link: Option<String>,
    owners: Vec<String>,
    can_download: bool,
    shortcut: Option<Shortcut>,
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

    pub(super) fn list(&self, path: &str) -> Result<Vec<FileInfo>> {
        let folder = item_id(path)?;
        let listed = self.engine.list(folder)?;
        let mut items = Vec::with_capacity(listed.len());
        let mut known = Vec::with_capacity(listed.len());
        for file in listed {
            let (id, item, entry) = check(path, file)?;
            items.push(item);
            known.push((id, entry));
        }
        self.known().extend(known);
        Ok(items)
    }

    pub(super) fn stat(&self, path: &str) -> Result<FileInfo> {
        let Some((parent, _)) = path.rsplit_once('/') else { anyhow::bail!("{path} is a drive, not an entry") };
        let (id, item, entry) = check(parent, self.engine.get(item_id(path)?)?)?;
        self.known().insert(id, entry);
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
            let (id, _, entry) = check("", self.engine.get(id)?)?;
            let name = entry.name.clone();
            changed |= self.known().insert(id, entry).is_none_or(|known| known.name != name);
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
        facts
    }

    fn known_at(&self, path: &str) -> Option<Known> {
        let id = path.strip_prefix(MY_DRIVE)?.strip_prefix('/')?.rsplit('/').next()?;
        self.known().get(id).cloned()
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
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

/// An engine's item as BoxBox lists it under `parent`.
fn check(parent: &str, file: DriveFile) -> Result<(String, FileInfo, Known)> {
    anyhow::ensure!(valid_id(&file.id), "Google Drive sent an item with the ID {:?}", file.id);
    let name = display_name(&file.name);
    let item = FileInfo {
        name: name.clone(),
        path: format!("{parent}/{}", file.id),
        size: file.size.unwrap_or(0),
        is_dir: file.mime_type == FOLDER,
        hidden: Hidden::No,
        mod_time: file.modified,
    };
    let known = Known {
        name,
        web_view_link: file.web_view_link.filter(|link| link.starts_with("https://") && !link.chars().any(|letter| letter.is_control() || letter.is_whitespace())),
        owners: file.owners.iter().map(|owner| display_name(owner)).collect(),
        can_download: file.can_download,
        shortcut: file.shortcut.filter(|shortcut| valid_id(&shortcut.target_id)),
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
