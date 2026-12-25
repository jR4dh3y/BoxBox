//! Looking at and copying out Drive files against a fake Google: bytes by
//! ID, Google's documents converted, what opens only in Drive, shortcuts,
//! downloads that stop part way, and hostile names.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::tests::drive;
use super::*;
use crate::api::WebOnly;
use crate::google::fake::{Delivery, FakeServer, Reply, Request};
use crate::google::session::Session;
use crate::google::{Refused, SIGN_IN_AGAIN};

const DOC: &str = "application/vnd.google-apps.document";
const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

/// An item as Drive lists it, with `extra` JSON fields after the usual ones.
pub(crate) fn entry(id: &str, name: &str, mime_type: &str, extra: &str) -> String {
    let name = serde_json::to_string(name).unwrap();
    format!(
        r#"{{"id":"{id}","name":{name},"mimeType":"{mime_type}","modifiedTime":"2026-01-02T03:04:05Z","webViewLink":"https://drive.google.com/file/d/{id}/view","owners":[{{"displayName":"Ann"}}]{extra}}}"#
    )
}

pub(crate) fn listing(entries: &[String]) -> Reply {
    Reply::json(format!(r#"{{"files":[{}]}}"#, entries.join(",")))
}

fn not_found() -> Reply {
    Reply::status(404, r#"{"error":{"code":404,"message":"File not found: x.","errors":[{"reason":"notFound"}]}}"#)
}

/// A private folder that goes with the test.
pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("boxbox-drive-files-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The listed item at `path`.
fn listed(drive: &DriveApi, folder: &str, id: &str) -> FileInfo {
    drive.list(folder).unwrap().into_iter().find(|item| item.path.ends_with(&format!("/{id}"))).unwrap()
}

/// Downloads `item` for `purpose` under its representation's name, as the callers do.
fn fetch(drive: &DriveApi, item: &FileInfo, purpose: Purpose, dir: &Path, limit: Option<u64>) -> Result<PathBuf> {
    let named = FileInfo { name: drive.representation(item, purpose).name, ..item.clone() };
    drive.download(&named, purpose, dir, limit)
}

fn media(request: &Request) -> bool {
    request.query("alt").as_deref() == Some("media")
}

/// Waits for the first bytes of a download to land at `partial`.
fn arriving(partial: &Path) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !std::fs::metadata(partial).is_ok_and(|metadata| metadata.len() > 0) {
        assert!(std::time::Instant::now() < deadline, "the download started");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// A drive whose files come from `files` and whose sign-in renews at
/// `accounts`, so one answers while the other is busy. It holds `token`.
fn split(files: &FakeServer, accounts: &FakeServer) -> (Arc<Session>, Arc<DriveApi>) {
    let endpoints = crate::google::Endpoints { authorize: String::new(), token: format!("{}/token", accounts.url), revoke: String::new(), drive: format!("{}/drive/v3", files.url) };
    let access = crate::google::oauth::AccessToken { value: "token".into(), expires: std::time::Instant::now() + std::time::Duration::from_secs(3600) };
    let session = Arc::new(crate::google::session::signed_in(endpoints, "refresh", Some(access)));
    let drive = Arc::new(DriveApi::new("drive-1".into(), "ann@example.com".into(), Box::new(crate::google::drive::DriveV3::new(session.clone()))));
    (session, drive)
}

#[test]
fn two_files_with_one_name_each_download_their_own_bytes() {
    let (google, drive) = drive(|request| match request.path() {
        "/drive/v3/files" => listing(&[
            entry("first", "report.pdf", "application/pdf", r#","size":"5""#),
            entry("second", "report.pdf", "application/pdf", r#","size":"6""#),
        ]),
        "/drive/v3/files/first" if media(request) => Reply::bytes("application/pdf", &b"first"[..]),
        "/drive/v3/files/second" if media(request) => Reply::bytes("application/pdf", &b"second"[..]),
        _ => not_found(),
    });
    let second = listed(&drive, MY_DRIVE, "second");
    assert_eq!((second.name.as_str(), second.path.as_str()), ("report.pdf", "my-drive/second"));
    assert!(drive.twin("my-drive/first").is_some() && drive.twin("my-drive/second").is_some(), "each is marked as sharing its name");
    let dir = Scratch::new();
    let path = fetch(&drive, &second, Purpose::Copy, &dir.0, None).unwrap();
    assert_eq!((path.file_name().unwrap().to_str().unwrap(), std::fs::read(&path).unwrap()), ("report.pdf", b"second".to_vec()));
    google.with_requests(|requests| {
        let fetched: Vec<&str> = requests.iter().filter(|request| media(request)).map(|request| request.path()).collect();
        assert_eq!(fetched, ["/drive/v3/files/second"], "by ID, the second one");
        assert!(requests.iter().all(|request| request.header("authorization") == Some("Bearer token")));
    });
}

#[test]
fn docs_sheets_and_slides_convert_for_a_copy_and_for_a_preview() {
    let (google, drive) = drive(|request| match request.path() {
        "/drive/v3/files" => listing(&[
            entry("doc", "Report", DOC, ""),
            entry("sheet", "Report", "application/vnd.google-apps.spreadsheet", ""),
            entry("slides", "Report", "application/vnd.google-apps.presentation", ""),
        ]),
        path if path.ends_with("/export") => {
            let id = path.trim_start_matches("/drive/v3/files/").trim_end_matches("/export");
            Reply::bytes("application/octet-stream", format!("{id} as {}", request.query("mimeType").unwrap()).into_bytes())
        }
        _ => not_found(),
    });
    let cases = [
        ("doc", "Report.docx", DOCX),
        ("sheet", "Report.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        ("slides", "Report.pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
    ];
    for (id, name, mime_type) in cases {
        let item = listed(&drive, MY_DRIVE, id);
        let copy = drive.representation(&item, Purpose::Copy);
        assert_eq!((copy.name.as_str(), copy.mime_type.as_deref(), copy.form), (name, Some(mime_type), Form::Export));
        let dir = Scratch::new();
        let path = fetch(&drive, &item, Purpose::Copy, &dir.0, None).unwrap();
        assert_eq!(dir.entries(), [name]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{id} as {mime_type}"));
        let preview = fetch(&drive, &item, Purpose::Preview, &dir.0, None).unwrap();
        assert_eq!(preview.file_name().unwrap(), "Report.pdf");
        assert_eq!(std::fs::read_to_string(&preview).unwrap(), format!("{id} as application/pdf"));
    }
    assert_eq!(google.lines().iter().filter(|line| line.contains("/export?")).count(), 6);
}

#[test]
fn an_oversized_export_and_a_locked_file_open_in_google_drive() {
    let (google, drive) = drive(|request| match request.path() {
        "/drive/v3/files" => listing(&[
            entry("big", "Plan", DOC, ""),
            entry("locked", "paper.pdf", "application/pdf", r#","size":"4","capabilities":{"canDownload":false}"#),
            entry("survey", "Survey", "application/vnd.google-apps.form", ""),
        ]),
        "/drive/v3/files/big/export" => Reply::status(
            403,
            r#"{"error":{"code":403,"message":"This file is too large to be exported.","errors":[{"domain":"global","reason":"exportSizeLimitExceeded","message":"This file is too large to be exported."}]}}"#,
        ),
        _ => Reply::bytes("application/pdf", &b"bytes"[..]),
    });
    let dir = Scratch::new();
    let big = listed(&drive, MY_DRIVE, "big");
    assert_eq!(drive.representation(&big, Purpose::Preview).form, Form::Export, "Google says how large only when asked");
    let error = fetch(&drive, &big, Purpose::Preview, &dir.0, None).unwrap_err();
    assert_eq!(crate::api::unavailable(&error), Some(Unavailable::WebOnly(WebOnly::TooLargeToExport)), "{error:#}");
    assert!(dir.entries().is_empty(), "nothing is left behind");
    // From now on its preview opens in Google Drive without asking again. A
    // copy asks for its own type, which Google refuses too here.
    assert_eq!(drive.representation(&big, Purpose::Preview).form, Form::WebOnly(WebOnly::TooLargeToExport));
    assert_eq!(drive.representation(&big, Purpose::Copy).form, Form::Export);
    assert!(fetch(&drive, &big, Purpose::Copy, &dir.0, None).is_err());
    for purpose in [Purpose::Preview, Purpose::Copy] {
        assert_eq!(drive.representation(&big, purpose).form, Form::WebOnly(WebOnly::TooLargeToExport));
        assert!(fetch(&drive, &big, purpose, &dir.0, None).is_err());
    }
    assert_eq!(google.lines().iter().filter(|line| line.contains("/export?")).count(), 2);

    let locked = listed(&drive, MY_DRIVE, "locked");
    assert_eq!(drive.representation(&locked, Purpose::Copy).form, Form::WebOnly(WebOnly::DownloadOff));
    let error = fetch(&drive, &locked, Purpose::Copy, &dir.0, None).unwrap_err();
    assert_eq!(crate::api::unavailable(&error), Some(Unavailable::WebOnly(WebOnly::DownloadOff)));
    let survey = listed(&drive, MY_DRIVE, "survey");
    assert_eq!(drive.representation(&survey, Purpose::Preview).form, Form::WebOnly(WebOnly::NoFileForm));
    assert!(!google.lines().iter().any(|line| line.contains("alt=media")), "neither was fetched");
    for id in ["big", "locked", "survey"] {
        assert_eq!(drive.web_link(&format!("my-drive/{id}")), Some(format!("https://drive.google.com/file/d/{id}/view")), "each opens in Google Drive");
    }
}

#[test]
fn an_export_refusal_holds_for_its_type_until_the_document_changes() {
    let edited = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let changed = edited.clone();
    // As a PDF the Doc is past Google's limit; as a DOCX it is not.
    let (google, drive) = drive(move |request| {
        let doc = entry("big", "Plan", DOC, "");
        let doc = if changed.load(std::sync::atomic::Ordering::Relaxed) { doc.replace("2026-01-02T03:04:05Z", "2026-01-03T09:00:00Z") } else { doc };
        match (request.path(), request.query("mimeType").as_deref()) {
            ("/drive/v3/files", _) => listing(&[doc]),
            ("/drive/v3/files/big", _) => Reply::json(doc),
            ("/drive/v3/files/big/export", Some("application/pdf")) => Reply::status(
                403,
                r#"{"error":{"code":403,"message":"This file is too large to be exported.","errors":[{"domain":"global","reason":"exportSizeLimitExceeded","message":"This file is too large to be exported."}]}}"#,
            ),
            ("/drive/v3/files/big/export", Some(DOCX)) => Reply::bytes(DOCX, &b"docx"[..]),
            _ => not_found(),
        }
    });
    let dir = Scratch::new();
    let big = listed(&drive, MY_DRIVE, "big");
    assert!(fetch(&drive, &big, Purpose::Preview, &dir.0, None).is_err());
    // A refresh of the folder, and of the item itself, keeps what Google said.
    let big = listed(&drive, MY_DRIVE, "big");
    assert_eq!(drive.representation(&big, Purpose::Preview).form, Form::WebOnly(WebOnly::TooLargeToExport));
    drive.stat("my-drive/big").unwrap();
    assert_eq!(drive.representation(&big, Purpose::Preview).form, Form::WebOnly(WebOnly::TooLargeToExport));
    assert_eq!(google.lines().iter().filter(|line| line.contains("/export?")).count(), 1, "asked once");
    // The copy asks for its own type and gets it.
    assert_eq!(drive.representation(&big, Purpose::Copy).form, Form::Export);
    let copy = fetch(&drive, &big, Purpose::Copy, &dir.0, None).unwrap();
    assert_eq!((copy.file_name().unwrap().to_str().unwrap(), std::fs::read(&copy).unwrap()), ("Plan.docx", b"docx".to_vec()));
    // Edited since, it may be small enough now.
    edited.store(true, std::sync::atomic::Ordering::Relaxed);
    let big = listed(&drive, MY_DRIVE, "big");
    assert_eq!(drive.representation(&big, Purpose::Preview).form, Form::Export);
}

/// My Drive holding shortcuts to a folder, to a file shared by link, and to an item that is gone.
fn shortcuts() -> (crate::google::fake::FakeServer, DriveApi) {
    drive(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[
            entry("s-folder", "Projects", "application/vnd.google-apps.shortcut", r#","shortcutDetails":{"targetId":"docs","targetMimeType":"application/vnd.google-apps.folder"}"#),
            entry("s-file", "Paper", "application/vnd.google-apps.shortcut", r#","shortcutDetails":{"targetId":"paper","targetMimeType":"application/pdf","targetResourceKey":"key-1"}"#),
            entry("s-gone", "Old", "application/vnd.google-apps.shortcut", r#","shortcutDetails":{"targetId":"gone","targetMimeType":"application/vnd.google-apps.folder"}"#),
        ]),
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => listing(&[entry("notes", "notes.txt", "text/plain", r#","size":"5""#)]),
        ("/drive/v3/files/docs", _) => Reply::json(entry("docs", "Docs", FOLDER, "")),
        ("/drive/v3/files/paper", _) if media(request) => Reply::bytes("application/pdf", &b"paper"[..]),
        ("/drive/v3/files/paper", _) => Reply::json(entry("paper", "paper.pdf", "application/pdf", r#","size":"5""#)),
        _ => not_found(),
    })
}

#[test]
fn a_shortcut_stands_for_its_target() {
    let (google, drive) = shortcuts();
    let items = drive.list(MY_DRIVE).unwrap();
    assert_eq!(items.iter().map(|item| (item.name.as_str(), item.is_dir)).collect::<Vec<_>>(), [("Projects", true), ("Paper", false), ("Old", true)]);
    assert_eq!(drive.shortcut("my-drive/s-folder"), Some(ShortcutTo { folder: true, target: None }));
    assert_eq!(drive.shortcut("my-drive/notes"), None);

    // A folder shortcut opens its target, under the shortcut's path and name.
    let inside = drive.list("my-drive/s-folder").unwrap();
    assert_eq!(inside.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(), ["my-drive/s-folder/notes"]);
    assert_eq!(drive.label("my-drive/s-folder").as_deref(), Some("Projects"));
    assert_eq!(drive.folder_identity("my-drive/s-folder").as_deref(), Some("docs"));
    assert_eq!(drive.shortcut("my-drive/s-folder").unwrap().target.as_deref(), Some("Docs"));

    // A file shortcut gives its target's bytes, fetched with the target's resource key.
    let paper = items.iter().find(|item| item.name == "Paper").unwrap();
    assert_eq!(drive.resolve(paper).unwrap().size, 5);
    let dir = Scratch::new();
    let path = fetch(&drive, paper, Purpose::Copy, &dir.0, None).unwrap();
    assert_eq!((dir.entries(), std::fs::read(path).unwrap()), (vec!["Paper.pdf".to_string()], b"paper".to_vec()), "with its target's extension");
    assert_eq!(paper.name, "Paper", "shown under its own name");
    google.with_requests(|requests| {
        let fetched = requests.iter().find(|request| request.path() == "/drive/v3/files/paper" && media(request)).expect("the target's bytes");
        assert_eq!(fetched.header("x-goog-drive-resource-keys"), Some("paper/key-1"));
    });

    // One whose target is gone says so in plain words.
    let error = drive.list("my-drive/s-gone").unwrap_err();
    assert_eq!(crate::api::unavailable(&error), Some(Unavailable::BrokenShortcut));
    assert!(error.to_string().contains("no longer open"), "{error}");
}

#[test]
fn refreshing_a_shortcuts_folder_reads_its_target_again() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let (allowed, edited) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (allow, edit) = (allowed.clone(), edited.clone());
    let (google, drive) = drive(move |request| {
        let locked = if allow.load(Relaxed) { "" } else { r#","capabilities":{"canDownload":false}"# };
        let paper = entry("paper", "paper.pdf", "application/pdf", &format!(r#","size":"5"{locked}"#));
        let plan = entry("plan", "Plan", DOC, "");
        let plan = if edit.load(Relaxed) { plan.replace("2026-01-02T03:04:05Z", "2026-01-03T09:00:00Z") } else { plan };
        match (request.path(), request.query("mimeType").as_deref()) {
            ("/drive/v3/files", _) => listing(&[
                entry("s-paper", "Paper", "application/vnd.google-apps.shortcut", r#","shortcutDetails":{"targetId":"paper","targetMimeType":"application/pdf"}"#),
                entry("s-plan", "Plan link", "application/vnd.google-apps.shortcut", &format!(r#","shortcutDetails":{{"targetId":"plan","targetMimeType":"{DOC}"}}"#)),
            ]),
            ("/drive/v3/files/paper", _) if media(request) => Reply::bytes("application/pdf", &b"paper"[..]),
            ("/drive/v3/files/paper", _) => Reply::json(paper),
            ("/drive/v3/files/plan", _) => Reply::json(plan),
            ("/drive/v3/files/plan/export", Some("application/pdf")) => Reply::status(
                403,
                r#"{"error":{"code":403,"message":"This file is too large to be exported.","errors":[{"domain":"global","reason":"exportSizeLimitExceeded","message":"This file is too large to be exported."}]}}"#,
            ),
            _ => not_found(),
        }
    });
    let dir = Scratch::new();
    let paper = listed(&drive, MY_DRIVE, "s-paper");
    drive.resolve(&paper).unwrap();
    assert_eq!(drive.representation(&paper, Purpose::Copy).form, Form::WebOnly(WebOnly::DownloadOff));
    // Its owner turns downloading back on; a refresh of the folder sees it.
    allowed.store(true, Relaxed);
    let paper = listed(&drive, MY_DRIVE, "s-paper");
    assert_eq!(drive.representation(&paper, Purpose::Copy).form, Form::Own);
    assert_eq!(std::fs::read(fetch(&drive, &paper, Purpose::Copy, &dir.0, None).unwrap()).unwrap(), b"paper");

    // A refused conversion of the target lasts while the target is unchanged.
    let plan = listed(&drive, MY_DRIVE, "s-plan");
    drive.resolve(&plan).unwrap();
    assert!(fetch(&drive, &plan, Purpose::Preview, &dir.0, None).is_err());
    let plan = listed(&drive, MY_DRIVE, "s-plan");
    assert_eq!(drive.representation(&plan, Purpose::Preview).form, Form::WebOnly(WebOnly::TooLargeToExport));
    edited.store(true, Relaxed);
    let plan = listed(&drive, MY_DRIVE, "s-plan");
    assert_eq!(drive.representation(&plan, Purpose::Preview).form, Form::Export, "edited, it may fit now");
    assert_eq!(google.lines().iter().filter(|line| line.contains("/export?")).count(), 1);
}

#[test]
fn a_folder_of_many_shortcuts_reads_few_targets_again_and_the_rest_when_used() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    const MANY: usize = 2000;
    let allowed = Arc::new(AtomicBool::new(false));
    let allow = allowed.clone();
    let (google, drive) = drive(move |request| {
        let locked = if allow.load(Relaxed) { "" } else { r#","capabilities":{"canDownload":false}"# };
        let target = |id: &str| entry(id, &format!("{id}.pdf"), "application/pdf", &format!(r#","size":"5"{locked}"#));
        let shortcut = |n: usize, target: usize| {
            entry(&format!("s{n}"), &format!("Link {n}"), "application/vnd.google-apps.shortcut", &format!(r#","shortcutDetails":{{"targetId":"t{target}","targetMimeType":"application/pdf"}}"#))
        };
        match (request.path(), request.query("q").as_deref()) {
            // My Drive holds the targets, which BoxBox has listed.
            ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&(0..MANY).map(|n| target(&format!("t{n}"))).collect::<Vec<_>>()),
            // A shared folder of shortcuts to them, led by a thousand to one of them.
            ("/drive/v3/files", _) => listing(&std::iter::repeat_n(0, 1000).chain(0..MANY).enumerate().map(|(n, to)| shortcut(n, to)).collect::<Vec<_>>()),
            ("/drive/v3/files/links", _) => Reply::json(entry("links", "Links", FOLDER, "")),
            (path, _) => match path.strip_prefix("/drive/v3/files/") {
                Some(_) if media(request) => Reply::bytes("application/pdf", &b"paper"[..]),
                Some(id) if id.starts_with('t') => Reply::json(target(id)),
                _ => not_found(),
            },
        }
    });
    let reads = |id: &str| google.lines().iter().filter(|line| line.starts_with(&format!("GET /drive/v3/files/{id}?")) && !line.contains("alt=media")).count();
    let target_reads = || google.lines().iter().filter(|line| line.starts_with("GET /drive/v3/files/t") && !line.contains("alt=media")).count();
    drive.list(MY_DRIVE).unwrap();
    allowed.store(true, Relaxed);

    let links = drive.list("my-drive/links").unwrap();
    assert_eq!(links.len(), 1000 + MANY, "the listing completes");
    assert_eq!(target_reads(), TARGET_REFRESHES, "at most {TARGET_REFRESHES} targets are read again");
    assert_eq!((reads("t0"), reads(&format!("t{}", TARGET_REFRESHES - 1))), (1, 1), "each target once, in listing order");
    let link = |n: usize| links.iter().find(|item| item.path == format!("my-drive/links/s{n}")).unwrap().clone();
    // One read again shows what Drive says now.
    assert_eq!(drive.representation(&link(1000), Purpose::Copy).form, Form::Own);

    // One past the cap does not trust the refusal it holds; using it reads its target again.
    let last = link(1000 + MANY - 1);
    let last_target = format!("t{}", MANY - 1);
    assert_eq!(drive.representation(&last, Purpose::Copy).form, Form::Own);
    assert_eq!(reads(&last_target), 0);
    let dir = Scratch::new();
    assert_eq!(std::fs::read(fetch(&drive, &last, Purpose::Copy, &dir.0, None).unwrap()).unwrap(), b"paper");
    assert_eq!(reads(&last_target), 1, "read again once, then held");
    // Its owner turns downloading off again: the next one used says so once read.
    allowed.store(false, Relaxed);
    let other = link(1000 + MANY - 2);
    drive.resolve(&other).unwrap();
    assert_eq!(drive.representation(&other, Purpose::Copy).form, Form::WebOnly(WebOnly::DownloadOff));

    // A cancelled transfer that lists the folder reads none of them.
    let before = target_reads();
    let progress = crate::progress::Progress::default();
    progress.cancel();
    assert_eq!(progress.scope(|| drive.list("my-drive/links")).unwrap().len(), 1000 + MANY);
    assert_eq!(target_reads(), before);
}

#[test]
fn an_interrupted_download_leaves_nothing_behind() {
    let (_google, drive) = drive(|request| match request.path() {
        "/drive/v3/files" => listing(&[entry("cut", "cut.bin", "application/octet-stream", r#","size":"300000""#), entry("slow", "slow.bin", "application/octet-stream", r#","size":"4194304""#)]),
        "/drive/v3/files/cut" => Reply::bytes("application/octet-stream", vec![7; 300_000]).delivered(Delivery::Cut(100_000)),
        "/drive/v3/files/slow" => Reply::bytes("application/octet-stream", vec![9; 4 << 20]).delivered(Delivery::Trickle),
        _ => not_found(),
    });
    let dir = Scratch::new();
    let cut = listed(&drive, MY_DRIVE, "cut");
    assert!(fetch(&drive, &cut, Purpose::Copy, &dir.0, None).is_err(), "a short body is an error");
    assert!(dir.entries().is_empty(), "the part that came is removed");

    // Cancelled part way, as Quick Look moving on or the transfer's ✕ does.
    let drive = Arc::new(drive);
    let slow = listed(&drive, MY_DRIVE, "slow");
    let progress = crate::progress::Progress::default();
    let (downloading, folder) = ((drive.clone(), progress.clone(), slow), dir.0.clone());
    let worker = std::thread::spawn(move || {
        let (drive, progress, slow) = downloading;
        progress.scope(|| fetch(&drive, &slow, Purpose::Copy, &folder, None))
    });
    arriving(&dir.0.join("slow.bin"));
    progress.cancel();
    let error = worker.join().unwrap().unwrap_err();
    assert!(format!("{error:#}").contains("Cancelled"), "{error:#}");
    assert!(dir.entries().is_empty(), "the cancelled copy is removed");
}

#[test]
fn a_disconnect_stops_a_download_part_way_and_leaves_nothing() {
    let server = crate::google::fake::FakeServer::start(|request| match request.path() {
        "/drive/v3/files" => listing(&[entry("slow", "slow.bin", "application/octet-stream", r#","size":"4194304""#)]),
        "/drive/v3/files/slow" => Reply::bytes("application/octet-stream", vec![9; 4 << 20]).delivered(Delivery::Trickle),
        _ => not_found(),
    });
    let endpoints = crate::google::Endpoints { authorize: String::new(), token: format!("{}/token", server.url), revoke: String::new(), drive: format!("{}/drive/v3", server.url) };
    let access = crate::google::oauth::AccessToken { value: "token".into(), expires: std::time::Instant::now() + std::time::Duration::from_secs(3600) };
    let session = Arc::new(crate::google::session::signed_in(endpoints, "refresh", Some(access)));
    let drive = Arc::new(DriveApi::new("drive-1".into(), "ann@example.com".into(), Box::new(crate::google::drive::DriveV3::new(session.clone()))));
    let slow = listed(&drive, MY_DRIVE, "slow");
    let dir = Scratch::new();
    let (downloading, folder) = (drive.clone(), dir.0.clone());
    let worker = std::thread::spawn(move || fetch(&downloading, &slow, Purpose::Copy, &folder, None));
    arriving(&dir.0.join("slow.bin"));
    session.end();
    let error = worker.join().unwrap().unwrap_err();
    assert!(crate::api::stopped(&error), "{error:#}");
    assert!(dir.entries().is_empty(), "the part that came is removed");
}

#[test]
fn a_refused_sign_in_stops_a_download_part_way_and_every_one_after() {
    let files = FakeServer::start(|request| match request.path() {
        "/drive/v3/files" => listing(&[entry("slow", "slow.bin", "application/octet-stream", r#","size":"16777216""#)]),
        "/drive/v3/files/slow" => Reply::bytes("application/octet-stream", vec![9; 16 << 20]).delivered(Delivery::Trickle),
        _ => not_found(),
    });
    // The sign-in was revoked: Google refuses its token and its renewal.
    let accounts = FakeServer::start(|request| match request.path() {
        "/token" => Reply::status(400, r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#),
        _ => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
    });
    let (session, drive) = split(&files, &accounts);
    let slow = listed(&drive, MY_DRIVE, "slow");
    let dir = Scratch::new();
    let (downloading, item, folder) = (drive.clone(), slow.clone(), dir.0.clone());
    let worker = std::thread::spawn(move || fetch(&downloading, &item, Purpose::Copy, &folder, None));
    arriving(&dir.0.join("slow.bin"));
    // Another request for the account, as another pane sends, is refused.
    let agent = crate::google::agent();
    let refused = session.send(|| agent.get(&format!("{}/drive/v3/about", accounts.url))).unwrap_err();
    assert!(refused.downcast_ref::<Refused>().is_some(), "{refused:#}");
    let error = worker.join().unwrap().unwrap_err();
    assert!(crate::api::stopped(&error) && format!("{error:#}").contains(SIGN_IN_AGAIN), "{error:#}");
    assert!(dir.entries().is_empty(), "the part that came is removed");
    // The next download asks to sign in again at once, and sends nothing.
    let sent = (files.lines().len(), accounts.lines().len());
    let error = fetch(&drive, &slow, Purpose::Copy, &dir.0, None).unwrap_err();
    assert!(crate::api::stopped(&error) && format!("{error:#}").contains(SIGN_IN_AGAIN), "{error:#}");
    assert_eq!((files.lines().len(), accounts.lines().len()), sent, "nothing more reached Google");
    assert!(dir.entries().is_empty());
}

#[test]
fn a_disconnect_while_a_download_waits_for_a_new_token_stops_it_before_it_sends() {
    let files = FakeServer::start(|request| match (request.path(), request.header("authorization")) {
        ("/drive/v3/files", _) => listing(&[entry("notes", "notes.txt", "text/plain", r#","size":"5""#)]),
        // The token held has expired at Google.
        ("/drive/v3/files/notes", Some("Bearer token")) => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
        ("/drive/v3/files/notes", _) => Reply::bytes("text/plain", &b"notes"[..]),
        _ => not_found(),
    });
    // Renews slowly: says when it is asked, then answers once released.
    let (asked, heard) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let accounts = FakeServer::start(move |_| {
        asked.send(()).unwrap();
        let _ = released.recv_timeout(std::time::Duration::from_secs(10));
        Reply::json(r#"{"access_token":"late","expires_in":3600}"#)
    });
    let (session, drive) = split(&files, &accounts);
    let notes = listed(&drive, MY_DRIVE, "notes");
    let dir = Scratch::new();
    let (downloading, item, folder) = (drive.clone(), notes.clone(), dir.0.clone());
    let worker = std::thread::spawn(move || fetch(&downloading, &item, Purpose::Copy, &folder, None));
    heard.recv().unwrap();
    // Disconnect does not wait for Google's answer, which then goes unused.
    assert!(session.end().is_some());
    release.send(()).unwrap();
    let error = worker.join().unwrap().unwrap_err();
    assert!(crate::api::stopped(&error) && error.to_string().contains("disconnected"), "{error:#}");
    assert!(dir.entries().is_empty(), "nothing was written");
    files.with_requests(|requests| {
        assert_eq!(requests.iter().filter(|request| request.path() == "/drive/v3/files/notes").count(), 1, "only the try Google refused");
        assert!(requests.iter().all(|request| request.header("authorization") != Some("Bearer late")), "the late token was not sent");
    });
    // The next download stops at once, and sends nothing.
    let sent = (files.lines().len(), accounts.lines().len());
    let error = fetch(&drive, &notes, Purpose::Copy, &dir.0, None).unwrap_err();
    assert!(crate::api::stopped(&error), "{error:#}");
    assert_eq!((files.lines().len(), accounts.lines().len()), sent, "nothing more reached Google");
}

#[test]
fn downloads_stream_in_chunks_and_stop_at_their_limit() {
    let (_google, drive) = drive(|request| match request.path() {
        "/drive/v3/files" => listing(&[entry("big", "big.bin", "application/octet-stream", r#","size":"10""#), entry("doc", "Plan", DOC, "")]),
        "/drive/v3/files/big" => Reply::bytes("application/octet-stream", (0..3 << 20).map(|index| (index % 251) as u8).collect::<Vec<u8>>()),
        "/drive/v3/files/doc/export" => Reply::bytes("application/pdf", vec![1; 2 << 20]),
        _ => not_found(),
    });
    let dir = Scratch::new();
    let big = listed(&drive, MY_DRIVE, "big");
    // The listing said 10 bytes; the limit holds whatever arrives.
    let error = fetch(&drive, &big, Purpose::Preview, &dir.0, Some(1 << 20)).unwrap_err();
    assert!(format!("{error:#}").contains("larger than 1 MB"), "{error:#}");
    assert!(dir.entries().is_empty());
    let doc = listed(&drive, MY_DRIVE, "doc");
    assert!(fetch(&drive, &doc, Purpose::Preview, &dir.0, Some(1 << 20)).is_err(), "a conversion has the same limit");
    assert!(dir.entries().is_empty());
    // Without one, every chunk lands in order.
    let path = fetch(&drive, &big, Purpose::Copy, &dir.0, None).unwrap();
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 3 << 20);
    assert!(bytes.iter().enumerate().all(|(index, byte)| *byte == (index % 251) as u8));
}

#[test]
fn hostile_display_names_become_safe_file_names() {
    let long = format!("{}.pdf", "é".repeat(300));
    let (_google, drive) = drive(move |request| match request.path() {
        "/drive/v3/files" => listing(&[
            entry("dots", "..", "application/pdf", ""),
            entry("back", "a\\b", "application/pdf", ""),
            entry("slash", "../../etc/passwd", "application/pdf", ""),
            entry("bidi", "\u{202e}fdp.exe", "application/pdf", ""),
            entry("long", &long, "application/pdf", ""),
            entry("doc", "Résumé", DOC, ""),
        ]),
        _ => Reply::bytes("application/pdf", &b"x"[..]),
    });
    let items = drive.list(MY_DRIVE).unwrap();
    let names: Vec<String> = items.iter().map(|item| drive.representation(item, Purpose::Copy).name).collect();
    assert_eq!(names[..4], ["Untitled", "a\u{2216}b", "..\u{2215}..\u{2215}etc\u{2215}passwd", "\u{fffd}fdp.exe"]);
    assert!(names[4].len() <= 240 && names[4].ends_with(".pdf"), "{}", names[4]);
    assert_eq!(names[5], "Résumé.docx");
    let dir = Scratch::new();
    for item in &items[..3] {
        fetch(&drive, item, Purpose::Copy, &dir.0, None).unwrap();
    }
    assert_eq!(dir.entries(), ["..\u{2215}..\u{2215}etc\u{2215}passwd", "Untitled", "a\u{2216}b"], "every file stays in its folder");
    // A caller that forgets to name it safely is refused.
    let raw = FileInfo { name: "..".into(), ..items[0].clone() };
    assert!(drive.download(&raw, Purpose::Copy, &dir.0, None).is_err());
}

#[test]
fn thumbnails_come_from_drive_with_the_token_and_only_from_google() {
    let url = Arc::new(OnceLock::<String>::new());
    let link = url.clone();
    let (google, drive) = drive(move |request| match request.path() {
        "/drive/v3/files" => listing(&[
            entry("photo", "photo.jpg", "image/jpeg", &format!(r#","thumbnailLink":"{}/thumb/photo=s220""#, link.get().unwrap())),
            entry("elsewhere", "other.jpg", "image/jpeg", r#","thumbnailLink":"https://lh3.example.com/x=s220""#),
        ]),
        "/thumb/photo=s256" => Reply::bytes("image/png", &b"png"[..]),
        _ => not_found(),
    });
    url.set(google.url.clone()).unwrap();
    drive.list(MY_DRIVE).unwrap();
    assert_eq!(drive.thumbnail("my-drive/photo", 256).unwrap(), b"png");
    google.with_requests(|requests| assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer token")));
    let error = drive.thumbnail("my-drive/elsewhere", 256).unwrap_err();
    assert!(error.to_string().contains("another site"), "{error}");
    assert!(!google.lines().iter().any(|line| line.contains("example")));
}

#[test]
fn a_shortcut_shows_its_targets_thumbnail_though_no_listing_brought_the_target() {
    let url = Arc::new(OnceLock::<String>::new());
    let link = url.clone();
    let (google, drive) = drive(move |request| {
        let thumbnail = |id: &str| format!(r#","thumbnailLink":"{}/thumb/{id}=s220""#, link.get().unwrap());
        match request.path() {
            "/drive/v3/files" => listing(&[
                entry("s-photo", "photo.jpg", "application/vnd.google-apps.shortcut", r#","shortcutDetails":{"targetId":"pic","targetMimeType":"image/jpeg"}"#),
                entry("s-own", "own.jpg", "application/vnd.google-apps.shortcut", &format!(r#"{},"shortcutDetails":{{"targetId":"other","targetMimeType":"image/jpeg"}}"#, thumbnail("own"))),
            ]),
            "/drive/v3/files/pic" => Reply::json(entry("pic", "pic.jpg", "image/jpeg", &thumbnail("pic"))),
            "/thumb/pic=s256" => Reply::bytes("image/png", &b"pic"[..]),
            "/thumb/own=s256" => Reply::bytes("image/png", &b"own"[..]),
            _ => not_found(),
        }
    });
    url.set(google.url.clone()).unwrap();
    drive.list(MY_DRIVE).unwrap();
    // Its target is read once, on the thumbnail's own path, and then held.
    for _ in 0..2 {
        assert_eq!(drive.thumbnail("my-drive/s-photo", 256).unwrap(), b"pic");
    }
    assert_eq!(google.lines().iter().filter(|line| line.starts_with("GET /drive/v3/files/pic?")).count(), 1);
    // Drive's own picture of a shortcut needs no lookup.
    assert_eq!(drive.thumbnail("my-drive/s-own", 256).unwrap(), b"own");
    assert!(!google.lines().iter().any(|line| line.starts_with("GET /drive/v3/files/other")));
}

#[test]
fn folder_shortcut_keeps_its_name_and_extensionless_drive_items_offer_thumbnails_and_fresh_stamps() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let url = Arc::new(OnceLock::<String>::new());
    let link = url.clone();
    let edited = Arc::new(AtomicBool::new(false));
    let changed = edited.clone();
    let (google, drive) = drive(move |request| {
        let thumb = format!(r#","thumbnailLink":"{}/thumb/doc=s220""#, link.get().unwrap());
        let (size, modified) = if changed.load(Relaxed) { ("200", "2026-02-01T00:00:00Z") } else { ("100", "2026-01-01T00:00:00Z") };
        match request.path() {
            "/drive/v3/files" => listing(&[
                entry("archive", "Archive.2026", FOLDER, ""),
                entry("s-folder", "Photos", formats::SHORTCUT, r#","shortcutDetails":{"targetId":"archive","targetMimeType":"application/vnd.google-apps.folder"}"#),
                entry("plan", "Plan", "application/vnd.google-apps.document", &thumb),
                entry("paper", "Paper", formats::SHORTCUT, r#","shortcutDetails":{"targetId":"t-paper","targetMimeType":"application/pdf"}"#),
            ]),
            "/drive/v3/files/t-paper" => Reply::json(format!(
                r#"{{"id":"t-paper","name":"paper.pdf","mimeType":"application/pdf","size":"{size}","modifiedTime":"{modified}","owners":[{{"displayName":"Ann"}}]{thumb}}}"#
            )),
            _ => not_found(),
        }
    });
    url.set(google.url.clone()).unwrap();
    let items = drive.list(MY_DRIVE).unwrap();
    let by_id = |id: &str| items.iter().find(|item| item.path == format!("my-drive/{id}")).unwrap().clone();
    assert_eq!(drive.representation(&by_id("s-folder"), Purpose::Copy).name, "Photos", "folder shortcut does not inherit .2026");
    assert!(drive.has_thumbnail(&by_id("plan").path), "extensionless Google Doc with thumbnailLink offers thumbnail");
    assert!(drive.has_thumbnail(&by_id("paper").path), "extensionless file shortcut offers thumbnail");
    assert!(!drive.has_thumbnail(&by_id("s-folder").path), "folder shortcut has no thumbnail");

    // Resolve Paper's target, then edit the target and refresh the folder: preview_stamp updates.
    drive.resolve(&by_id("paper")).unwrap();
    let before = drive.preview_stamp(&by_id("paper"));
    assert_eq!(before.1, 100);
    edited.store(true, Relaxed);
    let items = drive.list(MY_DRIVE).unwrap();
    let paper = items.into_iter().find(|item| item.path == "my-drive/paper").unwrap();
    let after = drive.preview_stamp(&paper);
    assert_eq!(after.1, 200);
    assert_ne!(after, before);
}
