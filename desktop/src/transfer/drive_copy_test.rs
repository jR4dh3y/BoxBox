//! Copies out of Google Drive through the normal transfer: the right one of
//! two same-named files, Google's documents converted on the way, shortcuts
//! asked about, circles and dead ends left out with a reason, and copies to
//! a paired server or into a folder for another app.

use std::cell::RefCell;
use std::sync::Arc;

use super::server_moves_test::{Behaviour, FakeServer as BoxBoxServer};
use super::{copy_out, run, Answer, Job, Mode, Question};
use crate::api::drive::files_test::{entry, listing, Scratch};
use crate::api::{Api, FileInfo};
use crate::google::fake::{FakeServer, Reply};
use crate::google::oauth::AccessToken;
use crate::google::session::Session;
use crate::google::Endpoints;

const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
const FOLDER: &str = "application/vnd.google-apps.folder";

fn shortcut(id: &str, name: &str, target: &str, target_mime_type: &str) -> String {
    entry(id, name, SHORTCUT, &format!(r#","shortcutDetails":{{"targetId":"{target}","targetMimeType":"{target_mime_type}"}}"#))
}

fn sized(id: &str, name: &str, bytes: &str) -> String {
    entry(id, name, "text/plain", &format!(r#","size":"{}""#, bytes.len()))
}

/// The bytes Drive holds for each plain file.
const BYTES: [(&str, &str); 6] = [("report-a", "A bytes"), ("report-b", "B bytes!"), ("notes", "notes"), ("d", "in docs"), ("twin-1", "first x"), ("twin-2", "second x")];

/// My Drive: two report.txt files and the folder Project, which holds a
/// Doc, a form, two x.txt files, and shortcuts to Docs, back to Project and
/// to a file that is gone.
fn google() -> (FakeServer, Arc<Api>) {
    let (server, _, api) = google_with_session();
    (server, api)
}

/// As `google`, with the account's session, which a disconnect ends.
fn google_with_session() -> (FakeServer, Arc<Session>, Arc<Api>) {
    let server = FakeServer::start(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => {
            listing(&[entry("proj", "Project", FOLDER, ""), sized("report-a", "report.txt", BYTES[0].1), sized("report-b", "report.txt", BYTES[1].1)])
        }
        ("/drive/v3/files", Some("'proj' in parents and trashed = false")) => listing(&[
            entry("plan", "Plan", "application/vnd.google-apps.document", ""),
            sized("notes", "notes.txt", BYTES[2].1),
            shortcut("s-docs", "Docs link", "docs", FOLDER),
            entry("survey", "Survey", "application/vnd.google-apps.form", ""),
            shortcut("s-loop", "Back to Project", "proj", FOLDER),
            shortcut("s-gone", "Old paper", "gone", "application/pdf"),
            sized("twin-1", "x.txt", BYTES[4].1),
            sized("twin-2", "x.txt", BYTES[5].1),
        ]),
        ("/drive/v3/files", Some("'docs' in parents and trashed = false")) => listing(&[sized("d", "d.txt", BYTES[3].1)]),
        ("/drive/v3/files/docs", _) => Reply::json(entry("docs", "Docs", FOLDER, "")),
        ("/drive/v3/files/proj", _) => Reply::json(entry("proj", "Project", FOLDER, "")),
        ("/drive/v3/files/plan/export", _) => Reply::bytes("application/octet-stream", format!("plan as {}", request.query("mimeType").unwrap()).into_bytes()),
        (path, _) if request.query("alt").as_deref() == Some("media") => {
            let id = path.trim_start_matches("/drive/v3/files/");
            match BYTES.iter().find(|(known, _)| *known == id) {
                Some((_, bytes)) => Reply::bytes("text/plain", bytes.as_bytes()),
                None => Reply::status(404, r#"{"error":{"code":404,"message":"File not found."}}"#),
            }
        }
        _ => not_found(),
    });
    let (session, api) = signed_in(&server);
    (server, session, api)
}

fn not_found() -> Reply {
    Reply::status(404, r#"{"error":{"code":404,"message":"File not found.","errors":[{"reason":"notFound"}]}}"#)
}

/// Google Drive at `server`, signed in.
pub(crate) fn signed_in(server: &FakeServer) -> (Arc<Session>, Arc<Api>) {
    let endpoints = Endpoints { authorize: String::new(), token: format!("{}/token", server.url), revoke: String::new(), drive: format!("{}/drive/v3", server.url) };
    let access = AccessToken { value: "token".into(), expires: std::time::Instant::now() + std::time::Duration::from_secs(3600) };
    let session = Arc::new(crate::google::session::signed_in(endpoints, "refresh", Some(access)));
    let engine = crate::google::drive::DriveV3::new(session.clone());
    (session, Arc::new(Api::google_drive("drive-1".into(), "ann@example.com".into(), Box::new(engine))))
}

fn item(drive: &Api, folder: &str, id: &str) -> FileInfo {
    drive.list(folder).unwrap().into_iter().find(|item| item.path.ends_with(&format!("/{id}"))).unwrap()
}

/// This computer, with an empty home.
fn home() -> (Scratch, Arc<Api>) {
    let scratch = Scratch::new();
    let api = Arc::new(Api::local_with_root(scratch.0.clone()).unwrap());
    (scratch, api)
}

fn read(scratch: &Scratch, path: &str) -> String {
    std::fs::read_to_string(scratch.0.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// Runs `job`, answering with `answer` and keeping each question.
fn copied(job: &Job, answer: impl Fn(&Question) -> (Answer, bool)) -> (Vec<Question>, super::Outcome) {
    let asked = RefCell::new(Vec::new());
    let ask = |question: Question, _| {
        let reply = answer(&question);
        asked.borrow_mut().push(question);
        reply
    };
    let outcome = run(job, &ask).unwrap();
    (asked.into_inner(), outcome)
}

#[test]
fn the_second_of_two_same_named_files_arrives_with_its_own_bytes() {
    let (google, drive) = google();
    let (scratch, local) = home();
    let second = item(&drive, "my-drive", "report-b");
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), second)], destination: local.clone(), parent: "home".into() };
    let (asked, outcome) = copied(&job, |question| panic!("nothing to ask: {question:?}"));
    assert!(asked.is_empty());
    assert_eq!((outcome.done, read(&scratch, "report.txt")), (1, "B bytes!".to_string()));
    assert!(google.lines().contains(&"GET /drive/v3/files/report-b?alt=media".to_string()), "{:?}", google.lines());

    // Both into one folder: the second meets the first's name, and Rename keeps both.
    std::fs::create_dir(scratch.0.join("both")).unwrap();
    let both = ["report-a", "report-b"].map(|id| (drive.clone(), item(&drive, "my-drive", id))).to_vec();
    let job = Job { mode: Mode::Copy, items: both, destination: local, parent: "home/both".into() };
    let (asked, _) = copied(&job, |_| (Answer::Rename, false));
    assert!(matches!(&asked[..], [Question::Conflict { name, .. }] if name == "report.txt"), "{asked:?}");
    assert_eq!((read(&scratch, "both/report.txt"), read(&scratch, "both/report (copy 1).txt")), ("A bytes".to_string(), "B bytes!".to_string()));
}

#[test]
fn a_folder_copies_with_docs_converted_and_shortcuts_asked_about() {
    let (_google, drive) = google();
    let (scratch, local) = home();
    let project = item(&drive, "my-drive", "proj");
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), project)], destination: local, parent: "home".into() };
    let (asked, outcome) = copied(&job, |question| match question {
        Question::Shortcut { .. } => (Answer::Follow, false),
        Question::Conflict { .. } => (Answer::Rename, false),
        _ => (Answer::Skip, false),
    });
    assert_eq!(read(&scratch, "Project/Plan.docx"), "plan as application/vnd.openxmlformats-officedocument.wordprocessingml.document");
    assert_eq!(read(&scratch, "Project/notes.txt"), "notes");
    assert_eq!(read(&scratch, "Project/Docs link/d.txt"), "in docs", "the shortcut's folder, copied on request");
    // Two x.txt files in one Drive folder: the second asks, and both are kept.
    assert_eq!((read(&scratch, "Project/x.txt"), read(&scratch, "Project/x (copy 1).txt")), ("first x".to_string(), "second x".to_string()));

    let shortcuts: Vec<&str> = asked.iter().filter_map(|question| if let Question::Shortcut { name, .. } = question { Some(name.as_str()) } else { None }).collect();
    assert_eq!(shortcuts, ["Docs link", "Back to Project"], "every folder shortcut asks; a file shortcut does not");
    let left_out: Vec<(&str, &str)> = asked.iter().filter_map(|question| if let Question::Unavailable { name, reason } = question { Some((name.as_str(), reason.as_str())) } else { None }).collect();
    assert_eq!(left_out.len(), 3, "{left_out:?}");
    assert!(left_out[0].0 == "Survey" && left_out[0].1.contains("opens only in Google Drive"), "{left_out:?}");
    assert!(left_out[1].0 == "Back to Project" && left_out[1].1.contains("go round in a circle"), "a circle ends: {left_out:?}");
    assert!(left_out[2].0 == "Old paper" && left_out[2].1.contains("can no longer open"), "{left_out:?}");
    assert!(!scratch.0.join("Project/Back to Project").exists() && !scratch.0.join("Project/Survey").exists());
    assert_eq!(outcome.skipped, 3);
}

#[test]
fn a_chosen_shortcut_to_its_own_folder_copies_and_stops_inside() {
    let (_google, drive) = google();
    let (scratch, local) = home();
    // Back to Project, chosen in Project, leads to Project itself.
    let back = item(&drive, "my-drive/proj", "s-loop");
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), back)], destination: local, parent: "home".into() };
    let (asked, _) = copied(&job, |question| match question {
        Question::Shortcut { .. } => (Answer::Follow, false),
        Question::Conflict { .. } => (Answer::Rename, false),
        _ => (Answer::Skip, false),
    });
    assert_eq!(read(&scratch, "Back to Project/notes.txt"), "notes", "the chosen shortcut's folder is copied");
    assert_eq!(read(&scratch, "Back to Project/Docs link/d.txt"), "in docs");
    // Met again inside it, the same shortcut is a circle.
    let circles: Vec<&str> = asked.iter().filter_map(|question| if let Question::Unavailable { name, reason } = question { reason.contains("go round in a circle").then_some(name.as_str()) } else { None }).collect();
    assert_eq!(circles, ["Back to Project"], "{asked:?}");
    assert!(!scratch.0.join("Back to Project/Back to Project").exists());
}

#[test]
fn skipping_folder_shortcuts_for_the_rest_asks_once_and_follows_none() {
    let (_google, drive) = google();
    let (scratch, local) = home();
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), item(&drive, "my-drive", "proj"))], destination: local, parent: "home".into() };
    let (asked, _) = copied(&job, |question| match question {
        Question::Shortcut { .. } => (Answer::Skip, true),
        Question::Conflict { .. } => (Answer::Skip, true),
        _ => (Answer::Skip, true),
    });
    assert_eq!(asked.iter().filter(|question| matches!(question, Question::Shortcut { .. })).count(), 1);
    assert!(!scratch.0.join("Project/Docs link").exists());
    assert!(scratch.0.join("Project/notes.txt").is_file());
}

#[test]
fn a_converted_file_meeting_a_taken_name_shows_its_extension() {
    let (_google, drive) = google();
    let (scratch, local) = home();
    std::fs::write(scratch.0.join("Plan.docx"), "mine").unwrap();
    let plan = item(&drive, "my-drive/proj", "plan");
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), plan)], destination: local, parent: "home".into() };
    let (asked, outcome) = copied(&job, |_| (Answer::Skip, false));
    assert!(matches!(&asked[..], [Question::Conflict { name, incoming, .. }] if name == "Plan.docx" && incoming.size.is_none()), "{asked:?}");
    assert_eq!((outcome.skipped, read(&scratch, "Plan.docx")), (1, "mine".to_string()));
}

#[test]
fn drive_files_copy_to_a_paired_server() {
    let (_google, drive) = google();
    let server = BoxBoxServer::start(&[], Behaviour::Works);
    let items = vec![(drive.clone(), item(&drive, "my-drive", "report-b")), (drive.clone(), item(&drive, "my-drive/proj", "plan"))];
    let job = Job { mode: Mode::Copy, items, destination: server.api(), parent: "media".into() };
    let (asked, outcome) = copied(&job, |question| panic!("nothing to ask: {question:?}"));
    assert!(asked.is_empty());
    assert_eq!(outcome.done, 2);
    assert_eq!(server.file("report.txt").as_deref(), Some(&b"B bytes!"[..]));
    assert!(server.file("Plan.docx").is_some_and(|bytes| bytes.starts_with(b"plan as application/vnd.openxmlformats")));
}

#[test]
fn a_folder_staged_for_another_app_keeps_both_names_and_leaves_shortcuts_out() {
    let (_google, drive) = google();
    let scratch = Scratch::new();
    let copied = copy_out(&drive, &item(&drive, "my-drive", "proj"), &scratch.0).unwrap();
    let staged = copied.path.expect("the folder landed");
    assert_eq!(staged, scratch.0.join("Project"));
    let mut inside: Vec<String> = std::fs::read_dir(&staged).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    inside.sort();
    assert_eq!(inside, ["Plan.docx", "notes.txt", "x (copy 1).txt", "x.txt"]);
    assert_eq!(copied.left_out, ["Docs link", "Survey", "Back to Project", "Old paper"], "each one left out is named");
}

#[test]
fn a_folder_for_another_app_fails_when_part_of_it_cannot_be_fetched() {
    let server = FakeServer::start(|request| match (request.path(), request.query("q").as_deref()) {
        ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[entry("p", "Photos", FOLDER, ""), entry("q", "Broken", FOLDER, "")]),
        ("/drive/v3/files", Some("'p' in parents and trashed = false")) => listing(&[sized("kept", "kept.txt", "kept"), sized("lost", "lost.txt", "lost")]),
        ("/drive/v3/files", Some("'q' in parents and trashed = false")) => Reply::status(500, r#"{"error":{"code":500,"message":"Backend Error"}}"#),
        ("/drive/v3/files/kept", _) => Reply::bytes("text/plain", &b"kept"[..]),
        _ => not_found(),
    });
    let (_session, drive) = signed_in(&server);
    // A file that will not download, and a folder that will not list.
    for (id, missing) in [("p", "lost.txt"), ("q", "Broken")] {
        let scratch = Scratch::new();
        let error = copy_out(&drive, &item(&drive, "my-drive", id), &scratch.0).unwrap_err();
        assert!(format!("{error:#}").contains(&format!("“{missing}” could not be copied")), "{error:#}");
    }
}

#[test]
fn a_file_shortcut_adds_its_targets_size_to_the_progress() {
    let server = FakeServer::start(|request| match (request.path(), request.query("alt").as_deref()) {
        ("/drive/v3/files", _) => listing(&[sized("small", "small.txt", "small"), shortcut("s-big", "Big link", "big", "application/octet-stream")]),
        ("/drive/v3/files/small", Some("media")) => Reply::bytes("text/plain", &b"small"[..]),
        ("/drive/v3/files/big", Some("media")) => Reply::bytes("application/octet-stream", vec![1; 300_000]),
        ("/drive/v3/files/big", _) => Reply::json(entry("big", "big.bin", "application/octet-stream", r#","size":"300000""#)),
        _ => not_found(),
    });
    let (_session, drive) = signed_in(&server);
    let (scratch, local) = home();
    let items = ["small", "s-big"].map(|id| (drive.clone(), item(&drive, "my-drive", id))).to_vec();
    let job = Job { mode: Mode::Copy, items, destination: local, parent: "home".into() };
    let progress = crate::progress::Progress::default();
    let measured = progress.scope(|| {
        super::measure(&job);
        progress.total()
    });
    assert_eq!(measured, 5, "the shortcut lists without a size");
    let outcome = progress.scope(|| run(&job, &|question, _| panic!("nothing to ask: {question:?}"))).unwrap();
    assert_eq!(outcome.done, 2);
    assert_eq!(std::fs::metadata(scratch.0.join("Big link.bin")).unwrap().len(), 300_000);
    assert_eq!((progress.done(), progress.total()), (300_005, 300_005), "the bar ends full, not before");
}

#[test]
fn a_shortcut_whose_target_went_since_it_was_looked_up_is_explained() {
    let deleted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gone = deleted.clone();
    let server = FakeServer::start(move |request| match (request.path(), request.query("alt").as_deref()) {
        ("/drive/v3/files", _) => listing(&[shortcut("s-paper", "Paper", "paper", "application/pdf")]),
        _ if gone.load(std::sync::atomic::Ordering::Relaxed) => not_found(),
        ("/drive/v3/files/paper", Some("media")) => Reply::bytes("application/pdf", &b"paper"[..]),
        ("/drive/v3/files/paper", _) => Reply::json(entry("paper", "paper.pdf", "application/pdf", r#","size":"5""#)),
        _ => not_found(),
    });
    let (_session, drive) = signed_in(&server);
    let (scratch, local) = home();
    let paper = item(&drive, "my-drive", "s-paper");
    // Looked up while it was there, as a preview does; then its owner deleted it.
    assert_eq!(drive.resolve(&paper).unwrap().size, 5);
    deleted.store(true, std::sync::atomic::Ordering::Relaxed);
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), paper.clone())], destination: local, parent: "home".into() };
    let (asked, outcome) = copied(&job, |question| match question {
        Question::Unavailable { .. } => (Answer::Skip, false),
        question => panic!("only Skip helps: {question:?}"),
    });
    assert!(matches!(&asked[..], [Question::Unavailable { name, reason }] if name == "Paper" && reason.contains("can no longer open")), "{asked:?}");
    assert_eq!(outcome.skipped, 1);
    assert!(!scratch.0.join("Paper.pdf").exists());
    // What BoxBox knew of the target is gone too, so the next look asks Google.
    let error = drive.resolve(&paper).unwrap_err();
    assert_eq!(crate::api::unavailable(&error), Some(crate::api::Unavailable::BrokenShortcut), "{error:#}");
}

#[test]
fn a_file_shortcut_is_staged_and_copied_with_its_targets_extension() {
    let server = FakeServer::start(|request| match (request.path(), request.query("alt").as_deref()) {
        ("/drive/v3/files", _) => listing(&[shortcut("s-paper", "Paper", "paper", "application/pdf")]),
        ("/drive/v3/files/paper", Some("media")) => Reply::bytes("application/pdf", &b"paper"[..]),
        ("/drive/v3/files/paper", _) => Reply::json(entry("paper", "paper.pdf", "application/pdf", r#","size":"5""#)),
        _ => not_found(),
    });
    let (_session, drive) = signed_in(&server);
    let paper = item(&drive, "my-drive", "s-paper");
    // Its target not looked up yet, as when Open in App is the first thing done with it.
    let staged = crate::media::prepare_file(&drive, &paper).unwrap();
    assert_eq!((staged.file_name().unwrap().to_str().unwrap(), std::fs::read(&staged).unwrap()), ("Paper.pdf", b"paper".to_vec()));
    std::fs::remove_dir_all(staged.parent().unwrap()).unwrap();
    let (scratch, local) = home();
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), paper.clone())], destination: local, parent: "home".into() };
    copied(&job, |question| panic!("nothing to ask: {question:?}"));
    assert_eq!(read(&scratch, "Paper.pdf"), "paper");
    assert_eq!(paper.name, "Paper", "the shortcut keeps its name in the window");
}

#[test]
fn a_disconnected_account_ends_the_transfer_without_asking() {
    let (google, session, drive) = google_with_session();
    let (scratch, local) = home();
    let project = item(&drive, "my-drive", "proj");
    let listed = google.lines().len();
    // Disconnected after the folder was listed, before it is copied.
    session.end();
    let job = Job { mode: Mode::Copy, items: vec![(drive.clone(), project)], destination: local, parent: "home".into() };
    let asked = RefCell::new(Vec::new());
    let error = run(&job, &|question, _| {
        asked.borrow_mut().push(question);
        (Answer::Skip, false)
    })
    .unwrap_err();
    assert!(crate::api::stopped(&error), "{error:#}");
    assert!(error.to_string().contains("disconnected"), "{error:#}");
    assert!(asked.borrow().is_empty(), "nothing to ask about: {:?}", asked.borrow());
    assert_eq!(google.lines().len(), listed, "nothing more reached Google");
    assert!(!scratch.0.join("Project/notes.txt").exists());
}

/// My Drive holding `0` and `after.txt`, where each folder `n` holds only
/// the folder `n + 1`, `LEVELS` deep. Each listing notes its folder's
/// depth and how far down the transfer thread's stack it was asked.
struct Nested {
    listed: std::sync::Mutex<Vec<(usize, usize)>>,
}

impl Nested {
    const LEVELS: usize = 10_000;

    fn folder(depth: usize) -> crate::api::drive::DriveFile {
        crate::api::drive::DriveFile {
            id: format!("d{depth}"),
            name: depth.to_string(),
            mime_type: FOLDER.into(),
            size: None,
            modified: None,
            web_view_link: None,
            thumbnail_link: None,
            owners: Vec::new(),
            parent: None,
            can_download: true,
            shortcut: None,
        }
    }
}

impl crate::api::drive::DriveEngine for Arc<Nested> {
    fn list(&self, folder: &str) -> anyhow::Result<Vec<crate::api::drive::DriveFile>> {
        if folder == "root" {
            let after = crate::api::drive::DriveFile { id: "after".into(), name: "after.txt".into(), mime_type: "text/plain".into(), size: Some(5), ..Nested::folder(0) };
            return Ok(vec![Nested::folder(0), after]);
        }
        let depth: usize = folder.trim_start_matches('d').parse()?;
        let here = 0u8;
        self.listed.lock().unwrap().push((depth, std::ptr::from_ref(&here).addr()));
        Ok((depth + 1 < Nested::LEVELS).then(|| Nested::folder(depth + 1)).into_iter().collect())
    }
    fn get(&self, id: &str) -> anyhow::Result<crate::api::drive::DriveFile> {
        anyhow::bail!("{id} is not looked up: listings brought every folder")
    }
    fn quota(&self) -> anyhow::Result<crate::api::drive::Quota> {
        Ok(crate::api::drive::Quota { limit: None, usage: 0 })
    }
    fn open(&self, id: &str, export: Option<&str>, _: &std::path::Path) -> anyhow::Result<crate::api::drive::Bytes> {
        anyhow::ensure!(id == "after" && export.is_none(), "only after.txt has bytes");
        Ok(crate::api::drive::Bytes::Stream(Box::new(&b"after"[..])))
    }
    fn thumbnail(&self, _: &str, _: u32) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("no thumbnails")
    }
    fn offers(&self) -> crate::api::drive::Offers {
        crate::api::drive::Offers { thumbnails: false, search: false }
    }
    fn shared_with_me(&self) -> anyhow::Result<Vec<crate::api::drive::DriveFile>> {
        Ok(Vec::new())
    }
    fn search(&self, _: &crate::api::drive::search::Query, _: Option<&str>) -> anyhow::Result<crate::api::drive::search::Page> {
        anyhow::bail!("no search")
    }
}

#[test]
fn a_folder_nested_ten_thousand_deep_stops_at_the_cap_and_the_copy_goes_on() {
    let nested = Arc::new(Nested { listed: std::sync::Mutex::default() });
    let drive = Arc::new(Api::google_drive("nested".into(), "ann@example.com".into(), Box::new(nested.clone())));
    let (scratch, local) = home();
    let items = drive.list("my-drive").unwrap().into_iter().map(|item| (drive.clone(), item)).collect();
    let job = Job { mode: Mode::Copy, items, destination: local, parent: "home".into() };
    // On a thread with the stack a transfer's own thread gets.
    let walked = std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(move || {
        let asked = RefCell::new(Vec::new());
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            (Answer::Skip, false)
        };
        let mut walk = super::Run { job: &job, ask: &ask, policy: super::Policy::default(), outcome: super::Outcome::default(), fat: false, walking: Vec::new() };
        for (source, item) in &job.items {
            walk.put(source, item, &job.parent, true).unwrap();
        }
        assert!(walk.walking.is_empty(), "every level was left: {}", walk.walking.len());
        let outcome = walk.outcome;
        (asked.into_inner(), outcome)
    });
    let (asked, outcome) = walked.unwrap().join().expect("the walk kept within its stack");
    let reason = "It is nested too deeply to copy, more than 256 folders down.";
    assert!(matches!(&asked[..], [Question::Unavailable { name, reason: said }] if name == "256" && said == reason), "{asked:?}");
    assert_eq!((outcome.done, outcome.skipped), (256 + 1, 1), "256 folders and after.txt");
    let deepest: std::path::PathBuf = (0..256).map(|depth| depth.to_string()).collect();
    assert!(scratch.0.join(&deepest).is_dir() && std::fs::read_dir(scratch.0.join(&deepest)).unwrap().next().is_none(), "the 256th folder arrives empty");
    assert_eq!(read(&scratch, "after.txt"), "after", "the copy went on past the folder it stopped");

    // 256 listings of 10,000, so at most 256 are held, each dropped as its level returns.
    let listed = nested.listed.lock().unwrap();
    assert_eq!(listed.iter().map(|(depth, _)| *depth).collect::<Vec<_>>(), (0..256).collect::<Vec<_>>());
    let per_level = listed[0].1.abs_diff(listed[255].1) / 255;
    eprintln!("the walk takes {per_level} bytes of stack a level, {} KiB at the cap", per_level * 256 / 1024);
    assert!(per_level * 256 < 1024 * 1024, "{per_level} bytes a level leave too little of a 2 MiB stack");
}

/// My Drive holding `small.txt` and the Doc `Plan`, whose export arrives in
/// three 1 MiB chunks with no size known ahead. Each read of the export
/// notes how far the transfer's progress reads at that moment.
struct Exporting {
    progress: crate::progress::Progress,
    seen: std::sync::Mutex<Vec<crate::progress::Reading>>,
}

const EXPORTED: usize = 3 << 20;

struct Sampled {
    engine: Arc<Exporting>,
    left: usize,
}

impl std::io::Read for Sampled {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.engine.seen.lock().unwrap().push(self.engine.progress.reading());
        let chunk = self.left.min(buffer.len()).min(1 << 20);
        buffer[..chunk].fill(7);
        self.left -= chunk;
        Ok(chunk)
    }
}

impl crate::api::drive::DriveEngine for Arc<Exporting> {
    fn list(&self, _: &str) -> anyhow::Result<Vec<crate::api::drive::DriveFile>> {
        let small = crate::api::drive::DriveFile { id: "small".into(), name: "small.txt".into(), mime_type: "text/plain".into(), size: Some(5), ..Nested::folder(0) };
        let plan = crate::api::drive::DriveFile { id: "plan".into(), name: "Plan".into(), mime_type: "application/vnd.google-apps.document".into(), ..Nested::folder(0) };
        Ok(vec![small, plan])
    }
    fn get(&self, id: &str) -> anyhow::Result<crate::api::drive::DriveFile> {
        anyhow::bail!("{id} is not looked up")
    }
    fn quota(&self) -> anyhow::Result<crate::api::drive::Quota> {
        Ok(crate::api::drive::Quota { limit: None, usage: 0 })
    }
    fn open(&self, id: &str, export: Option<&str>, _: &std::path::Path) -> anyhow::Result<crate::api::drive::Bytes> {
        match (id, export) {
            ("small", None) => Ok(crate::api::drive::Bytes::Stream(Box::new(&b"small"[..]))),
            ("plan", Some(_)) => Ok(crate::api::drive::Bytes::Stream(Box::new(Sampled { engine: self.clone(), left: EXPORTED }))),
            _ => anyhow::bail!("{id} has no such bytes"),
        }
    }
    fn thumbnail(&self, _: &str, _: u32) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("no thumbnails")
    }
    fn offers(&self) -> crate::api::drive::Offers {
        crate::api::drive::Offers { thumbnails: false, search: false }
    }
    fn shared_with_me(&self) -> anyhow::Result<Vec<crate::api::drive::DriveFile>> {
        Ok(Vec::new())
    }
    fn search(&self, _: &crate::api::drive::search::Query, _: Option<&str>) -> anyhow::Result<crate::api::drive::search::Page> {
        anyhow::bail!("no search")
    }
}

#[test]
fn a_converted_doc_shows_bytes_so_far_and_never_reads_as_finished_early() {
    use crate::progress::{Progress, Reading};
    // The Doc alone, then after small.txt, then to a paired server.
    for (ids, to_server) in [(&["plan"][..], false), (&["small", "plan"][..], false), (&["plan"][..], true)] {
        let progress = Progress::default();
        let engine = Arc::new(Exporting { progress: progress.clone(), seen: std::sync::Mutex::default() });
        let drive = Arc::new(Api::google_drive("exports".into(), "ann@example.com".into(), Box::new(engine.clone())));
        let (scratch, local) = home();
        let server = BoxBoxServer::start(&[], Behaviour::Works);
        let (destination, parent) = if to_server { (server.api(), "media") } else { (local, "home") };
        let items = ids.iter().map(|id| (drive.clone(), item(&drive, "my-drive", id))).collect();
        let job = Job { mode: Mode::Copy, items, destination, parent: parent.into() };
        let outcome = progress.scope(|| {
            super::measure(&job);
            run(&job, &|question, _| panic!("nothing to ask: {question:?}"))
        });
        assert_eq!(outcome.unwrap().done, ids.len());
        let seen = engine.seen.lock().unwrap();
        assert_eq!(seen.len(), 4, "three chunks and the end");
        assert!(seen.iter().all(|reading| reading.percent().is_none_or(|percent| percent < 100.)), "{ids:?} to the server {to_server}: {seen:?}");
        let mib = 1 << 20;
        match (ids.len(), to_server) {
            // Nothing of a known size: only the bytes so far, with no share to show.
            (1, false) => {
                assert_eq!(seen[..], [Reading::SoFar(0), Reading::SoFar(mib), Reading::SoFar(2 * mib), Reading::SoFar(3 * mib)]);
                assert_eq!((progress.reading(), progress.reading().percent()), (Reading::SoFar(3 * mib), None));
                assert_eq!(std::fs::metadata(scratch.0.join("Plan.docx")).unwrap().len(), 3 * mib);
            }
            // small.txt's 5 bytes are all done while the Doc is still to come: not 100%.
            (2, false) => {
                assert_eq!(seen[..2], [Reading::Measured { done: 5, total: 5, so_far: Some(0) }, Reading::Measured { done: 5, total: 5, so_far: Some(mib) }]);
                assert_eq!(seen[0].percent(), Some(99.));
            }
            // The upload counts the staged Doc, so the share ends full only once it is sent.
            _ => {
                assert_eq!(progress.reading(), Reading::Measured { done: 3 * mib, total: 3 * mib, so_far: None });
                assert!(server.file("Plan.docx").is_some_and(|bytes| bytes.len() == EXPORTED));
            }
        }
    }
}
