//! Search results as the items they are, against a fake Google: they open,
//! convert and copy out as from their folder, shortcuts in them resolve,
//! same-named ones are told apart, hidden folders hide them as browsing
//! does, and two panes can search one account at once.

use std::sync::mpsc;

use super::files_test::{entry, listing, Scratch};
use super::tests::{drive, names, search};
use super::*;
use crate::api::WebOnly;
use crate::google::fake::Reply;

const DOC: &str = "application/vnd.google-apps.document";
const SHORTCUT: &str = "application/vnd.google-apps.shortcut";

/// `entry` in the folder `parent`.
fn inside(parent: &str, id: &str, name: &str, mime_type: &str, extra: &str) -> String {
    entry(id, name, mime_type, &format!(r#"{extra},"parents":["{parent}"]"#))
}

fn not_found() -> Reply {
    Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#)
}

#[test]
fn a_result_converts_opens_and_copies_out_as_from_its_folder() {
    let (google, drive) = drive(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/files/root", _) => Reply::json(entry("0Aroot", "My Drive", FOLDER, "")),
        ("/drive/v3/files", Some(q)) if q.contains("fullText") => listing(&[
            inside("0Aroot", "plan", "Plan", DOC, ""),
            inside("0Aroot", "s-paper", "Paper", SHORTCUT, r#","shortcutDetails":{"targetId":"paper","targetMimeType":"application/pdf","targetResourceKey":"key-1"}"#),
            inside("0Aroot", "s-docs", "Docs link", SHORTCUT, &format!(r#","shortcutDetails":{{"targetId":"docs","targetMimeType":"{FOLDER}"}}"#)),
        ]),
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => listing(&[entry("notes", "notes.txt", "text/plain", r#","size":"5""#)]),
        ("/drive/v3/files/docs", _) => Reply::json(entry("docs", "Docs", FOLDER, "")),
        ("/drive/v3/files/paper", _) if request.query("alt").as_deref() == Some("media") => Reply::bytes("application/pdf", &b"paper bytes"[..]),
        ("/drive/v3/files/paper", _) => Reply::json(entry("paper", "paper.pdf", "application/pdf", r#","size":"11""#)),
        ("/drive/v3/files/plan/export", _) => Reply::bytes("application/octet-stream", format!("plan as {}", request.query("mimeType").unwrap_or_default()).into_bytes()),
        _ => not_found(),
    });
    let found = search(&drive, MY_DRIVE, "plan", Filters::default(), None, &Run::default()).unwrap().items;
    assert_eq!(names(&found), [("Plan", "my-drive/plan"), ("Paper", "my-drive/s-paper"), ("Docs link", "my-drive/s-docs")]);

    // A Doc is a PDF to look at and a DOCX to keep, and opens in Google Drive.
    let plan = &found[0];
    assert_eq!(drive.representation(plan, Purpose::Preview).mime_type.as_deref(), Some("application/pdf"));
    let copy = drive.representation(plan, Purpose::Copy);
    assert_eq!((copy.name.as_str(), copy.form), ("Plan.docx", Form::Export));
    assert_eq!(drive.web_link(&plan.path).as_deref(), Some("https://drive.google.com/file/d/plan/view"));
    let dir = Scratch::new();
    let saved = drive.download(&FileInfo { name: copy.name, ..plan.clone() }, Purpose::Copy, &dir.0, None).unwrap();
    assert!(std::fs::read_to_string(saved).unwrap().starts_with("plan as application/vnd.openxmlformats"));

    // A file shortcut is its target, fetched by ID with its resource key.
    let paper = &found[1];
    assert_eq!(drive.shortcut(&paper.path).map(|shortcut| shortcut.folder), Some(false));
    assert_eq!(drive.resolve(paper).unwrap().size, 11);
    let saved = drive.download(paper, Purpose::Copy, &dir.0, None).unwrap();
    assert_eq!(std::fs::read(saved).unwrap(), b"paper bytes");
    google.with_requests(|requests| {
        let target: Vec<_> = requests.iter().filter(|request| request.path() == "/drive/v3/files/paper").collect();
        assert_eq!(target.len(), 2, "looked up once, then its bytes");
        assert!(target.iter().all(|request| request.header("x-goog-drive-resource-keys") == Some("paper/key-1")));
    });

    // A folder shortcut is a folder that lists its target, under its own path.
    let docs = &found[2];
    assert!(docs.is_dir);
    assert_eq!(names(&drive.list(&docs.path).unwrap()), [("notes.txt", "my-drive/s-docs/notes")]);
}

#[test]
fn results_that_share_a_name_and_a_folder_are_told_apart_across_pages() {
    let (_google, drive) = drive(|request| match (request.path(), request.query("q").as_deref(), request.query("pageToken").as_deref()) {
        ("/drive/v3/files/root", _, _) => Reply::json(entry("0Aroot", "My Drive", FOLDER, "")),
        ("/drive/v3/files/work", _, _) => Reply::json(inside("0Aroot", "work", "Work", FOLDER, "")),
        // Two copies alike in all but their IDs.
        ("/drive/v3/files", Some("'root' in parents and trashed = false"), _) => {
            listing(&[inside("0Aroot", "copy-a1", "copy.txt", "text/plain", r#","size":"7""#), inside("0Aroot", "copy-a2", "copy.txt", "text/plain", r#","size":"7""#)])
        }
        ("/drive/v3/files", Some(q), _) if q.contains("'copy'") => listing(&[inside("0Aroot", "copy-a1", "copy.txt", "text/plain", r#","size":"7""#)]),
        ("/drive/v3/files", Some(q), None) if q.contains("'report'") => {
            Reply::json(format!(r#"{{"nextPageToken":"p2","files":[{}]}}"#, inside("0Aroot", "r1", "report.txt", "text/plain", r#","size":"5""#)))
        }
        ("/drive/v3/files", Some(q), Some("p2")) if q.contains("'report'") => {
            listing(&[inside("0Aroot", "r2", "report.txt", "text/plain", r#","size":"6""#), inside("work", "r3", "report.txt", "text/plain", r#","size":"5""#)])
        }
        _ => not_found(),
    });
    let run = Run::default();
    let first = search(&drive, MY_DRIVE, "report", Filters::default(), None, &run).unwrap();
    assert_eq!(drive.twin("my-drive/r1"), None, "nothing else on the page has its name");
    let second = search(&drive, MY_DRIVE, "report", Filters::default(), first.next.as_deref(), &run).unwrap();
    assert_eq!(names(&second.items), [("report.txt", "my-drive/r2"), ("report.txt", "my-drive/work/r3")]);
    let hint = |path: &str, item: &FileInfo| drive.twin(path).map(|twin| twin.hint(item));
    assert!(hint("my-drive/r1", &first.items[0]).is_some_and(|hint| hint.contains("5 B")), "told apart once the next page brings its twin");
    assert!(hint("my-drive/r2", &second.items[0]).is_some_and(|hint| hint.contains("6 B")));
    assert_eq!(drive.twin("my-drive/work/r3"), None, "the only one in Work");

    // What a folder's listing told apart stays, though a search sees one of them.
    drive.list(MY_DRIVE).unwrap();
    let listed = drive.twin("my-drive/copy-a1").expect("a twin");
    assert!(listed.id.is_some(), "the end of its ID tells it apart");
    search(&drive, MY_DRIVE, "copy", Filters::default(), None, &Run::default()).unwrap();
    assert_eq!(drive.twin("my-drive/copy-a1"), Some(listed));
}

#[test]
fn a_folder_shortcut_is_searched_and_hidden_as_it_is_browsed() {
    // My Drive holds Settings, a shortcut to the dot-named folder .cfg.
    let (google, drive) = drive(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/files/root", _) => Reply::json(entry("0Aroot", "My Drive", FOLDER, "")),
        ("/drive/v3/files/cfg", _) => Reply::json(inside("0Aroot", "cfg", ".cfg", FOLDER, "")),
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => {
            listing(&[inside("0Aroot", "s-cfg", "Settings", SHORTCUT, &format!(r#","shortcutDetails":{{"targetId":"cfg","targetMimeType":"{FOLDER}"}}"#))])
        }
        ("/drive/v3/files", Some(_)) => listing(&[inside("cfg", "n1", "notes.txt", "text/plain", "")]),
        _ => not_found(),
    });
    drive.list(MY_DRIVE).unwrap();
    let browsed = drive.list("my-drive/s-cfg").unwrap();
    assert_eq!((browsed[0].path.as_str(), browsed[0].is_hidden()), ("my-drive/s-cfg/n1", false), "opened through the shortcut, .cfg shows what it holds");

    // This folder only asks for the target's children and keeps them under the shortcut.
    let only = Filters { scope: Scope::ThisFolder, ..Filters::default() };
    let found = search(&drive, "my-drive/s-cfg", "notes", only, None, &Run::default()).unwrap().items;
    assert_eq!((found[0].path.as_str(), found[0].is_hidden()), ("my-drive/s-cfg/n1", false));
    let asked = google.with_requests(|requests| requests.iter().filter_map(|request| request.query("q")).next_back().unwrap());
    assert_eq!(asked, "(name contains 'notes' or fullText contains 'notes') and 'cfg' in parents and trashed = false");

    // Everywhere from the shortcut, its target counts as searched; from My Drive, .cfg hides it.
    let from_shortcut = search(&drive, "my-drive/s-cfg", "notes", Filters::default(), None, &Run::default()).unwrap().items;
    assert_eq!((from_shortcut[0].path.as_str(), from_shortcut[0].hidden), ("my-drive/cfg/n1", Hidden::No));
    let from_top = search(&drive, MY_DRIVE, "notes", Filters::default(), None, &Run::default()).unwrap().items;
    assert_eq!(from_top[0].hidden, Hidden::Inside);
}

#[test]
fn a_results_export_refusal_holds_for_its_type_when_found_again() {
    // As a PDF the Doc is past Google's limit; as a DOCX it is not.
    let (google, drive) = drive(|request| match (request.path(), request.query("mimeType").as_deref()) {
        ("/drive/v3/files/root", _) => Reply::json(entry("0Aroot", "My Drive", FOLDER, "")),
        ("/drive/v3/files", _) => listing(&[inside("0Aroot", "big", "Plan", DOC, "")]),
        ("/drive/v3/files/big/export", Some("application/pdf")) => Reply::status(
            403,
            r#"{"error":{"code":403,"message":"This file is too large to be exported.","errors":[{"domain":"global","reason":"exportSizeLimitExceeded","message":"This file is too large to be exported."}]}}"#,
        ),
        ("/drive/v3/files/big/export", Some(mime_type)) => Reply::bytes("application/octet-stream", format!("plan as {mime_type}").into_bytes()),
        _ => not_found(),
    });
    let find = || search(&drive, MY_DRIVE, "plan", Filters::default(), None, &Run::default()).unwrap().items.remove(0);
    let plan = find();
    let dir = Scratch::new();
    let preview = FileInfo { name: drive.representation(&plan, Purpose::Preview).name, ..plan.clone() };
    let error = drive.download(&preview, Purpose::Preview, &dir.0, None).unwrap_err();
    assert_eq!(crate::api::unavailable(&error), Some(Unavailable::WebOnly(WebOnly::TooLargeToExport)), "{error:#}");

    // Found again, it opens in Google Drive to look at, and still copies out as a DOCX.
    let plan = find();
    assert_eq!(drive.representation(&plan, Purpose::Preview).form, Form::WebOnly(WebOnly::TooLargeToExport));
    let copy = drive.representation(&plan, Purpose::Copy);
    assert_eq!((copy.name.as_str(), copy.form), ("Plan.docx", Form::Export));
    let saved = drive.download(&FileInfo { name: copy.name, ..plan }, Purpose::Copy, &dir.0, None).unwrap();
    assert!(std::fs::read_to_string(saved).unwrap().starts_with("plan as application/vnd.openxmlformats"));
    let pdfs = google.with_requests(|requests| requests.iter().filter(|request| request.query("mimeType").as_deref() == Some("application/pdf")).count());
    assert_eq!(pdfs, 1, "the PDF is not asked for again");
}

#[test]
fn a_shortcut_results_target_is_read_again_by_the_next_search() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::Arc;

    // Two shortcuts to paper and one to memo, which sit in a folder nobody opened.
    let allowed = Arc::new(AtomicBool::new(false));
    let allow = allowed.clone();
    let (google, drive) = drive(move |request| {
        let locked = if allow.load(Relaxed) { "" } else { r#","capabilities":{"canDownload":false}"# };
        let to = |target: &str| format!(r#","shortcutDetails":{{"targetId":"{target}","targetMimeType":"application/pdf"}}"#);
        match request.path() {
            "/drive/v3/files/root" => Reply::json(entry("0Aroot", "My Drive", FOLDER, "")),
            "/drive/v3/files" => listing(&[
                inside("0Aroot", "s-paper", "Paper", SHORTCUT, &to("paper")),
                inside("0Aroot", "s-paper-2", "Paper again", SHORTCUT, &to("paper")),
                inside("0Aroot", "s-memo", "Memo", SHORTCUT, &to("memo")),
            ]),
            "/drive/v3/files/paper" | "/drive/v3/files/memo" if request.query("alt").as_deref() == Some("media") => Reply::bytes("application/pdf", &b"pdf bytes"[..]),
            "/drive/v3/files/paper" => Reply::json(inside("elsewhere", "paper", "paper.pdf", "application/pdf", &format!(r#","size":"9"{locked}"#))),
            "/drive/v3/files/memo" => Reply::json(inside("elsewhere", "memo", "memo.pdf", "application/pdf", &format!(r#","size":"9"{locked}"#))),
            _ => not_found(),
        }
    });
    let find = |run: &Run| search(&drive, MY_DRIVE, "paper", Filters::default(), None, run).unwrap().items;
    let preview = |item: &FileInfo| -> Result<Vec<u8>> {
        let dir = Scratch::new();
        let named = FileInfo { name: drive.representation(item, Purpose::Preview).name, ..item.clone() };
        Ok(std::fs::read(drive.download(&named, Purpose::Preview, &dir.0, None)?)?)
    };
    let form = |item: &FileInfo| drive.representation(item, Purpose::Preview).form;
    let looked_up = |id: &str| google.lines().iter().filter(|line| line.starts_with(&format!("GET /drive/v3/files/{id}?")) && !line.contains("alt=media")).count();

    // Opened while downloading is turned off, each target is held with its refusal.
    let found = find(&Run::default());
    for item in [&found[0], &found[2]] {
        let error = preview(item).unwrap_err();
        assert_eq!(crate::api::unavailable(&error), Some(Unavailable::WebOnly(WebOnly::DownloadOff)), "{error:#}");
    }
    assert_eq!((looked_up("paper"), looked_up("memo")), (1, 1));

    // Its owner turns downloading back on; the next search reads each target once.
    allowed.store(true, Relaxed);
    let found = find(&Run::default());
    assert_eq!((looked_up("paper"), looked_up("memo")), (2, 2));
    assert!(found.iter().all(|item| form(item) == Form::Own));
    assert_eq!(preview(&found[1]).unwrap(), b"pdf bytes");

    // A search sees it turned off again.
    allowed.store(false, Relaxed);
    let found = find(&Run::default());
    assert!(found.iter().all(|item| form(item) == Form::WebOnly(WebOnly::DownloadOff)));

    // With one lookup left in its budget, the first result's target is read
    // and memo's is forgotten, so opening Memo asks Google.
    allowed.store(true, Relaxed);
    let run = Run::default();
    run.spend(crate::search::BUDGET - 1);
    let found = find(&run);
    assert_eq!((looked_up("paper"), looked_up("memo")), (4, 3));
    assert_eq!(form(&found[0]), Form::Own);
    assert_eq!(form(&found[2]), Form::Own, "no stale refusal blocks it");
    assert_eq!(preview(&found[2]).unwrap(), b"pdf bytes");
    assert_eq!(looked_up("memo"), 4);
}

/// An engine that holds its answer about the folder 2024 until told, so a
/// second search can run in between.
struct Held {
    asked: Mutex<mpsc::Sender<()>>,
    answer: Mutex<mpsc::Receiver<()>>,
}

fn item(id: &str, name: &str, folder: bool, parent: Option<&str>) -> DriveFile {
    let mime_type = if folder { FOLDER } else { "text/plain" };
    DriveFile {
        id: id.into(),
        name: name.into(),
        mime_type: mime_type.into(),
        size: None,
        modified: None,
        web_view_link: None,
        thumbnail_link: None,
        owners: Vec::new(),
        can_download: true,
        shortcut: None,
        parent: parent.map(str::to_string),
    }
}

impl DriveEngine for Held {
    fn list(&self, _: &str) -> Result<Vec<DriveFile>> {
        anyhow::bail!("not listed here")
    }
    fn shared_with_me(&self) -> Result<Vec<DriveFile>> {
        anyhow::bail!("not listed here")
    }
    fn search(&self, query: &search::Query, _: Option<&str>) -> Result<search::Page> {
        let files = match query.words.first().map(String::as_str) {
            Some("report") => vec![item("r1", "report.txt", false, Some("y2024"))],
            _ => vec![item("p1", "plan.txt", false, Some("0Aroot"))],
        };
        Ok(search::Page { files, next: None })
    }
    fn get(&self, id: &str) -> Result<DriveFile> {
        match id {
            "root" => Ok(item("0Aroot", "My Drive", true, None)),
            "y2024" => {
                self.asked.lock().unwrap().send(()).unwrap();
                self.answer.lock().unwrap().recv().unwrap();
                Ok(item("y2024", "2024", true, Some("work")))
            }
            "work" => Ok(item("work", "Work", true, Some("0Aroot"))),
            _ => Err(Gone(format!("{id} is not in this Drive")).into()),
        }
    }
    fn quota(&self) -> Result<Quota> {
        anyhow::bail!("no quota here")
    }
    fn open(&self, _: &str, _: Option<&str>, _: &std::path::Path) -> Result<super::Bytes> {
        anyhow::bail!("no bytes here")
    }
    fn thumbnail(&self, _: &str, _: u32) -> Result<Vec<u8>> {
        anyhow::bail!("no thumbnails here")
    }
    fn offers(&self) -> super::Offers {
        super::Offers { thumbnails: false, search: true, upload: crate::api::Upload::No }
    }
}

#[test]
fn a_search_in_another_pane_leaves_this_ones_places_alone() {
    let (asked, arrived) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let drive = DriveApi::new("drive-1".into(), "ann@example.com".into(), Box::new(Held { asked: Mutex::new(asked), answer: Mutex::new(answers) }));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| search(&drive, MY_DRIVE, "report", Filters::default(), None, &Run::default()));
        arrived.recv().unwrap();
        // Another tab searches the same account while the first looks up a folder.
        let other = search(&drive, MY_DRIVE, "plan", Filters::default(), None, &Run::default()).unwrap();
        assert_eq!(names(&other.items), [("plan.txt", "my-drive/p1")]);
        answer.send(()).unwrap();
        let first = first.join().unwrap().unwrap();
        assert_eq!(names(&first.items), [("report.txt", "my-drive/work/y2024/r1")], "the first search still places its result");
    });
}
