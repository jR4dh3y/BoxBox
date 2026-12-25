//! The bucket provider against the fake S3 server: prefixes as folders
//! inside the connection's folder, hostile keys left out or shown safely,
//! uploads and downloads byte for byte, folders, renames and deletions
//! made of keys, and moves, inside the bucket or out of it, that keep an
//! original another app changed.

use std::path::Path;
use std::sync::Arc;

use super::ROOT;
use crate::api::{Api, FileInfo, ProviderId, Purpose};
use crate::transfer::{Answer, Job, Mode, Outcome, Question};
use crate::s3::fake::{FakeS3, Meanwhile};
use crate::s3::service::Style;

/// The fake's bucket as a provider showing its `shared` folder.
fn bucket(fake: &FakeS3) -> Arc<Api> {
    Arc::new(Api::bucket("b1".into(), fake.client(Style::Path).with_part_size(4), "shared"))
}

fn listed(api: &Api, path: &str) -> Vec<(String, String, bool)> {
    let mut items: Vec<_> = api.list(path).unwrap().into_iter().map(|item| (item.name, item.path, item.is_dir)).collect();
    items.sort();
    items
}

fn entry(name: &str, path: &str, folder: bool) -> (String, String, bool) {
    (name.into(), path.into(), folder)
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("boxbox-bucket-test-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn prefixes_are_folders_and_keys_are_paths_inside_the_connections_folder() {
    let fake = FakeS3::start();
    for key in ["shared/2024/", "shared/2024/a.jpg", "shared/notes.txt", "shared/a", "shared/a/b.txt", "other/secret.txt"] {
        fake.put(key, b"12345");
    }
    let api = bucket(&fake);
    assert_eq!(listed(&api, ROOT), [entry("2024", "bucket/2024", true), entry("a", "bucket/a", true), entry("notes.txt", "bucket/notes.txt", false)], "a folder hides a file of its name");
    assert_eq!(listed(&api, "bucket/2024"), [entry("a.jpg", "bucket/2024/a.jpg", false)], "the folder's own marker is not an item");
    let note = api.stat("bucket/notes.txt").unwrap();
    assert_eq!((note.size, note.is_dir, note.mod_time), (5, false, Some(1_767_323_045_000)));
    assert!(api.stat("bucket/2024").unwrap().is_dir);
    assert!(api.stat("bucket/missing").is_err());
    assert_eq!((api.label(ROOT).as_deref(), api.label("bucket/2024")), (Some("photos"), None));
    assert!(fake.lines().iter().all(|line| !line.contains("other")), "nothing outside the folder is asked for");
}

#[test]
fn hostile_keys_are_left_out_or_made_safe() {
    let fake = FakeS3::start();
    for key in ["shared/box/../escape.txt", "shared/box/./dot.txt", "shared/box//empty.txt", "shared/box/\u{1}bell\u{202e}txt.exe", "shared/box/a\\b.txt", "shared/box/ok.txt"] {
        fake.put(key, key.as_bytes());
    }
    let api = bucket(&fake);
    let raw = "bucket/box/\u{1}bell\u{202e}txt.exe";
    assert_eq!(
        listed(&api, "bucket/box"),
        [entry("a\\b.txt", "bucket/box/a\\b.txt", false), entry("ok.txt", "bucket/box/ok.txt", false), entry("\u{fffd}bell\u{fffd}txt.exe", raw, false)],
        "steps a path cannot name are left out; the rest keep their key as their path"
    );
    assert_eq!(api.label(raw).as_deref(), Some("\u{fffd}bell\u{fffd}txt.exe"));
    for path in ["bucket/..", "bucket/box/../box", "bucket/box/./ok.txt", "bucket//box", "bucket/box/", "other/x", "bucket/a\u{0}b"] {
        assert!(api.list(path).is_err() && api.stat(path).is_err(), "{path:?} is refused");
    }
    let item = api.list("bucket/box").unwrap().into_iter().find(|item| item.path == raw).unwrap();
    assert_eq!(api.representation(&item, Purpose::Copy).name, "\u{fffd}bell\u{fffd}txt.exe");
    let backslash = api.stat("bucket/box/a\\b.txt").unwrap();
    assert_eq!(api.representation(&backslash, Purpose::Copy).name, "a\u{2216}b.txt");

    // Copied out, everything lands inside the destination, under safe names, byte for byte.
    let out = Scratch::new();
    let folder = api.stat("bucket/box").unwrap();
    let copied = crate::transfer::copy_out(&api, &folder, &out.0).unwrap();
    assert!(copied.left_out.is_empty(), "a bucket's items all give bytes: {:?}", copied.left_out);
    let landed = copied.path.unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&landed).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["a\u{2216}b.txt", "ok.txt", "\u{fffd}bell\u{fffd}txt.exe"]);
    assert_eq!(std::fs::read(landed.join("\u{fffd}bell\u{fffd}txt.exe")).unwrap(), "shared/box/\u{1}bell\u{202e}txt.exe".as_bytes());
    assert!(!out.0.parent().unwrap().join("escape.txt").exists() && std::fs::read_dir(&out.0).unwrap().count() == 1, "nothing left the destination");
    let unsafe_name = FileInfo { name: "..".into(), ..item };
    assert!(api.download(&unsafe_name, &out.0).is_err(), "a name that is not safe is refused");
}

#[test]
fn uploads_and_downloads_keep_every_byte() {
    let fake = FakeS3::start();
    let api = bucket(&fake);
    let scratch = Scratch::new();
    let (small, large) = (scratch.0.join("small.txt"), scratch.0.join("large photo.jpg"));
    std::fs::write(&small, b"abc").unwrap();
    std::fs::write(&large, b"0123456789").unwrap();
    let uploaded = api.import_file(&small, ROOT).unwrap();
    assert_eq!((uploaded.path.as_str(), uploaded.size), ("bucket/small.txt", 3));
    api.import_file(&large, ROOT).unwrap();
    assert_eq!(fake.object("shared/large photo.jpg").as_deref(), Some(&b"0123456789"[..]), "sent in parts");
    assert!(fake.lines().iter().any(|line| line == "PUT /photos/shared/large%20photo.jpg?partNumber=3&uploadId=upload-1"));
    let item = api.stat("bucket/large photo.jpg").unwrap();
    let down = Scratch::new();
    let path = api.download_at_most(&item, Purpose::Preview, &down.0, None).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"0123456789");
    // A preview stops at its limit, and leaves no part of the file.
    let again = Scratch::new();
    assert!(api.download_at_most(&item, Purpose::Preview, &again.0, Some(4)).is_err());
    assert_eq!(std::fs::read_dir(&again.0).unwrap().count(), 0);
    assert!(api.import_file(&scratch.0, ROOT).is_err(), "a folder is uploaded item by item");
    assert!(api.import_file(Path::new("/"), ROOT).is_err());
}

#[test]
fn folders_renames_and_deletions_are_made_of_keys() {
    let fake = FakeS3::start();
    fake.put("shared/docs/a.txt", b"a");
    fake.put("shared/docs/sub/b.txt", b"b");
    fake.put("shared/docs//odd.txt", b"odd");
    let api = bucket(&fake);
    let made = api.create_directory(ROOT, "New Folder").unwrap();
    assert_eq!((made.path.as_str(), made.is_dir), ("bucket/New Folder", true));
    assert_eq!(fake.object("shared/New Folder/").as_deref(), Some(&b""[..]), "an empty object ending in /");
    assert!(api.create_directory(ROOT, "New Folder").unwrap_err().to_string().contains("already exists"));
    assert!(api.create_directory(ROOT, "..").is_err());
    api.create_file("bucket/New Folder", "note.txt", "hi").unwrap();
    assert!(api.create_file("bucket/New Folder", "note.txt", "again").is_err());

    // A rename copies on the provider, then deletes the original.
    let renamed = api.rename("bucket/New Folder/note.txt", "bucket/New Folder/renamed.txt").unwrap();
    assert_eq!((renamed.name.as_str(), renamed.size), ("renamed.txt", 2));
    assert!(fake.object("shared/New Folder/note.txt").is_none() && fake.object("shared/New Folder/renamed.txt").as_deref() == Some(&b"hi"[..]));
    assert!(fake.lines().iter().any(|line| line == "DELETE /photos/shared/New%20Folder/note.txt"));
    // A folder's keys go with it, even one no path names.
    assert!(api.rename("bucket/docs", "bucket/docs/inside").is_err(), "not into itself");
    let moved = api.rename("bucket/docs", "bucket/papers").unwrap();
    assert!(moved.is_dir);
    assert_eq!(fake.keys().into_iter().filter(|key| key.contains("docs") || key.contains("papers")).collect::<Vec<_>>(), ["shared/papers//odd.txt", "shared/papers/a.txt", "shared/papers/sub/b.txt"]);
    api.copy("bucket/papers/a.txt", "bucket/copy.txt").unwrap();
    assert_eq!(fake.object("shared/copy.txt").as_deref(), Some(&b"a"[..]));

    // A deletion is final, of the object or of all a folder holds.
    api.delete("bucket/copy.txt", true).unwrap();
    api.delete("bucket/papers", true).unwrap();
    api.remove_empty_directory("bucket/New Folder").unwrap();
    assert_eq!(fake.keys(), ["shared/New Folder/renamed.txt"]);
}

#[test]
fn a_lying_bucket_cannot_steer_a_folder_copy_outside_its_keys() {
    let fake = FakeS3::start();
    for key in ["shared/docs/a.txt", "shared/docs/sub/b.txt", "shared/elsewhere.txt"] {
        fake.put(key, key.as_bytes());
    }
    // Every listing also names keys outside what it was asked for: one
    // shorter than the folder's key, one whose character the folder's key
    // ends inside, and one a blind cut would have copied and then deleted.
    fake.state().strays = ["x", "shared/doc\u{20ac}s/euro.txt", "shared/elsewhere.txt"].map(String::from).to_vec();
    let api = bucket(&fake);
    assert_eq!(listed(&api, "bucket/docs"), [entry("a.txt", "bucket/docs/a.txt", false), entry("sub", "bucket/docs/sub", true)]);
    api.copy("bucket/docs", "bucket/copy").unwrap();
    api.rename("bucket/docs", "bucket/papers").unwrap();
    assert_eq!(fake.keys(), ["shared/copy/a.txt", "shared/copy/sub/b.txt", "shared/elsewhere.txt", "shared/papers/a.txt", "shared/papers/sub/b.txt"]);
    assert_eq!(fake.object("shared/papers/sub/b.txt").as_deref(), Some(&b"shared/docs/sub/b.txt"[..]));
    api.delete("bucket/copy", true).unwrap();
    assert_eq!(fake.keys(), ["shared/elsewhere.txt", "shared/papers/a.txt", "shared/papers/sub/b.txt"], "only the folder's own keys are deleted");
    let requested: Vec<String> = fake.lines().into_iter().filter(|line| !line.starts_with("GET /photos?")).collect();
    let asked_about = |line: &String| ["/photos/shared/docs/", "/photos/shared/copy", "/photos/shared/papers"].iter().any(|place| line.contains(place));
    assert!(requested.iter().all(asked_about), "{requested:#?}");
}

/// Runs a transfer of `paths` in `api` into `parent` on `destination`, answering each question with `answer`.
fn transfer(mode: Mode, api: &Arc<Api>, paths: &[&str], destination: &Arc<Api>, parent: &str, answer: Answer) -> (anyhow::Result<crate::transfer::Outcome>, Vec<Question>) {
    let items = paths.iter().map(|path| api.stat(path).unwrap()).collect();
    transfer_items(mode, api, items, destination, parent, answer)
}

/// As `transfer`, of items already looked at.
fn transfer_items(mode: Mode, api: &Arc<Api>, items: Vec<FileInfo>, destination: &Arc<Api>, parent: &str, answer: Answer) -> (anyhow::Result<crate::transfer::Outcome>, Vec<Question>) {
    let items = items.into_iter().map(|item| (api.clone(), item)).collect();
    let job = Job { mode, items, destination: destination.clone(), parent: parent.into() };
    let asked = std::cell::RefCell::new(Vec::new());
    let ran = crate::transfer::run(&job, &|question, _| {
        asked.borrow_mut().push(question);
        (answer, false)
    });
    (ran, asked.into_inner())
}

#[test]
fn a_folder_moved_or_copied_inside_the_bucket_takes_every_key() {
    let fake = FakeS3::start();
    for key in ["shared/docs/a.txt", "shared/docs/sub/b.txt", "shared/docs//odd.txt", "shared/trips/"] {
        fake.put(key, key.as_bytes());
    }
    let api = bucket(&fake);
    let (copied, asked) = transfer(Mode::Copy, &api, &["bucket/docs"], &api, "bucket/trips", Answer::Cancel);
    assert_eq!((copied.unwrap().done, asked.len()), (1, 0));
    let (moved, asked) = transfer(Mode::Move, &api, &["bucket/docs"], &api, "bucket/trips", Answer::Rename);
    assert_eq!((moved.unwrap().done, asked.len()), (1, 1), "the copy took the name, so the move asks");
    assert_eq!(
        fake.keys(),
        [
            "shared/trips/",
            "shared/trips/docs (copy 1)//odd.txt",
            "shared/trips/docs (copy 1)/a.txt",
            "shared/trips/docs (copy 1)/sub/b.txt",
            "shared/trips/docs//odd.txt",
            "shared/trips/docs/a.txt",
            "shared/trips/docs/sub/b.txt",
        ],
        "a key no path names went too, and nothing is left under the old folder"
    );
    assert_eq!(fake.object("shared/trips/docs (copy 1)//odd.txt").as_deref(), Some(&b"shared/docs//odd.txt"[..]));

    // A key with a dot step is one no request can reach, so its folder stays as it is.
    fake.put("shared/trips/docs/./dot.txt", b"dot");
    let before = fake.keys();
    for refused in [api.rename("bucket/trips/docs", "bucket/papers").err(), api.copy("bucket/trips/docs", "bucket/papers").err(), api.delete("bucket/trips/docs", true).err()] {
        let said = refused.map(|error| error.to_string());
        assert_eq!(said.as_deref(), Some("“docs” holds \"./dot.txt\", a name with a . or .. step that BoxBox cannot reach, so nothing in it was changed"));
    }
    assert_eq!(fake.keys(), before);
}

#[test]
fn no_write_replaces_what_is_there() {
    let fake = FakeS3::start();
    fake.put("shared/a.txt", b"first");
    let api = bucket(&fake);
    // Rename a.txt to b.txt, make a new a.txt, then undo the rename.
    api.rename("bucket/a.txt", "bucket/b.txt").unwrap();
    fake.put("shared/a.txt", b"new");
    assert!(api.rename("bucket/b.txt", "bucket/a.txt").unwrap_err().to_string().contains("“a.txt” already exists"));
    assert!(api.copy("bucket/b.txt", "bucket/a.txt").is_err());
    fake.put("shared/docs/x.txt", b"x");
    assert!(api.rename("bucket/b.txt", "bucket/docs").is_err(), "nor a folder");
    let scratch = Scratch::new();
    std::fs::write(scratch.0.join("a.txt"), b"upload").unwrap();
    assert!(api.import_file(&scratch.0.join("a.txt"), ROOT).is_err());
    assert_eq!((fake.object("shared/a.txt").as_deref(), fake.object("shared/b.txt").as_deref()), (Some(&b"new"[..]), Some(&b"first"[..])));

    // Keys that may list and write but not read: a lookup that failed is no proof the name is free.
    fake.state().deny_read = true;
    let home = Arc::new(Api::local_with_root(scratch.0.clone()).unwrap());
    let (ran, asked) = transfer(Mode::Copy, &home, &["home/a.txt"], &api, ROOT, Answer::Skip);
    assert_eq!(ran.unwrap().skipped, 1);
    assert!(matches!(asked.as_slice(), [Question::Failed { error, .. }] if error.contains("not allowed to download")), "{asked:?}");
    assert_eq!(fake.object("shared/a.txt").as_deref(), Some(&b"new"[..]));
}

#[test]
fn a_move_keeps_its_original_unless_the_copy_is_confirmed() {
    let fake = FakeS3::start();
    fake.put("shared/a.txt", b"0123456789");
    let api = Arc::new(Api::bucket("b1".into(), fake.client(Style::Path).with_copy_parts(8, 4), "shared"));
    // A copy whose answer says nothing, and did not happen.
    fake.state().odd_answer = Some((String::new(), false));
    assert!(api.rename("bucket/a.txt", "bucket/b.txt").is_err());
    let (moved, _) = transfer(Mode::Move, &api, &["bucket/a.txt"], &api, "bucket/sub", Answer::Skip);
    assert_eq!(moved.unwrap().skipped, 1);
    assert_eq!(fake.keys(), ["shared/a.txt"]);
    assert!(fake.lines().iter().all(|line| !line.starts_with("DELETE /photos/shared/a.txt")));

    // Cancelled while the copy's last part goes: no completion, and the original stays.
    fake.state().odd_answer = None;
    let progress = crate::progress::Progress::default();
    let cancel = progress.clone();
    fake.state().on_part = Some(Box::new(move |number| {
        if number == 3 {
            cancel.cancel();
        }
    }));
    assert_eq!(progress.scope(|| api.rename("bucket/a.txt", "bucket/b.txt")).unwrap_err().to_string(), "Cancelled");
    assert_eq!(fake.keys(), ["shared/a.txt"]);
    assert!(fake.state().uploads.is_empty());
}

/// Another app writes `bytes` at `key` once the request `after` is handled.
fn another_app(fake: &FakeS3, after: &str, key: &str, bytes: &[u8]) {
    fake.state().meanwhile = Some(Meanwhile { after: after.into(), key: key.into(), bytes: bytes.to_vec() });
}

#[test]
fn a_move_never_deletes_an_original_another_app_changed_meanwhile() {
    let fake = FakeS3::start();
    fake.put("shared/a.txt", b"0123456789");
    let api = Arc::new(Api::bucket("b1".into(), fake.client(Style::Path).with_copy_parts(8, 4), "shared"));
    let kept = "“a.txt” changed while BoxBox was moving it, so the original was kept. The copy may be out of date.";

    // Replaced between the copy's parts: the provider refuses the rest, the copy is aborted and nothing is deleted.
    another_app(&fake, "PUT /photos/shared/b.txt?partNumber=1&uploadId=upload-1", "shared/a.txt", b"ABCDEFGHIJ");
    assert_eq!(api.rename("bucket/a.txt", "bucket/b.txt").unwrap_err().to_string(), "“a.txt” changed while BoxBox was copying it. Nothing was moved.");
    assert_eq!(fake.keys(), ["shared/a.txt"]);
    assert!(fake.state().uploads.is_empty(), "no parts are left");

    // Replaced once copied, before the original's deletion: a Move keeps it and says so.
    another_app(&fake, "POST /photos/shared/sub/a.txt?uploadId=upload-2", "shared/a.txt", b"abcdefghij");
    let (moved, asked) = transfer(Mode::Move, &api, &["bucket/a.txt"], &api, "bucket/sub", Answer::Skip);
    assert_eq!(moved.unwrap().skipped, 1);
    assert!(matches!(asked.as_slice(), [Question::Failed { error, .. }] if error == &format!("cannot move a.txt: {kept}")), "{asked:?}");
    assert_eq!(fake.object("shared/sub/a.txt").as_deref(), Some(&b"ABCDEFGHIJ"[..]), "the copy is the version before");

    // A server that ignores the condition copies a mix of both, as before, but the original still stays.
    fake.state().ignore_conditions = true;
    another_app(&fake, "PUT /photos/shared/c.txt?partNumber=1&uploadId=upload-3", "shared/a.txt", b"0123456789");
    assert_eq!(api.rename("bucket/a.txt", "bucket/c.txt").unwrap_err().to_string(), kept);
    assert_eq!(fake.object("shared/c.txt").as_deref(), Some(&b"abcd456789"[..]));
    assert_eq!(fake.object("shared/a.txt").as_deref(), Some(&b"0123456789"[..]), "the other app's bytes stay");
    assert!(fake.lines().iter().all(|line| line != "DELETE /photos/shared/a.txt"), "no original was deleted");
}

#[test]
fn a_folder_move_stops_at_a_file_another_app_changed() {
    let fake = FakeS3::start();
    for key in ["shared/docs/a.txt", "shared/docs/b.txt"] {
        fake.put(key, key.as_bytes());
    }
    let api = bucket(&fake);
    // Replaced after the listing, before its copy: CopyObject refuses the version listed,
    // partial destination keys are cleaned up, and no original is deleted.
    another_app(&fake, "PUT /photos/shared/papers/a.txt", "shared/docs/b.txt", b"new b");
    assert_eq!(api.rename("bucket/docs", "bucket/papers").unwrap_err().to_string(), "“b.txt” changed while BoxBox was copying it. Nothing was moved.");
    assert_eq!(fake.keys(), ["shared/docs/a.txt", "shared/docs/b.txt"]);
    assert_eq!(fake.object("shared/docs/b.txt").as_deref(), Some(&b"new b"[..]));
    // Retrying into the same destination now succeeds because the partial copy was cleaned up.
    api.copy("bucket/docs", "bucket/papers").unwrap();
    assert_eq!(fake.object("shared/papers/b.txt").as_deref(), Some(&b"new b"[..]));

    // If another app replaces a newly copied destination file before a later key fails,
    // cleanup leaves that replacement untouched instead of deleting another app's bytes.
    fake.put("shared/raced_src/a.txt", b"aaa");
    fake.put("shared/raced_src/b.bin", b"0123456789");
    let raced = Api::bucket("raced".into(), fake.client(Style::Path).with_copy_parts(8, 4), "shared");
    another_app(&fake, "PUT /photos/shared/raced/a.txt", "shared/raced/a.txt", b"other app");
    fake.state().fail_part = Some(1);
    assert!(raced.copy("bucket/raced_src", "bucket/raced").is_err());
    fake.state().fail_part = None;
    assert_eq!(fake.object("shared/raced/a.txt").as_deref(), Some(&b"other app"[..]), "cleanup kept the other app's replacement");
    let (copied, asked) = transfer(Mode::Copy, &api, &["bucket/docs"], &api, "bucket/elsewhere", Answer::Skip);
    assert_eq!((copied.unwrap().done, asked.len()), (1, 0), "a copy of what is there now works");

    // Replaced once copied, before its deletion: it stays, and so do the originals after it.
    another_app(&fake, "PUT /photos/shared/notes/b.txt", "shared/docs/a.txt", b"new a");
    assert_eq!(api.rename("bucket/docs", "bucket/notes").unwrap_err().to_string(), "“a.txt” changed while BoxBox was moving it, so the original was kept. The copy may be out of date.");
    assert_eq!((fake.object("shared/docs/a.txt").as_deref(), fake.object("shared/docs/b.txt").as_deref()), (Some(&b"new a"[..]), Some(&b"new b"[..])));
    assert!(fake.lines().iter().all(|line| !line.starts_with("DELETE /photos/shared/docs/")), "no original was deleted");
}

/// A folder on this computer, as a provider whose top is `home`.
fn this_computer() -> (Scratch, Arc<Api>) {
    let scratch = Scratch::new();
    let home = Arc::new(Api::local_with_root(scratch.0.clone()).unwrap());
    (scratch, home)
}

#[test]
fn a_move_out_of_the_bucket_never_deletes_an_original_another_app_changed() {
    let fake = FakeS3::start();
    let api = bucket(&fake);
    let kept = "cannot delete a.txt: “a.txt” changed while BoxBox was moving it, so the original was kept. The copy may be out of date.";
    let refused = "cannot download a.txt: “a.txt” changed while BoxBox was copying it. Nothing was moved.";
    // When another app writes, whether the server ignores If-Match, what reaches this computer, and what BoxBox says.
    let cases: [(&str, bool, Option<&[u8]>, &str); 3] = [
        // During the download: what arrives is the version before, and the check before the delete keeps the original.
        ("GET /photos/shared/a.txt", false, Some(b"before"), kept),
        // After BoxBox looked at it and before the download: If-Match refuses the new version, and nothing moves.
        ("HEAD /photos/shared/a.txt", false, None, refused),
        // The same on a server that ignores If-Match: the new bytes arrive, and the check before the delete keeps the original.
        ("HEAD /photos/shared/a.txt", true, Some(b"after"), kept),
    ];
    for (after, ignores, arrived, said) in cases {
        fake.put("shared/a.txt", b"before");
        fake.state().ignore_conditions = ignores;
        let (scratch, home) = this_computer();
        let item = api.stat("bucket/a.txt").unwrap();
        another_app(&fake, after, "shared/a.txt", b"after");
        let (moved, asked) = transfer_items(Mode::Move, &api, vec![item], &home, "home", Answer::Skip);
        assert_eq!(moved.unwrap().skipped, 1, "{after}, ignoring If-Match: {ignores}");
        assert!(matches!(asked.as_slice(), [Question::Failed { error, .. }] if error == said), "{after}: {asked:?}");
        assert_eq!(fake.object("shared/a.txt").as_deref(), Some(&b"after"[..]), "{after}: the other app's bytes stay");
        assert_eq!(std::fs::read(scratch.0.join("a.txt")).ok().as_deref(), arrived, "{after}");
    }
    assert!(fake.lines().iter().all(|line| !line.starts_with("DELETE")), "no original was deleted");

    // Into another saved bucket, replaced once its copy is there and before the delete: the original stays.
    fake.state().ignore_conditions = false;
    fake.put("shared/a.txt", b"before");
    let other = Arc::new(Api::bucket("b2".into(), fake.client(Style::Path), "other"));
    another_app(&fake, "PUT /photos/other/a.txt", "shared/a.txt", b"after");
    let (moved, asked) = transfer(Mode::Move, &api, &["bucket/a.txt"], &other, ROOT, Answer::Skip);
    assert_eq!(moved.unwrap().skipped, 1);
    assert!(matches!(asked.as_slice(), [Question::Failed { error, .. }] if error == kept), "{asked:?}");
    assert_eq!((fake.object("shared/a.txt").as_deref(), fake.object("other/a.txt").as_deref()), (Some(&b"after"[..]), Some(&b"before"[..])));
    assert!(fake.lines().iter().all(|line| !line.starts_with("DELETE")), "no original was deleted");

    // Unchanged, it moves.
    let (scratch, home) = this_computer();
    let (moved, asked) = transfer(Mode::Move, &api, &["bucket/a.txt"], &home, "home", Answer::Cancel);
    assert_eq!((moved.unwrap().done, asked.len()), (1, 0));
    assert_eq!(std::fs::read(scratch.0.join("a.txt")).unwrap(), b"after");
    assert_eq!(fake.object("shared/a.txt"), None);
}

#[test]
fn a_folder_moved_out_of_the_bucket_reads_each_file_as_its_listing_saw_it() {
    for answer in [Answer::Skip, Answer::Retry] {
        let fake = FakeS3::start();
        for key in ["shared/docs/a.txt", "shared/docs/b.txt"] {
            fake.put(key, b"before");
        }
        let api = bucket(&fake);
        let (scratch, home) = this_computer();
        // Replaced after the listing, while the file before it downloads: If-Match refuses the version listed.
        another_app(&fake, "GET /photos/shared/docs/a.txt", "shared/docs/b.txt", b"after");
        let (moved, asked) = transfer(Mode::Move, &api, &["bucket/docs"], &home, "home", answer);
        let said = "cannot download b.txt: “b.txt” changed while BoxBox was copying it. Nothing was moved.";
        assert!(matches!(asked.as_slice(), [Question::Failed { error, .. }] if error == said), "{answer:?}: {asked:?}");
        assert_eq!(std::fs::read(scratch.0.join("docs/a.txt")).unwrap(), b"before");
        assert_eq!(fake.object("shared/docs/a.txt"), None, "a.txt was unchanged, so it moved");
        match answer {
            // Skipped, b.txt keeps the other app's bytes, and its folder stays.
            Answer::Skip => {
                assert_eq!(moved.unwrap().skipped, 1);
                assert_eq!(fake.keys(), ["shared/docs/b.txt"]);
                assert_eq!(fake.object("shared/docs/b.txt").as_deref(), Some(&b"after"[..]));
                assert!(!scratch.0.join("docs/b.txt").exists());
                assert!(fake.lines().iter().all(|line| line != "HEAD /photos/shared/docs/b.txt"), "its listing named the version it read");
            }
            // Retried, b.txt is read as it is then, and moves.
            _ => {
                assert_eq!(moved.unwrap().skipped, 0);
                assert_eq!(std::fs::read(scratch.0.join("docs/b.txt")).unwrap(), b"after");
                assert!(fake.keys().is_empty());
            }
        }
    }
}

#[test]
fn keys_that_may_not_read_a_chosen_version_still_move_in_a_bucket_that_keeps_versions() {
    // HeadObject names a version ID, and the fake refuses any request that
    // names one, as AWS refuses keys without s3:GetObjectVersion.
    let fake = FakeS3::start();
    fake.state().versioned = true;
    fake.put("shared/a.txt", b"0123456789");
    fake.put("shared/c.txt", b"abc");
    let api = Arc::new(Api::bucket("b1".into(), fake.client(Style::Path).with_copy_parts(8, 4), "shared"));
    api.rename("bucket/a.txt", "bucket/b.txt").unwrap();
    api.rename("bucket/c.txt", "bucket/d.txt").unwrap();
    assert_eq!(fake.keys(), ["shared/b.txt", "shared/d.txt"], "in parts and in one request");
    let (scratch, home) = this_computer();
    let (moved, asked) = transfer(Mode::Move, &api, &["bucket/b.txt", "bucket/d.txt"], &home, "home", Answer::Cancel);
    assert_eq!((moved.unwrap().done, asked.len()), (2, 0));
    assert_eq!((std::fs::read(scratch.0.join("b.txt")).unwrap(), std::fs::read(scratch.0.join("d.txt")).unwrap()), (b"0123456789".to_vec(), b"abc".to_vec()));
    assert!(fake.keys().is_empty());
    assert!(fake.lines().iter().all(|line| !line.contains("versionId")), "{:?}", fake.lines());
}

#[test]
fn two_saved_buckets_on_one_bucket_know_an_object_from_its_own_source() {
    let fake = FakeS3::start();
    for key in ["shared/a.txt", "shared/n/n", "shared/docs/b.txt"] {
        fake.put(key, key.as_bytes());
    }
    // One connection shows all of the bucket, the other only its `shared` folder.
    let whole = Arc::new(Api::bucket("whole".into(), fake.client(Style::Path), ""));
    let shared = bucket(&fake);
    assert_ne!(whole.identity(), shared.identity());
    assert_eq!(whole.object_location("bucket/shared/a.txt"), shared.object_location("bucket/a.txt"));
    assert_eq!(whole.object_location("bucket/shared"), shared.object_location(ROOT));
    let top = shared.object_location(ROOT).unwrap();
    assert!(whole.object_location("bucket/shared/docs/b.txt").unwrap().within(&top) && !whole.object_location("bucket/shared2/b.txt").unwrap().within(&top));
    let untouched = |what: &str| {
        assert_eq!(fake.keys(), ["shared/a.txt", "shared/docs/b.txt", "shared/n/n"], "{what}");
        assert!(fake.lines().iter().all(|line| !line.starts_with("DELETE") && !line.starts_with("PUT")), "{what}: {:?}", fake.lines());
    };

    // Cut from one, pasted as Replace into the other: the destination is the
    // source, so the move has nothing to do and asks nothing.
    let (moved, asked) = transfer(Mode::Move, &whole, &["bucket/shared/a.txt"], &shared, ROOT, Answer::Replace);
    assert_eq!((moved.unwrap(), asked.len()), (Outcome::default(), 0));
    untouched("a move onto itself");

    // Replace never deletes a folder that holds the item.
    let (replaced, asked) = transfer(Mode::Move, &whole, &["bucket/shared/n/n"], &shared, ROOT, Answer::Replace);
    assert_eq!(replaced.unwrap_err().to_string(), "Cancelled");
    assert!(matches!(asked.as_slice(), [Question::Conflict { .. }, Question::Failed { error, .. }] if error == "“n” is inside the folder it would replace"), "{asked:?}");
    untouched("a Replace of the folder holding it");

    // A folder pasted into itself through the other connection is refused before anything is made.
    let (into, asked) = transfer(Mode::Copy, &whole, &["bucket/shared"], &shared, ROOT, Answer::Skip);
    assert_eq!(into.unwrap().skipped, 1);
    assert!(matches!(asked.as_slice(), [Question::Failed { error, .. }] if error == "“shared” cannot go inside itself"), "{asked:?}");
    untouched("a folder into itself");

    // A copy onto itself keeps both, as a copy pasted where its original is.
    let (copied, asked) = transfer(Mode::Copy, &whole, &["bucket/shared/a.txt"], &shared, ROOT, Answer::Replace);
    assert_eq!((copied.unwrap().done, asked.len()), (1, 0));
    assert_eq!(fake.object("shared/a (copy 1).txt").as_deref(), Some(&b"shared/a.txt"[..]));
    assert_eq!(fake.object("shared/a.txt").as_deref(), Some(&b"shared/a.txt"[..]));
}

#[test]
fn a_bucket_is_its_own_writable_provider_without_trash_shares_or_hiding() {
    let fake = FakeS3::start();
    let api = bucket(&fake);
    let can = api.capabilities();
    assert!(can.writable && can.download && can.copy_then_delete && !can.unique_names);
    assert!(!can.trash && !can.shares && !can.thumbnails && !can.search && !can.hide);
    assert_eq!(api.identity(), ProviderId::Bucket { connection: "b1".into() });
    assert_ne!(api.identity(), Api::local_with_root(std::env::temp_dir()).unwrap().identity());
    assert_eq!(api.identity().scoped("bucket/a"), "bucket:b1 bucket/a");
    assert_eq!(api.server_url(), None);
    assert_eq!(api.origin(), Some(("Bucket", format!("photos · {}", fake.addr))));
    assert!(api.set_hidden(&["bucket/a".into()], true).is_err());
    let drive = &api.drives().unwrap()[0];
    assert_eq!((drive.name.as_str(), drive.display_name(), drive.read_only), (ROOT, "photos", false));
}
