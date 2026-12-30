//! A Google Drive remote of rclone's as a Drive engine, by Drive ID:
//! folders are listed with `<remote>,root_folder_id=<id>:`, files are
//! copied by ID with `backend/command copyid` into a private folder beside
//! where they are going, followed as rclone writes them and then moved into
//! place, and Google's documents are converted through
//! `export_formats`. rclone has no call that reads one item by ID, so an
//! item is known from the listing it came in. It gives no thumbnails and no
//! web links, and its `query` reads every page of results before it answers
//! and searches past the remote's root, so none of these is offered.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use super::detect::Remote;
use super::rcd::{Rcd, Refusal, Start};
use super::{Locked, NotInRclone, Removed};
use crate::api::drive::search::{Page, Query};
use crate::api::drive::{Bytes, DriveEngine, DriveFile, Filling, Gone, Offers, Quota, Shortcut, FOLDER, SHORTCUT};
use crate::api::{Unavailable, Upload, WebOnly};
use crate::transfer::TempDir;

/// The provider's name for the top of a drive, as Drive's own `root` is.
const TOP: &str = "root";
/// What rclone lists a shortcut whose target is gone as.
const DANGLING: &str = "application/vnd.google-apps.shortcut.dangling";
/// How often a download that has caught up with rclone asks how it goes.
const POLL: Duration = Duration::from_millis(25);

pub(crate) struct RcloneEngine {
    rcd: Arc<Rcd>,
    remote: Remote,
    /// Set when the location is removed from BoxBox; nothing is sent after it.
    removed: Arc<AtomicBool>,
    /// What listings said of each item, a shortcut's target among them, by ID.
    seen: Mutex<HashMap<String, DriveFile>>,
}

impl RcloneEngine {
    pub(crate) fn new(rcd: Arc<Rcd>, remote: Remote, removed: Arc<AtomicBool>) -> Self {
        Self { rcd, remote, removed, seen: Mutex::default() }
    }

    /// The remote opened at `folder`, with `options` after it. Its root is
    /// always given, so rclone never has to look it up.
    fn fs(&self, folder: &str, options: &str) -> String {
        let folder = if folder == TOP { &self.remote.top } else { folder };
        format!("{},root_folder_id={folder}{options}:", self.remote.name)
    }

    fn call<T: serde::de::DeserializeOwned>(&self, path: &str, input: &Value) -> Result<T> {
        self.call_started(path, input).map(|(answer, _)| answer)
    }

    fn call_started<T: serde::de::DeserializeOwned>(&self, path: &str, input: &Value) -> Result<(T, Start)> {
        if self.removed.load(Ordering::Relaxed) {
            return Err(Removed.into());
        }
        self.rcd.call_started(path, input).map_err(|error| {
            if self.removed.load(Ordering::Relaxed) {
                Removed.into()
            } else {
                failure(error)
            }
        })
    }

    fn seen(&self) -> MutexGuard<'_, HashMap<String, DriveFile>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DriveEngine for RcloneEngine {
    fn list(&self, folder: &str) -> Result<Vec<DriveFile>> {
        #[derive(Deserialize)]
        struct Listing {
            list: Vec<Listed>,
        }
        // Google's own types under their own type and name, Forms included, as Drive's API lists them.
        let listing: Listing = self.call("operations/list", &json!({ "fs": self.fs(folder, ",show_all_gdocs=true"), "remote": "" }))?;
        let mut seen = self.seen();
        let mut files = Vec::with_capacity(listing.list.len());
        for listed in listing.list {
            let (file, target) = listed.into_files(folder);
            // What a target's own folder said of its name wins over what a shortcut says,
            // while later listings refresh its size, timestamp and type.
            if let Some(mut target) = target {
                match seen.get_mut(&target.id) {
                    Some(held) => {
                        target.name = held.name.clone();
                        *held = target;
                    }
                    None => {
                        seen.insert(target.id.clone(), target);
                    }
                }
            }
            seen.insert(file.id.clone(), file.clone());
            files.push(file);
        }
        Ok(files)
    }

    fn shared_with_me(&self) -> Result<Vec<DriveFile>> {
        anyhow::bail!("BoxBox does not list Shared with me through rclone")
    }

    /// Not offered: rclone's `query` reads every page of results before it
    /// answers, and searches past the remote's root.
    fn search(&self, _: &Query, _: Option<&str>) -> Result<Page> {
        anyhow::bail!("BoxBox does not search Google Drive through rclone")
    }

    fn get(&self, id: &str) -> Result<DriveFile> {
        if self.removed.load(Ordering::Relaxed) {
            return Err(Removed.into());
        }
        self.seen().get(id).cloned().ok_or_else(|| anyhow!("rclone reaches a Google Drive item only through its folder, which BoxBox has not listed"))
    }

    fn quota(&self) -> Result<Quota> {
        #[derive(Deserialize)]
        struct About {
            #[serde(default)]
            total: Option<i64>,
            #[serde(default)]
            free: Option<i64>,
            #[serde(default)]
            used: Option<i64>,
            #[serde(default)]
            trashed: Option<i64>,
            #[serde(default)]
            other: Option<i64>,
        }
        let about: About = self.call("operations/about", &json!({ "fs": self.fs(TOP, "") }))?;
        let known = |value: Option<i64>| value.and_then(|value| u64::try_from(value).ok());
        let limit = known(about.total);
        let usage = match (limit, known(about.free)) {
            (Some(total), Some(free)) => total.saturating_sub(free),
            _ => [about.used, about.trashed, about.other].into_iter().filter_map(known).sum(),
        };
        Ok(Quota { limit, usage })
    }

    /// rclone writes the file into a private folder inside `dir`, which it
    /// is then moved out of: the bytes are on disk once.
    fn open(&self, id: &str, export: Option<&str>, dir: &Path) -> Result<Bytes> {
        #[derive(Deserialize)]
        struct Started {
            jobid: u64,
        }
        let options = match export {
            None => String::new(),
            Some(mime_type) => format!(",export_formats={}", extension(mime_type).with_context(|| format!("rclone cannot convert to {mime_type}"))?),
        };
        let folder = crate::transfer::temp_dir_in(dir, ".boxbox-rclone")?;
        let path = folder.path().join("download");
        let destination = path.to_str().context("the staging folder’s path is not text")?.to_string();
        let (started, start): (Started, Start) = self.call_started(
            "backend/command",
            &json!({
                "command": "copyid",
                "fs": self.fs(TOP, &options),
                "arg": [id, destination],
                "_async": true,
                // Written in place from start to end, so its length says how far it has
                // come: no partial name to rename, and no ranges in parallel that leave holes.
                "_config": { "Inplace": true, "MultiThreadStreams": 0 },
            }),
        )?;
        let mut download = Download { rcd: self.rcd.clone(), removed: self.removed.clone(), start, job: started.jobid, path, _folder: folder, length: 0, done: false };
        // A refusal before the first byte, such as a file whose owner turned
        // off downloading, is returned as the refusal it is.
        download.first_bytes()?;
        Ok(Bytes::File(Box::new(download)))
    }

    fn thumbnail(&self, _: &str, _: u32) -> Result<Vec<u8>> {
        anyhow::bail!("rclone gives no thumbnails")
    }

    // Read-only: rclone's by-path writes would meet a same-named file
    // rather than keep both, and nothing here checks what arrived.
    fn offers(&self) -> Offers {
        Offers { thumbnails: false, search: false, upload: Upload::No }
    }
}

/// An item as `operations/list` gives it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    name: String,
    /// -1 for Google's own documents, whose size is known only once converted.
    #[serde(default)]
    size: i64,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    mod_time: Option<String>,
    #[serde(default)]
    is_dir: bool,
    #[serde(rename = "ID", default)]
    id: String,
}

impl Listed {
    /// The item, listed in `folder`, and for a shortcut its target. rclone
    /// lists a shortcut as its target under the shortcut's name, with the ID
    /// `<target>\t<shortcut>`, and one whose target is gone with its own ID
    /// and a type of its own. Until the target's own folder is listed, its
    /// type, not that name, says which extension its copy needs.
    fn into_files(self, folder: &str) -> (DriveFile, Option<DriveFile>) {
        let Listed { name, size, mime_type, mod_time, is_dir, id } = self;
        let modified = mod_time.as_deref().and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok()).map(|time| time.timestamp_millis());
        let mime_type = if is_dir { FOLDER.to_string() } else { mime_type };
        let size = u64::try_from(size).ok().filter(|_| !is_dir);
        let file = |id: &str, mime_type: &str, shortcut: Option<Shortcut>, parent: Option<String>| DriveFile {
            id: id.to_string(),
            name: name.clone(),
            mime_type: mime_type.to_string(),
            size,
            modified,
            web_view_link: None,
            thumbnail_link: None,
            owners: Vec::new(),
            can_download: true,
            shortcut,
            parent,
        };
        let parent = Some(folder.to_string());
        match id.split_once('\t') {
            Some((target, shortcut)) => {
                let to = Shortcut { target_id: target.to_string(), target_mime_type: Some(mime_type.clone()) };
                // Where the target itself is, rclone does not say.
                (file(shortcut, SHORTCUT, Some(to), parent), Some(file(target, &mime_type, None, None)))
            }
            None if mime_type == DANGLING => (file(&id, SHORTCUT, None, parent), None),
            None => (file(&id, &mime_type, None, parent), None),
        }
    }
}

/// The extension `export_formats` takes for a type a document converts to.
fn extension(mime_type: &str) -> Option<&'static str> {
    Some(match mime_type {
        "application/pdf" => "pdf",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "image/png" => "png",
        _ => return None,
    })
}

/// rclone's refusals that mean something here. It passes on Google's
/// reasons inside its own words, such as `googleapi: Error 404: File not
/// found: x., notFound`.
fn failure(error: anyhow::Error) -> anyhow::Error {
    let Some(refusal) = error.downcast_ref::<Refusal>() else { return error };
    let said = |words: &str| refusal.message.contains(words);
    if said("unable to decrypt configuration") {
        Locked.into()
    } else if said("didn't find section in config file") {
        NotInRclone.into()
    } else if said("exportSizeLimitExceeded") {
        Unavailable::WebOnly(WebOnly::TooLargeToExport).into()
    } else if said("cannotDownloadFile") || said("cannotExportFile") {
        Unavailable::WebOnly(WebOnly::DownloadOff).into()
    } else if said("notFound") {
        Gone(refusal.message.clone()).into()
    } else {
        error
    }
}

/// A file rclone is copying into a folder of its own, followed as it grows.
/// Dropped before the copy ends, it stops the copy; the folder goes with it.
struct Download {
    rcd: Arc<Rcd>,
    removed: Arc<AtomicBool>,
    /// The rclone that runs the copy, which ends with it.
    start: Start,
    job: u64,
    path: PathBuf,
    _folder: TempDir,
    /// How long the file was when last seen.
    length: u64,
    /// The copy has finished, so what is in the file is all there is.
    done: bool,
}

impl Download {
    /// Waits until rclone has written a byte or finished, and fails as the copy did.
    fn first_bytes(&mut self) -> Result<()> {
        loop {
            if let Some(stopped) = self.stopped() {
                return Err(stopped);
            }
            if self.done || std::fs::metadata(&self.path).is_ok_and(|metadata| metadata.len() > 0) {
                return Ok(());
            }
            self.ask()?;
            if !self.done {
                std::thread::sleep(POLL);
            }
        }
    }

    /// Why to stop: the location was removed, or the transfer cancelled.
    fn stopped(&self) -> Option<anyhow::Error> {
        if self.removed.load(Ordering::Relaxed) {
            return Some(Removed.into());
        }
        crate::progress::check().err()
    }

    /// How the copy goes; a failed one fails with rclone's reason.
    fn ask(&mut self) -> Result<()> {
        #[derive(Deserialize)]
        struct Status {
            finished: bool,
            success: bool,
            #[serde(default)]
            error: String,
        }
        let status: Status = self.rcd.call_on(self.start, "job/status", &json!({ "jobid": self.job }))?;
        self.done = status.finished;
        match status {
            Status { finished: true, success: false, error } => Err(failure(Refusal { message: error }.into())),
            _ => Ok(()),
        }
    }

    /// How much the file has grown past the longest it was seen. rclone may
    /// start a copy over, so the file is looked up by name each time.
    fn grown(&mut self) -> Result<u64> {
        let length = match std::fs::metadata(&self.path) {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error.into()),
        };
        let grown = length.saturating_sub(self.length);
        self.length = self.length.max(length);
        Ok(grown)
    }
}

impl Filling for Download {
    fn grow(&mut self) -> Result<u64> {
        loop {
            if let Some(stopped) = self.stopped() {
                return Err(stopped);
            }
            // Seen before asking, so what a finished copy wrote last is counted.
            let done = self.done;
            let grown = self.grown()?;
            if grown > 0 || done {
                return Ok(grown);
            }
            self.ask()?;
            if !self.done {
                std::thread::sleep(POLL);
            }
        }
    }

    fn keep(self: Box<Self>, target: &Path) -> Result<()> {
        anyhow::ensure!(self.done, "rclone has not finished the copy");
        // As private as a file BoxBox writes itself.
        #[cfg(unix)]
        std::fs::set_permissions(&self.path, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600))?;
        std::fs::rename(&self.path, target)?;
        Ok(())
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        // Never starts rclone: once the rclone that ran the copy has stopped, so has the copy.
        let _ = self.rcd.call_on::<Value>(self.start, "job/stop", &json!({ "jobid": self.job }));
        // Until rclone lets go of the file, so its folder can go too.
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.done && Instant::now() < deadline && self.ask().is_ok() {
            std::thread::sleep(POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::api::drive::files_test::Scratch;
    use crate::api::{Api, FileInfo, Form, Purpose};
    use crate::rclone::fake::{FakeRclone, SECOND_REPORT};

    fn personal() -> Remote {
        Remote { name: "Personal Drive".into(), top: "root".into() }
    }

    fn location(rclone: &FakeRclone, remote: Remote) -> (Api, Arc<AtomicBool>) {
        let removed = Arc::new(AtomicBool::new(false));
        let engine = RcloneEngine::new(Arc::new(rclone.rcd()), remote.clone(), removed.clone());
        (Api::rclone_drive("rclone-1".into(), remote.name, Box::new(engine)), removed)
    }

    fn item(api: &Api, folder: &str, id: &str) -> FileInfo {
        api.list(folder).unwrap().into_iter().find(|item| item.path.ends_with(&format!("/{id}"))).unwrap_or_else(|| panic!("{id} is listed"))
    }

    /// Downloads `item` for `purpose` under its representation's name, as the callers do.
    fn fetch(api: &Api, item: &FileInfo, purpose: Purpose, dir: &std::path::Path) -> Result<PathBuf> {
        let named = FileInfo { name: api.representation(item, purpose).name, ..item.clone() };
        api.download_at_most(&named, purpose, dir, None)
    }

    fn inputs(rclone: &FakeRclone, path: &str) -> Vec<Value> {
        rclone.calls().into_iter().filter(|call| call.path == path).map(|call| call.input).collect()
    }

    #[test]
    fn folders_list_by_id_and_two_files_with_one_name_stay_two() {
        let rclone = FakeRclone::new();
        let (api, _) = location(&rclone, personal());
        let items = api.list("my-drive").unwrap();
        let named: Vec<(&str, &str, bool)> = items.iter().map(|item| (item.name.as_str(), item.path.as_str(), item.is_dir)).collect();
        assert_eq!(
            named,
            [
                ("Docs", "my-drive/fDocs", true),
                ("Docs link", "my-drive/sFolder1", true),
                ("Plan", "my-drive/gDoc1", false),
                ("Survey", "my-drive/gForm1", false),
                ("gone link", "my-drive/sGone1", false),
                ("report link", "my-drive/sFile1", false),
                ("report.txt", "my-drive/dupA", false),
                ("report.txt", "my-drive/dupB", false),
            ]
        );
        assert!(api.twin("my-drive/dupA").is_some() && api.twin("my-drive/dupB").is_some(), "same-named items are told apart");
        assert_eq!(api.label("my-drive").as_deref(), Some("Personal Drive"), "the top is named after the remote");
        assert_eq!(api.display_path("my-drive/fDocs"), "Personal Drive/Docs");
        // The top by the remote's root, Google's documents as themselves.
        assert_eq!(inputs(&rclone, "operations/list"), [json!({"fs": "Personal Drive,root_folder_id=root,show_all_gdocs=true:", "remote": ""})]);

        // A folder opens by its ID, and a folder shortcut by its target's.
        assert_eq!(api.list("my-drive/fDocs").unwrap().len(), 2);
        assert_eq!(api.list("my-drive/sFolder1").unwrap().iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["deep", "inner.txt"]);
        let folders: Vec<String> = inputs(&rclone, "operations/list").iter().map(|input| input["fs"].as_str().unwrap().to_string()).collect();
        assert_eq!(folders[1..], ["Personal Drive,root_folder_id=fDocs,show_all_gdocs=true:", "Personal Drive,root_folder_id=fDocs,show_all_gdocs=true:"]);
        let shortcut = api.shortcut("my-drive/sFolder1").expect("a shortcut");
        assert!(shortcut.folder);
    }

    #[test]
    fn a_shared_drive_or_a_scoped_remote_opens_at_its_own_root() {
        let rclone = FakeRclone::new();
        let (api, _) = location(&rclone, Remote { name: "work".into(), top: "0ABCteam".into() });
        assert_eq!(api.list("my-drive").unwrap()[0].name, "team.txt");
        assert_eq!(inputs(&rclone, "operations/list")[0]["fs"], "work,root_folder_id=0ABCteam,show_all_gdocs=true:");
    }

    #[test]
    fn the_second_of_two_same_named_files_downloads_its_own_bytes_by_id() {
        let rclone = FakeRclone::new();
        let (api, _) = location(&rclone, personal());
        let second = item(&api, "my-drive", "dupB");
        let dir = Scratch::new();
        let path = fetch(&api, &second, Purpose::Copy, &dir.0).unwrap();
        assert_eq!((path.file_name().unwrap().to_str().unwrap(), std::fs::read(&path).unwrap()), ("report.txt", SECOND_REPORT.to_vec()));
        let copied = inputs(&rclone, "backend/command");
        assert_eq!(copied.len(), 1);
        assert_eq!((copied[0]["command"].as_str(), copied[0]["arg"][0].as_str(), copied[0]["fs"].as_str()), (Some("copyid"), Some("dupB"), Some("Personal Drive,root_folder_id=root:")));
        assert_eq!(copied[0]["_config"], json!({"Inplace": true, "MultiThreadStreams": 0}));
        assert_eq!(copied[0]["_async"], true);
        // rclone wrote into a private folder beside the copy, which is gone now.
        let staged = std::path::Path::new(copied[0]["arg"][1].as_str().unwrap());
        assert_eq!(staged.parent().unwrap().parent(), Some(dir.0.as_path()), "{}", staged.display());
        assert!(!staged.parent().unwrap().exists(), "{}", staged.display());
        assert_eq!(dir.entries(), ["report.txt"]);
        // The copy is the file rclone wrote, moved into place: its bytes were on disk once.
        #[cfg(unix)]
        assert_eq!(rclone.written(), [std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap())]);

        // A shortcut to it copies its target, by the target's ID.
        let shortcut = item(&api, "my-drive", "sFile1");
        assert_eq!(shortcut.name, "report link", "shown under its own name");
        // Copied as Drive's own engine names it: with its target's extension, from the shared representation.
        assert_eq!(api.representation(&shortcut, Purpose::Copy).name, "report link.txt");
        let path = fetch(&api, &shortcut, Purpose::Copy, &dir.0).unwrap();
        assert_eq!((path.file_name().unwrap().to_str().unwrap(), std::fs::read(&path).unwrap()), ("report link.txt", SECOND_REPORT.to_vec()));
        assert_eq!(inputs(&rclone, "backend/command")[1]["arg"][0], "dupB");
    }

    #[test]
    fn a_shortcut_to_a_file_in_a_folder_never_listed_takes_its_targets_extension() {
        let rclone = FakeRclone::new();
        // `Paper` leads to paper.pdf in a folder BoxBox has not listed; rclone lists it under the shortcut's name.
        rclone.set_folder("root", json!([{"Path": "Paper", "Name": "Paper", "Size": 5, "MimeType": "application/pdf", "ModTime": "2026-01-02T03:04:05.000Z", "IsDir": false, "ID": "pdf1\tsPaper"}]));
        rclone.set_file("pdf1", b"%PDF-");
        let (api, _) = location(&rclone, personal());
        let shortcut = item(&api, "my-drive", "sPaper");
        assert_eq!(shortcut.name, "Paper", "shown under its own name");
        let dir = Scratch::new();
        for purpose in [Purpose::Copy, Purpose::Preview] {
            assert_eq!(api.representation(&shortcut, purpose).name, "Paper.pdf");
        }
        // As the callers do: the target, looked up by ID, then the representation.
        let resolved = api.resolve(&shortcut).unwrap();
        let path = fetch(&api, &resolved, Purpose::Copy, &dir.0).unwrap();
        assert_eq!((path.file_name().unwrap().to_str().unwrap(), std::fs::read(&path).unwrap()), ("Paper.pdf", b"%PDF-".to_vec()));
        assert_eq!(inputs(&rclone, "backend/command")[0]["arg"][0], "pdf1");

        // Once its own folder is listed, its own name stays, whatever a shortcut lists it as.
        rclone.set_folder("fDocs", json!([{"Path": "paper.pdf", "Name": "paper.pdf", "Size": 5, "MimeType": "application/pdf", "ModTime": "2026-01-02T03:04:05.000Z", "IsDir": false, "ID": "pdf1"}]));
        let engine = RcloneEngine::new(Arc::new(rclone.rcd()), personal(), Arc::new(AtomicBool::new(false)));
        engine.list("fDocs").unwrap();
        engine.list("root").unwrap();
        assert_eq!(engine.get("pdf1").unwrap().name, "paper.pdf");
    }

    #[test]
    fn a_doc_converts_through_export_formats_and_a_form_is_never_fetched() {
        let rclone = FakeRclone::new();
        let (api, _) = location(&rclone, personal());
        let plan = item(&api, "my-drive", "gDoc1");
        let dir = Scratch::new();
        let copy = fetch(&api, &plan, Purpose::Copy, &dir.0).unwrap();
        assert_eq!((copy.file_name().unwrap().to_str().unwrap(), std::fs::read(&copy).unwrap()), ("Plan.docx", b"PK fake docx of Plan".to_vec()));
        let preview = fetch(&api, &plan, Purpose::Preview, &dir.0).unwrap();
        assert_eq!((preview.file_name().unwrap().to_str().unwrap(), std::fs::read(&preview).unwrap()), ("Plan.pdf", b"%PDF-1.4 fake pdf of Plan".to_vec()));
        let formats: Vec<String> = inputs(&rclone, "backend/command").iter().map(|input| input["fs"].as_str().unwrap().to_string()).collect();
        assert_eq!(formats, ["Personal Drive,root_folder_id=root,export_formats=docx:", "Personal Drive,root_folder_id=root,export_formats=pdf:"]);

        let survey = item(&api, "my-drive", "gForm1");
        assert_eq!(api.representation(&survey, Purpose::Copy).form, Form::WebOnly(WebOnly::NoFileForm));
        assert!(fetch(&api, &survey, Purpose::Copy, &dir.0).is_err());
        let gone = item(&api, "my-drive", "sGone1");
        let error = fetch(&api, &gone, Purpose::Copy, &dir.0).unwrap_err();
        assert_eq!(crate::api::unavailable(&error), Some(Unavailable::BrokenShortcut), "{error:#}");
        assert_eq!(inputs(&rclone, "backend/command").len(), 2, "neither was asked for");
        assert_eq!(api.web_link("my-drive/gForm1"), None, "rclone gives no web links");
    }

    #[test]
    fn a_file_google_no_longer_has_is_gone() {
        let rclone = FakeRclone::new();
        let removed = Arc::new(AtomicBool::new(false));
        let engine = RcloneEngine::new(Arc::new(rclone.rcd()), personal(), removed);
        let dir = Scratch::new();
        let error = engine.open("deleted1", None, &dir.0).err().expect("a refusal");
        assert!(error.downcast_ref::<Gone>().is_some(), "{error:#}");
        assert!(dir.entries().is_empty(), "{:?}", dir.entries());
    }

    #[test]
    fn removing_the_location_stops_a_download_and_sends_nothing_more() {
        let rclone = FakeRclone::new();
        rclone.set_chunk_pause(Duration::from_millis(300));
        let (api, removed) = location(&rclone, personal());
        let second = item(&api, "my-drive", "dupB");
        let dir = Scratch::new();
        let downloading = {
            let (api, dir) = (Arc::new(api), dir.0.clone());
            let shared = api.clone();
            (std::thread::spawn(move || fetch(&shared, &second, Purpose::Copy, &dir)), api)
        };
        // The first chunk has landed.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !rclone.calls().iter().any(|call| call.path == "job/status") {
            assert!(Instant::now() < deadline, "the download started");
            std::thread::sleep(Duration::from_millis(5));
        }
        removed.store(true, Ordering::Relaxed);
        let error = downloading.0.join().unwrap().unwrap_err();
        assert!(crate::api::stopped(&error), "{error:#}");
        assert!(dir.entries().is_empty(), "no partial file is left: {:?}", dir.entries());
        assert_eq!(rclone.jobs_stopped(), [true], "rclone was told to stop");
        let before = rclone.calls().len();
        assert!(downloading.1.list("my-drive").unwrap_err().downcast_ref::<Removed>().is_some());
        assert_eq!(rclone.calls().len(), before, "nothing more was sent");
    }

    /// Starts copying the second report slowly, and waits for its first chunk.
    fn copying(rclone: &FakeRclone, rcd: &Arc<Rcd>, removed: &Arc<AtomicBool>, dir: &Scratch) -> std::thread::JoinHandle<Result<PathBuf>> {
        rclone.set_chunk_pause(Duration::from_millis(300));
        let api = Api::rclone_drive("rclone-1".into(), "Personal Drive".into(), Box::new(RcloneEngine::new(rcd.clone(), personal(), removed.clone())));
        let second = item(&api, "my-drive", "dupB");
        let dir = dir.0.clone();
        let downloading = std::thread::spawn(move || fetch(&api, &second, Purpose::Copy, &dir));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !rclone.calls().iter().any(|call| call.path == "job/status") {
            assert!(Instant::now() < deadline, "the download started");
            std::thread::sleep(Duration::from_millis(5));
        }
        downloading
    }

    #[test]
    fn removing_the_last_location_while_it_downloads_starts_no_rclone_to_stop_it() {
        let rclone = FakeRclone::new();
        let (rcd, removed, dir) = (Arc::new(rclone.rcd()), Arc::new(AtomicBool::new(false)), Scratch::new());
        let downloading = copying(&rclone, &rcd, &removed, &dir);
        // BoxBox stops rclone, now unused, before the download sees its location went.
        rcd.stop();
        removed.store(true, Ordering::Relaxed);
        assert!(downloading.join().unwrap().is_err());
        rclone.wait_stopped();
        assert_eq!(rclone.launches(), 1, "nothing started rclone again to stop the copy");
        assert!(!rcd.running());
        assert!(dir.entries().is_empty(), "no partial file is left: {:?}", dir.entries());
    }

    #[test]
    fn a_download_ends_with_the_rclone_that_ran_it() {
        let rclone = FakeRclone::new();
        let (rcd, removed, dir) = (Arc::new(rclone.rcd()), Arc::new(AtomicBool::new(false)), Scratch::new());
        let downloading = copying(&rclone, &rcd, &removed, &dir);
        rclone.kill();
        let error = downloading.join().unwrap().unwrap_err();
        assert!(error.chain().any(|cause| cause.is::<crate::rclone::rcd::Ended>()), "{error:#}");
        assert!(dir.entries().is_empty(), "no partial file is left: {:?}", dir.entries());
        assert_eq!(rclone.launches(), 1, "the copy does not start rclone again");
    }

    #[test]
    fn a_listing_after_rclone_died_starts_it_again() {
        let rclone = FakeRclone::new();
        let (api, _) = location(&rclone, personal());
        api.list("my-drive").unwrap();
        rclone.kill();
        assert_eq!(api.list("my-drive").unwrap().len(), 8);
        assert_eq!(rclone.launches(), 2);
    }

    #[test]
    fn the_space_is_what_rclone_reports_and_nothing_else_is_offered() {
        let rclone = FakeRclone::new();
        let (api, _) = location(&rclone, personal());
        let drive = api.drives().unwrap().remove(0);
        assert_eq!((drive.total_bytes, drive.used_bytes, drive.display_name()), (15_000_000_000, 2_500_000, "Personal Drive"));
        let can = api.capabilities();
        assert!(can.download && !can.thumbnails && !can.search && !can.filters && !can.writable && !can.unique_names, "{can:?}");
        assert!(can.upload == crate::api::Upload::No && !can.takes_copies(), "nothing is copied in through rclone");
        assert!(drive.read_only);
        assert!(api.thumbnail("my-drive/dupB", 64, 64).is_err());
        assert_eq!(inputs(&rclone, "operations/about"), [json!({"fs": "Personal Drive,root_folder_id=root:"})]);
    }
}
