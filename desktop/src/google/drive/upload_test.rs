//! Uploads to a fake Google Drive that keeps what it is sent: one request
//! for a small file, 8 MiB chunks for a large one that resume after a cut
//! connection or a 503 and give up on chunks Google never takes, a cancel
//! that ends the session, a create whose answer was lost found rather than
//! made twice, new versions, and a copy Drive holds differently refused.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::DriveV3;
use crate::api::drive::files_test::Scratch;
use crate::api::drive::{DriveEngine, UploadTo};
use crate::api::Upload;
use crate::google::fake_drive::{FakeDrive, FOLDER};
use crate::google::oauth::AccessToken;
use crate::google::{session, Endpoints, Scope};
use crate::progress::Progress;

const MIB: usize = 1024 * 1024;

fn engine(drive: &FakeDrive, scope: Scope) -> DriveV3 {
    let session = session::signed_in(Endpoints::fake(&drive.server.url), "refresh", Some(AccessToken::test("token", scope)));
    DriveV3::new(Arc::new(session))
}

/// Bytes that differ along their length, so a chunk in the wrong place shows.
fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index % 251) as u8 ^ (index / 4093) as u8).collect()
}

fn local(scratch: &Scratch, name: &str, bytes: &[u8]) -> PathBuf {
    let path = scratch.0.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn into_root(name: &str) -> UploadTo<'_> {
    UploadTo::New { parent: "root", name }
}

/// Each chunk's `Content-Range`, and the questions about what arrived.
fn ranges(drive: &FakeDrive) -> Vec<String> {
    drive.server.with_requests(|requests| requests.iter().filter(|request| request.method == "PUT").map(|request| request.header("content-range").unwrap_or_default().to_string()).collect())
}

#[test]
fn only_a_sign_in_that_may_write_takes_uploads() {
    let drive = FakeDrive::start();
    assert_eq!(engine(&drive, Scope::Read).offers().upload, Upload::AfterConsent);
    assert_eq!(engine(&drive, Scope::Write).offers().upload, Upload::Yes);
}

#[test]
fn a_small_file_goes_in_one_request_with_the_folder_it_goes_into() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let folder = drive.add_folder("root", "Docs");
    let made = engine(&drive, Scope::Write).upload(&local(&scratch, "notes.txt", b"hello"), UploadTo::New { parent: &folder, name: "notes.txt" }).unwrap();
    assert_eq!((made.name.as_str(), made.size), ("notes.txt", Some(5)));
    let stored = drive.named(&folder, "notes.txt");
    assert_eq!((stored.len(), stored[0].id.as_str(), stored[0].bytes.as_deref()), (1, made.id.as_str(), Some(&b"hello"[..])));
    drive.server.with_requests(|requests| {
        let paths: Vec<String> = requests.iter().map(|request| format!("{} {}", request.method, request.path())).collect();
        assert_eq!(paths, ["GET /drive/v3/files/generateIds", "POST /upload/drive/v3/files"]);
        let upload = &requests[1];
        assert_eq!((upload.query("uploadType").as_deref(), upload.header("authorization")), (Some("multipart"), Some("Bearer token")));
        assert!(upload.header("content-type").unwrap().starts_with("multipart/related; boundary="));
        let body = String::from_utf8_lossy(&upload.body);
        assert!(body.contains(&format!(r#""parents":["{folder}"]"#)) && body.contains(&format!(r#""id":"{}""#, made.id)), "the ID Google gave ahead: {body}");
    });
}

#[test]
fn a_large_file_goes_in_8_mib_chunks_without_the_token() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let bytes = pattern(17 * MIB + 5);
    let progress = Progress::default();
    let made = progress.scope(|| engine(&drive, Scope::Write).upload(&local(&scratch, "film.mkv", &bytes), into_root("film.mkv"))).unwrap();
    assert_eq!(drive.named("root", "film.mkv")[0].bytes.as_deref(), Some(&bytes[..]));
    assert_eq!(made.size, Some(bytes.len() as u64));
    let total = bytes.len();
    assert_eq!(ranges(&drive), [format!("bytes 0-{}/{total}", 8 * MIB - 1), format!("bytes {}-{}/{total}", 8 * MIB, 16 * MIB - 1), format!("bytes {}-{}/{total}", 16 * MIB, total - 1)]);
    drive.server.with_requests(|requests| {
        let start = requests.iter().find(|request| request.method == "POST").unwrap();
        assert_eq!((start.query("uploadType").as_deref(), start.header("x-upload-content-length")), (Some("resumable"), Some(total.to_string().as_str())));
        assert!(start.header("authorization").is_some());
        assert!(requests.iter().filter(|request| request.method == "PUT").all(|request| request.header("authorization").is_none()), "the session's address is its own credential");
    });
    assert_eq!(progress.done(), total as u64);
}

#[test]
fn a_chunk_cut_off_part_way_goes_on_from_what_google_holds() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    // The network drops 1 MiB into the second chunk.
    drive.faults(|faults| faults.cut_chunk = Some((8 * MIB as u64, MIB)));
    let bytes = pattern(17 * MIB);
    let progress = Progress::default();
    progress.scope(|| engine(&drive, Scope::Write).upload(&local(&scratch, "film.mkv", &bytes), into_root("film.mkv"))).unwrap();
    let stored = drive.named("root", "film.mkv");
    assert_eq!((stored.len(), stored[0].bytes.as_deref() == Some(&bytes[..])), (1, true), "one whole file");
    let total = bytes.len();
    assert_eq!(
        ranges(&drive),
        [
            format!("bytes 0-{}/{total}", 8 * MIB - 1),
            format!("bytes {}-{}/{total}", 8 * MIB, 16 * MIB - 1),
            format!("bytes */{total}"),
            // From where Google said it was, not from the chunk's start.
            format!("bytes {}-{}/{total}", 9 * MIB, 17 * MIB - 1),
        ]
    );
    assert_eq!(progress.done(), total as u64, "bytes sent twice count once");
}

#[test]
fn a_503_is_tried_again_and_the_upload_goes_on() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    drive.faults(|faults| {
        faults.failing_chunks = 2;
        faults.failing_creates = 1;
    });
    let bytes = pattern(9 * MIB);
    let uploads = engine(&drive, Scope::Write);
    uploads.upload(&local(&scratch, "big.bin", &bytes), into_root("big.bin")).unwrap();
    assert_eq!(drive.named("root", "big.bin")[0].bytes.as_deref(), Some(&bytes[..]));
    let total = bytes.len();
    assert_eq!(ranges(&drive)[..3], [format!("bytes 0-{}/{total}", 8 * MIB - 1), format!("bytes */{total}"), format!("bytes 0-{}/{total}", 8 * MIB - 1)], "asked, then sent again");
    // A small file's single request is tried again too.
    uploads.upload(&local(&scratch, "small.txt", b"tiny"), into_root("small.txt")).unwrap();
    assert_eq!(drive.named("root", "small.txt").len(), 1);
}

#[test]
fn chunks_google_answers_without_taking_end_the_upload_after_the_tries_run_out() {
    let scratch = Scratch::new();
    let bytes = pattern(17 * MIB);
    // No `Range` before any byte lands, then an unchanged one after the first chunk.
    for from in [0, 8 * MIB as u64] {
        let drive = FakeDrive::start();
        drive.faults(|faults| faults.stalled = Some((from, usize::MAX)));
        let started = Instant::now();
        let error = engine(&drive, Scope::Write).upload(&local(&scratch, "film.mkv", &bytes), into_root("film.mkv")).err().expect("given up");
        assert_eq!(error.to_string(), "Google Drive stopped accepting this upload.");
        let stalled = ranges(&drive).into_iter().filter(|range| range.starts_with(&format!("bytes {from}-"))).count();
        assert_eq!(stalled, 8, "as many tries as after network errors: {:?}", ranges(&drive));
        // Test waits double from 5 ms to 40 ms, and none follows the last try.
        assert!(started.elapsed() >= Duration::from_millis(5 + 10 + 20 + 4 * 40), "it waited between tries");
        assert_eq!(drive.abandoned().len(), 1, "the session is ended at Google");
        assert!(drive.named("root", "film.mkv").is_empty());
    }
    // A while without progress slows the upload but does not end it.
    let drive = FakeDrive::start();
    drive.faults(|faults| faults.stalled = Some((8 * MIB as u64, 3)));
    engine(&drive, Scope::Write).upload(&local(&scratch, "film.mkv", &bytes), into_root("film.mkv")).unwrap();
    assert_eq!(drive.named("root", "film.mkv")[0].bytes.as_deref(), Some(&bytes[..]));
    assert_eq!(ranges(&drive).len(), 6, "the first chunk, the second four times, the last");
}

#[test]
fn cancelling_ends_the_session_and_makes_nothing() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let progress = Progress::default();
    let cancel = progress.clone();
    drive.faults(|faults| faults.on_chunk = Some(Box::new(move |_| cancel.cancel())));
    let bytes = pattern(20 * MIB);
    let error = progress.scope(|| engine(&drive, Scope::Write).upload(&local(&scratch, "big.bin", &bytes), into_root("big.bin"))).err().expect("cancelled");
    assert_eq!(error.to_string(), "Cancelled");
    assert_eq!(ranges(&drive).len(), 1, "nothing is sent after the cancel");
    assert_eq!(drive.abandoned().len(), 1, "the session is ended at Google");
    assert_eq!(drive.open_sessions(), 0);
    assert!(drive.named("root", "big.bin").is_empty());
}

#[test]
fn a_disconnect_mid_upload_sends_nothing_more() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let session = Arc::new(session::signed_in(Endpoints::fake(&drive.server.url), "refresh", Some(AccessToken::test("token", Scope::Write))));
    let ending = session.clone();
    drive.faults(|faults| {
        faults.on_chunk = Some(Box::new(move |_| {
            ending.end();
        }))
    });
    let error = DriveV3::new(session).upload(&local(&scratch, "big.bin", &pattern(20 * MIB)), into_root("big.bin")).err().expect("stopped");
    assert!(crate::api::stopped(&error), "the transfer ends without asking: {error:#}");
    assert_eq!(ranges(&drive).len(), 1, "no chunk after the disconnect");
    assert!(drive.abandoned().is_empty(), "nor anything else");
    assert!(drive.named("root", "big.bin").is_empty());
}

#[test]
fn an_answer_cut_short_after_the_last_chunk_is_asked_for_again() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    drive.faults(|faults| faults.cut_last_answer = true);
    let bytes = pattern(9 * MIB);
    let made = engine(&drive, Scope::Write).upload(&local(&scratch, "big.bin", &bytes), into_root("big.bin")).unwrap();
    let stored = drive.named("root", "big.bin");
    assert_eq!((stored.len(), stored[0].id.as_str()), (1, made.id.as_str()), "one file, no second upload");
    assert_eq!(ranges(&drive).last().map(String::as_str), Some(format!("bytes */{}", bytes.len()).as_str()));
}

#[test]
fn a_create_whose_answer_was_lost_is_found_rather_than_made_twice() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let uploads = engine(&drive, Scope::Write);
    drive.faults(|faults| faults.lost_answers = 2);
    let folder = uploads.create_folder("root", "Docs").unwrap();
    let file = uploads.upload(&local(&scratch, "a.txt", b"bytes"), into_root("a.txt")).unwrap();
    let folders = drive.named("root", "Docs");
    assert_eq!((folders.len(), folders[0].id.as_str(), folders[0].mime_type.as_str()), (1, folder.id.as_str(), FOLDER));
    assert_eq!(drive.named("root", "a.txt").len(), 1);
    assert_eq!(file.size, Some(5));
    drive.server.with_requests(|requests| {
        let retried = requests.iter().filter(|request| request.path() == format!("/drive/v3/files/{}", folder.id)).count();
        assert_eq!(retried, 1, "the second try found the ID taken and looked it up");
    });
}

#[test]
fn a_new_version_keeps_the_file_and_its_id() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let uploads = engine(&drive, Scope::Write);
    let small = drive.add_file("root", "a.txt", b"old");
    let large = drive.add_file("root", "b.bin", b"old");
    let made = uploads.upload(&local(&scratch, "a.txt", b"newer"), UploadTo::Version { id: &small }).unwrap();
    let bytes = pattern(6 * MIB);
    uploads.upload(&local(&scratch, "b.bin", &bytes), UploadTo::Version { id: &large }).unwrap();
    assert_eq!(made.id, small);
    let files = drive.files();
    assert_eq!(files.len(), 2, "no file was added");
    assert_eq!((files[0].bytes.as_deref(), files[0].versions), (Some(&b"newer"[..]), 2));
    assert_eq!((files[1].bytes.as_deref() == Some(&bytes[..]), files[1].versions), (true, 2));
    drive.server.with_requests(|requests| {
        let starts: Vec<String> = requests.iter().filter(|request| request.method == "PATCH").map(|request| format!("{} {}", request.path(), request.query("uploadType").unwrap())).collect();
        assert_eq!(starts, [format!("/upload/drive/v3/files/{small} multipart"), format!("/upload/drive/v3/files/{large} resumable")]);
    });
}

#[test]
fn a_lost_answer_on_a_small_new_version_checks_drive_instead_of_uploading_twice() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    let uploads = engine(&drive, Scope::Write);
    let small = drive.add_file("root", "a.txt", b"old");
    drive.faults(|faults| faults.lost_answers = 1);
    let made = uploads.upload(&local(&scratch, "a.txt", b"newer"), UploadTo::Version { id: &small }).unwrap();
    assert_eq!((made.id.as_str(), made.size), (small.as_str(), Some(5)));
    let files = drive.files();
    assert_eq!((files[0].bytes.as_deref(), files[0].versions), (Some(&b"newer"[..]), 2), "no duplicate revision");
    drive.server.with_requests(|requests| {
        let patches = requests.iter().filter(|request| request.method == "PATCH").count();
        let checks = requests.iter().filter(|request| request.method == "GET" && request.path() == format!("/drive/v3/files/{small}")).count();
        assert_eq!((patches, checks), (1, 1), "checked Drive instead of resending PATCH");
    });
}

#[test]
fn a_copy_drive_holds_differently_is_not_counted_as_uploaded() {
    let (drive, scratch) = (FakeDrive::start(), Scratch::new());
    drive.faults(|faults| faults.corrupt = true);
    let error = engine(&drive, Scope::Write).upload(&local(&scratch, "a.txt", b"bytes"), into_root("a.txt")).err().expect("not confirmed");
    assert!(error.to_string().contains("different copy"), "{error}");
}

#[test]
fn items_are_found_by_their_exact_name() {
    let drive = FakeDrive::start();
    let name = r"O'Brien \ notes.txt";
    let id = drive.add_file("root", name, b"x");
    drive.add_file("root", "O'Brien notes.txt", b"y");
    let found = engine(&drive, Scope::Read).named("root", name).unwrap();
    assert_eq!(found.into_iter().map(|file| file.id).collect::<Vec<_>>(), [id]);
    drive.server.with_requests(|requests| assert_eq!(requests[0].query("q").as_deref(), Some(r"'root' in parents and name = 'O\'Brien \\ notes.txt' and trashed = false")));
}
