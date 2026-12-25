//! Copies and moves into Google Drive through the normal transfer: a folder
//! made by ID with what it holds, each answer to a taken name, a failed file
//! retried alone, and a move that removes its original only once Drive
//! confirmed what arrived.

use std::cell::RefCell;
use std::fs;
use std::sync::Arc;

use super::{run, Answer, Job, KeepBoth, Mode, Outcome, Question};
use crate::api::drive::files_test::Scratch;
use crate::api::{Api, Replace};
use crate::google::fake_drive::{FakeDrive, Stored, FOLDER};
use crate::google::oauth::AccessToken;
use crate::google::{session, Endpoints, Scope};
use crate::progress::Progress;

/// A Google account that may add files, on a fake Drive.
fn google() -> (FakeDrive, Arc<Api>) {
    let drive = FakeDrive::start();
    let session = session::signed_in(Endpoints::fake(&drive.server.url), "refresh", Some(AccessToken::test("token", Scope::Write)));
    let engine = crate::google::drive::DriveV3::new(Arc::new(session));
    (drive, Arc::new(Api::google_drive("drive-1".into(), "ann@example.com".into(), Box::new(engine))))
}

/// This computer's home, holding `files`; names ending in `/` are folders.
fn home(files: &[&str]) -> (Scratch, Arc<Api>) {
    let scratch = Scratch::new();
    for file in files {
        let path = scratch.0.join(file);
        match file.strip_suffix('/') {
            Some(_) => fs::create_dir_all(&path).unwrap(),
            None => {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, format!("new {file}")).unwrap();
            }
        }
    }
    let api = Arc::new(Api::local_with_root(scratch.0.clone()).unwrap());
    (scratch, api)
}

fn job(local: &Arc<Api>, mode: Mode, paths: &[&str], drive: &Arc<Api>, parent: &str) -> Job {
    let items = paths.iter().map(|path| (local.clone(), local.stat(&format!("home/{path}")).unwrap())).collect();
    Job { mode, items, destination: drive.clone(), parent: parent.into() }
}

/// Runs `job` in a progress scope, answering with `answer`; the questions and the outcome.
fn copied(job: &Job, answer: impl Fn(&Question) -> (Answer, bool)) -> (Vec<Question>, Outcome) {
    let asked = RefCell::new(Vec::new());
    let ask = |question: Question, _| {
        let reply = answer(&question);
        asked.borrow_mut().push(question);
        reply
    };
    let outcome = Progress::default().scope(|| {
        super::measure(job);
        run(job, &ask).unwrap()
    });
    (asked.into_inner(), outcome)
}

fn bytes(file: &Stored) -> String {
    String::from_utf8(file.bytes.clone().unwrap_or_default()).unwrap()
}

fn uploads(drive: &FakeDrive) -> usize {
    drive.server.with_requests(|requests| requests.iter().filter(|request| request.path().starts_with("/upload/")).count())
}

#[test]
fn a_folder_arrives_with_everything_in_it() {
    let (drive, api) = google();
    let (_scratch, local) = home(&["album/cover.jpg", "album/song.flac", "album/extras/notes.txt", "album/empty/"]);
    let (asked, outcome) = copied(&job(&local, Mode::Copy, &["album"], &api, "my-drive"), |question| panic!("nothing to ask: {question:?}"));
    assert!(asked.is_empty());
    assert_eq!(outcome.skipped, 0);
    let albums = drive.named("root", "album");
    let [album] = &albums[..] else { panic!("one album folder: {albums:?}") };
    assert_eq!(album.mime_type, FOLDER);
    let mut inside: Vec<String> = drive.files().into_iter().filter(|file| file.parent == album.id).map(|file| file.name).collect();
    inside.sort();
    assert_eq!(inside, ["cover.jpg", "empty", "extras", "song.flac"]);
    let extras = &drive.named(&album.id, "extras")[0];
    assert_eq!(bytes(&drive.named(&extras.id, "notes.txt")[0]), "new album/extras/notes.txt");
    assert_eq!(bytes(&drive.named(&album.id, "cover.jpg")[0]), "new album/cover.jpg");
}

/// My Drive holds `a.txt` and the folder `docs` with `old.txt`; this
/// computer has its own `a.txt` and `docs/new.txt`.
fn taken() -> (FakeDrive, Arc<Api>, Scratch, Arc<Api>, String) {
    let (drive, api) = google();
    drive.add_file("root", "a.txt", b"old a.txt");
    let docs = drive.add_folder("root", "docs");
    drive.add_file(&docs, "old.txt", b"old");
    let (scratch, local) = home(&["a.txt", "docs/new.txt"]);
    (drive, api, scratch, local, docs)
}

#[test]
fn a_taken_file_name_asks_and_skip_sends_nothing() {
    let (drive, api, _scratch, local, _) = taken();
    let (asked, outcome) = copied(&job(&local, Mode::Copy, &["a.txt"], &api, "my-drive"), |_| (Answer::Skip, false));
    let [Question::Conflict { name, keep_both, replace, existing, .. }] = &asked[..] else { panic!("one question: {asked:?}") };
    assert_eq!((name.as_str(), keep_both, *replace, existing.size), ("a.txt", &KeepBoth::SameName, Some(Replace::NewVersion), Some(9)));
    assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
    assert_eq!(drive.named("root", "a.txt").iter().map(bytes).collect::<Vec<_>>(), ["old a.txt"]);
    assert_eq!(uploads(&drive), 0);
}

#[test]
fn keep_both_adds_a_second_file_with_the_same_name() {
    let (drive, api, _scratch, local, _) = taken();
    let (asked, outcome) = copied(&job(&local, Mode::Copy, &["a.txt"], &api, "my-drive"), |_| (Answer::Rename, false));
    assert_eq!((asked.len(), outcome), (1, Outcome { done: 1, skipped: 0, kept: Vec::new() }));
    let mut both: Vec<String> = drive.named("root", "a.txt").iter().map(bytes).collect();
    both.sort();
    assert_eq!(both, ["new a.txt", "old a.txt"], "Drive keeps the name, and the hints tell them apart");
}

#[test]
fn replace_uploads_a_new_version_of_the_file_there() {
    let (drive, api, _scratch, local, _) = taken();
    let before = drive.named("root", "a.txt")[0].id.clone();
    let (_, outcome) = copied(&job(&local, Mode::Copy, &["a.txt"], &api, "my-drive"), |_| (Answer::Replace, false));
    assert_eq!(outcome, Outcome { done: 1, skipped: 0, kept: Vec::new() });
    let files = drive.named("root", "a.txt");
    let [file] = &files[..] else { panic!("still one a.txt: {files:?}") };
    assert_eq!((file.id.as_str(), bytes(file).as_str(), file.versions), (before.as_str(), "new a.txt", 2));
    drive.server.with_requests(|requests| assert!(requests.iter().all(|request| request.method != "DELETE"), "nothing in Drive is deleted"));
}

#[test]
fn merge_puts_a_folder_inside_the_one_there_and_keep_both_adds_another() {
    let (drive, api, _scratch, local, docs) = taken();
    let (asked, _) = copied(&job(&local, Mode::Copy, &["docs"], &api, "my-drive"), |_| (Answer::Merge, false));
    let [Question::Conflict { keep_both, replace, .. }] = &asked[..] else { panic!("one question: {asked:?}") };
    assert_eq!((keep_both, *replace), (&KeepBoth::SameName, None), "a Drive folder is merged or kept, never replaced");
    let mut inside: Vec<String> = drive.files().into_iter().filter(|file| file.parent == docs).map(|file| file.name).collect();
    inside.sort();
    assert_eq!(inside, ["new.txt", "old.txt"]);
    assert_eq!(drive.named("root", "docs").len(), 1);

    let (_, outcome) = copied(&job(&local, Mode::Copy, &["docs"], &api, "my-drive"), |_| (Answer::Rename, false));
    assert_eq!(outcome.skipped, 0);
    let folders = drive.named("root", "docs");
    assert_eq!(folders.len(), 2, "a second docs folder");
    let second = folders.iter().find(|folder| folder.id != docs).unwrap();
    assert_eq!(drive.files().into_iter().filter(|file| file.parent == second.id).map(|file| file.name).collect::<Vec<_>>(), ["new.txt"]);
}

#[test]
fn a_file_and_a_folder_with_one_name_do_not_meet_and_a_document_is_not_replaced() {
    let (drive, api) = google();
    drive.add_folder("root", "notes");
    drive.add("root", "Plan", "application/vnd.google-apps.document", None);
    let (_scratch, local) = home(&["notes", "Plan"]);
    let (asked, outcome) = copied(&job(&local, Mode::Copy, &["notes", "Plan"], &api, "my-drive"), |_| (Answer::Rename, true));
    // The file `notes` goes in beside the folder; the Doc named Plan asks, without Replace.
    let [Question::Conflict { name, replace, keep_both, .. }] = &asked[..] else { panic!("one question: {asked:?}") };
    assert_eq!((name.as_str(), *replace, keep_both), ("Plan", None, &KeepBoth::SameName));
    assert_eq!(outcome.done, 2);
    assert_eq!(drive.named("root", "notes").len(), 2);
}

#[test]
fn a_kept_replace_asks_again_where_replace_is_not_offered() {
    let (drive, api) = google();
    drive.add_file("root", "a.txt", b"old");
    drive.add("root", "b", "application/vnd.google-apps.document", None);
    let (_scratch, local) = home(&["a.txt", "b"]);
    let (asked, _) = copied(&job(&local, Mode::Copy, &["a.txt", "b"], &api, "my-drive"), |question| match question {
        Question::Conflict { replace: Some(_), .. } => (Answer::Replace, true),
        _ => (Answer::Skip, false),
    });
    assert_eq!(asked.len(), 2, "the Doc is asked about, not replaced: {asked:?}");
    assert_eq!(drive.named("root", "b")[0].bytes, None);
}

#[test]
fn a_move_removes_the_original_only_once_drive_confirmed_it() {
    let (drive, api) = google();
    let (scratch, local) = home(&["a.txt", "b.txt"]);
    let (asked, outcome) = copied(&job(&local, Mode::Move, &["a.txt"], &api, "my-drive"), |question| panic!("nothing to ask: {question:?}"));
    assert_eq!((asked.len(), outcome.done), (0, 1));
    assert_eq!(bytes(&drive.named("root", "a.txt")[0]), "new a.txt");
    assert!(!scratch.0.join("a.txt").exists());
    assert!(scratch.0.join(".local/share/Trash/files/a.txt").is_file(), "the original is in Trash");

    // Drive holds other bytes than were sent: the original stays.
    drive.faults(|faults| faults.corrupt = true);
    let (asked, outcome) = copied(&job(&local, Mode::Move, &["b.txt"], &api, "my-drive"), |_| (Answer::Skip, false));
    assert!(matches!(&asked[..], [Question::Failed { error, .. }] if error.contains("different copy")), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
    assert_eq!(fs::read_to_string(scratch.0.join("b.txt")).unwrap(), "new b.txt");
}

#[test]
fn a_folder_moved_in_leaves_only_once_everything_in_it_arrived() {
    let (drive, api) = google();
    let (scratch, local) = home(&["docs/a.txt", "docs/b.txt"]);
    drive.faults(|faults| faults.corrupt = true);
    let (_, outcome) = copied(&job(&local, Mode::Move, &["docs"], &api, "my-drive"), |_| (Answer::Skip, false));
    assert_eq!(outcome.skipped, 2);
    assert!(scratch.0.join("docs/a.txt").is_file() && scratch.0.join("docs/b.txt").is_file());
    drive.faults(|faults| faults.corrupt = false);
    let (_, outcome) = copied(&job(&local, Mode::Move, &["docs"], &api, "my-drive"), |_| (Answer::Rename, false));
    assert_eq!(outcome.skipped, 0);
    assert!(!scratch.0.join("docs").exists());
}

#[test]
fn a_failed_file_in_a_folder_is_tried_again_alone() {
    let (drive, api) = google();
    let (scratch, local) = home(&["album/big.bin", "album/b.txt"]);
    fs::write(scratch.0.join("album/big.bin"), vec![7; 6 * 1024 * 1024]).unwrap();
    // Google answers every try at big.bin's first chunk with 503 until the tries run out.
    drive.faults(|faults| faults.failing_chunks = 8);
    let (asked, outcome) = copied(&job(&local, Mode::Copy, &["album"], &api, "my-drive"), |question| {
        assert!(matches!(question, Question::Failed { name, .. } if name == "big.bin"), "{question:?}");
        (Answer::Retry, false)
    });
    assert_eq!((asked.len(), outcome.skipped), (1, 0));
    let albums = drive.named("root", "album");
    assert_eq!(albums.len(), 1, "the folder is made once");
    let mut inside: Vec<String> = drive.files().into_iter().filter(|file| file.parent == albums[0].id).map(|file| file.name).collect();
    inside.sort();
    assert_eq!(inside, ["b.txt", "big.bin"]);
    assert_eq!(drive.named(&albums[0].id, "big.bin")[0].bytes.as_ref().map(Vec::len), Some(6 * 1024 * 1024));
}
