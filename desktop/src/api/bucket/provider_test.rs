//! The bucket provider against the fake S3 server: prefixes as folders
//! inside the connection's folder, hostile keys left out or shown safely,
//! uploads and downloads byte for byte, and folders, renames and deletions
//! made of keys.

use std::path::Path;
use std::sync::Arc;

use super::ROOT;
use crate::api::{Api, FileInfo, ProviderId, Purpose};
use crate::s3::fake::FakeS3;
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
