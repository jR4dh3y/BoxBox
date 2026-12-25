//! The rclone engine against a real rclone, which reaches the fake Google
//! Drive of `scripts/rclone-lab` through an HTTPS proxy. Ignored unless
//! asked for: it needs rclone 1.67 or later and the lab running, as
//! `scripts/rclone-lab/setup.sh` explains. `BOXBOX_RCLONE_OLD` may name an
//! rclone older than 1.67 to check too.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::detect::{self, Found, Remote};
use super::drive::RcloneEngine;
use super::rcd::{Program, Rcd};
use crate::api::drive::files_test::Scratch;
use crate::api::{Api, FileInfo, Purpose, Unavailable};

const MIB: usize = 1024 * 1024;

fn lab() -> PathBuf {
    PathBuf::from(std::env::var_os("BOXBOX_RCLONE_LAB").expect("start scripts/rclone-lab/setup.sh and export its env"))
}

/// The fake Drive's requests since the `from`th, one JSON object each.
fn requests(lab: &Path, from: usize) -> Vec<Value> {
    std::fs::read_to_string(lab.join("requests.log")).unwrap().lines().skip(from).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn location(rcd: &Arc<Rcd>, remote: Remote) -> Api {
    let name = remote.name.clone();
    Api::rclone_drive(format!("lab-{name}"), name, Box::new(RcloneEngine::new(rcd.clone(), remote, Arc::new(AtomicBool::new(false)))))
}

fn item(api: &Api, folder: &str, id: &str) -> FileInfo {
    api.list(folder).unwrap().into_iter().find(|item| item.path.ends_with(&format!("/{id}"))).unwrap_or_else(|| panic!("{id} is listed"))
}

fn fetch(api: &Api, item: &FileInfo, purpose: Purpose, dir: &Path) -> anyhow::Result<PathBuf> {
    let named = FileInfo { name: api.representation(item, purpose).name, ..item.clone() };
    api.download_at_most(&named, purpose, dir, None)
}

/// The private folders rclone copies into, beside the copies in `dir`.
fn staging_folders(dir: &Path) -> Vec<PathBuf> {
    let mine = format!(".boxbox-rclone-{}-", std::process::id());
    std::fs::read_dir(dir).unwrap().filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.file_name().unwrap().to_string_lossy().starts_with(&mine)).collect()
}

fn pid(rcd: &Rcd) -> u32 {
    rcd.call::<Value>("core/pid", &json!({})).unwrap()["pid"].as_u64().unwrap() as u32
}

#[test]
#[ignore = "needs rclone and scripts/rclone-lab"]
fn a_real_rclone_lists_downloads_and_converts_google_drive_by_id() {
    let lab = lab();
    let config = std::fs::read(lab.join("lab.conf")).unwrap();
    let start = requests(&lab, 0).len();
    let program = detect::program().expect("rclone on PATH, in a folder no other user can change");
    eprintln!("the live test runs {}", program.display());
    let rcd = Arc::new(Rcd::new(Box::new(Program(program))));

    // Detection: the two Google Drive remotes, not the S3 one.
    let personal = Remote { name: "Personal Drive".into(), top: "root".into() };
    let scoped = Remote { name: "scoped".into(), top: "fDocs".into() };
    assert_eq!(detect::detect(&rcd).unwrap(), Found::Remotes(vec![personal.clone(), scoped.clone()]));

    // Listing by ID: both report.txt files, Google's own types as themselves, shortcuts as rclone resolves them.
    let api = location(&rcd, personal);
    let mut listed: Vec<(String, String, bool)> = api.list("my-drive").unwrap().into_iter().map(|item| (item.name, item.path, item.is_dir)).collect();
    listed.sort();
    let expected = [
        ("Docs", "my-drive/fDocs", true),
        ("Docs link", "my-drive/sFolder1", true),
        ("Plan", "my-drive/gDoc1", false),
        ("Survey", "my-drive/gForm1", false),
        ("gone link", "my-drive/sGone1", false),
        ("report link", "my-drive/sFile1", false),
        ("report.txt", "my-drive/dupA", false),
        ("report.txt", "my-drive/dupB", false),
    ];
    assert_eq!(listed, expected.map(|(name, path, dir)| (name.to_string(), path.to_string(), dir)));
    assert!(api.shortcut("my-drive/sFolder1").is_some_and(|shortcut| shortcut.folder));
    let queries: Vec<String> = requests(&lab, start).iter().filter(|request| request["path"] == "/drive/v3/files").filter_map(|request| request["query"]["q"].as_str().map(str::to_string)).collect();
    assert_eq!(queries, ["trashed=false and ('root' in parents)"], "listed by the top's ID, not looked up by path");

    // A folder and a folder shortcut list by their IDs. rclone 1.76 drops the shortcut that leads back
    // to Docs; 1.67 lists it, as a folder shortcut to Docs, which layer 3's cycle check covers.
    let listed = api.list("my-drive/sFolder1").unwrap();
    let mut inside: Vec<String> = listed.iter().map(|item| item.name.clone()).filter(|name| name != "back to Docs").collect();
    inside.sort();
    assert_eq!(inside, ["deep", "inner.txt"]);
    if let Some(back) = listed.iter().find(|item| item.name == "back to Docs") {
        assert!(api.shortcut(&back.path).is_some_and(|shortcut| shortcut.folder), "{back:?}");
    }
    let scoped_api = location(&rcd, scoped);
    let mut top: Vec<String> = scoped_api.list("my-drive").unwrap().into_iter().map(|item| item.name).filter(|name| name != "back to Docs").collect();
    top.sort();
    assert_eq!(top, ["deep", "inner.txt"], "a scoped remote opens at its own root");

    // The second of two same-named files downloads its own bytes, by ID.
    let dir = Scratch::new();
    let second = fetch(&api, &item(&api, "my-drive", "dupB"), Purpose::Copy, &dir.0).unwrap();
    assert_eq!(std::fs::read(&second).unwrap(), b"SECOND report: these are the bytes BoxBox must get\n".repeat(3));
    let elsewhere = Scratch::new();
    let first = fetch(&api, &item(&api, "my-drive", "dupA"), Purpose::Preview, &elsewhere.0).unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), b"first report, the older one\n");
    let shortcut = fetch(&api, &item(&api, "my-drive", "sFile1"), Purpose::Copy, &dir.0).unwrap();
    assert_eq!(std::fs::read(shortcut).unwrap(), std::fs::read(&second).unwrap(), "a file shortcut gives its target");

    // A Doc converts through export_formats, as layer 3 represents it.
    let plan = item(&api, "my-drive", "gDoc1");
    let docx = fetch(&api, &plan, Purpose::Copy, &dir.0).unwrap();
    assert_eq!((docx.file_name().unwrap().to_str().unwrap(), std::fs::read(&docx).unwrap()), ("Plan.docx", b"PK\x03\x04 fake docx of Plan".to_vec()));
    let pdf = fetch(&api, &plan, Purpose::Preview, &dir.0).unwrap();
    assert_eq!((pdf.file_name().unwrap().to_str().unwrap(), std::fs::read(&pdf).unwrap()), ("Plan.pdf", b"%PDF-1.4 fake pdf of Plan\n%%EOF\n".to_vec()));
    let gone = fetch(&api, &item(&api, "my-drive", "sGone1"), Purpose::Copy, &dir.0).unwrap_err();
    assert_eq!(crate::api::unavailable(&gone), Some(Unavailable::BrokenShortcut));

    // 300 MiB stream byte-exact in one plain request: written in place, start to end, with no ranges.
    let big = fetch(&api, &item(&api, "my-drive/fDocs/fDeep", "bigF"), Purpose::Copy, &dir.0).unwrap();
    let bytes = std::fs::read(&big).unwrap();
    assert_eq!(bytes.len(), 300 * MIB);
    for (index, block) in bytes.chunks(MIB).enumerate() {
        assert!(block.chunks(8).all(|word| word == (index as u64).to_le_bytes()), "MiB {index} is the fake's");
    }
    // The file rclone wrote, moved into place: it carries Drive's modified time, which a second copy would not.
    let modified = std::fs::metadata(&big).unwrap().modified().unwrap();
    assert_eq!(chrono::DateTime::<chrono::Utc>::from(modified).to_rfc3339(), "2026-01-02T03:04:05+00:00");
    std::fs::remove_file(&big).unwrap();
    let media: Vec<Value> = requests(&lab, start).into_iter().filter(|request| request["path"] == "/drive/v3/files/bigF" && request["query"]["alt"] == "media").collect();
    assert_eq!(media.len(), 1);
    assert!(media[0]["range"].is_null(), "{media:?}");
    assert!(staging_folders(&dir.0).is_empty(), "every staging folder went: {:?}", staging_folders(&dir.0));

    // A cancelled download stops rclone's copy and leaves nothing.
    std::fs::write(lab.join("big-delay"), "0.01").unwrap();
    let big = item(&api, "my-drive/fDocs/fDeep", "bigF");
    let (api, progress) = (Arc::new(api), crate::progress::Progress::default());
    let downloading = {
        let (api, progress, dir) = (api.clone(), progress.clone(), dir.0.clone());
        std::thread::spawn(move || progress.scope(|| fetch(&api, &big, Purpose::Copy, &dir)))
    };
    std::thread::sleep(Duration::from_millis(800));
    progress.cancel();
    assert!(downloading.join().unwrap().is_err());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !requests(&lab, start).iter().any(|request| request["event"] == "client stopped big download") {
        assert!(Instant::now() < deadline, "rclone stopped downloading");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_file(lab.join("big-delay")).unwrap();
    assert!(!dir.0.join("big.bin").exists() && staging_folders(&dir.0).is_empty());

    // rclone killed: the next listing starts it again.
    let killed = pid(&rcd);
    // SAFETY: a signal to the rclone this test started.
    unsafe { libc::kill(killed as i32, libc::SIGKILL) };
    assert_eq!(api.list("my-drive").unwrap().len(), 8);
    assert_ne!(pid(&rcd), killed);

    // query reads every page before it answers, and ignores the remote's root: not offered.
    let before = requests(&lab, 0).len();
    let found: Value = rcd.call("backend/command", &json!({"command": "query", "fs": "scoped:", "arg": ["name contains 'hit'"]})).unwrap();
    assert_eq!(found["result"].as_array().unwrap().len(), 14);
    let pages: Vec<Value> = requests(&lab, before).iter().filter(|request| request["path"] == "/drive/v3/files").cloned().collect();
    assert_eq!(pages.len(), 7, "every page, in one call");
    assert!(pages.iter().all(|page| page["query"]["q"] == "name contains 'hit'"), "not kept to the remote's root: {pages:?}");
    assert!(!api.capabilities().search);

    assert_eq!(std::fs::read(lab.join("lab.conf")).unwrap(), config, "rclone's config is as it was");
    rcd.stop();

    // An older rclone offers nothing.
    if let Some(old) = std::env::var_os("BOXBOX_RCLONE_OLD") {
        assert_eq!(detect::detect(&Rcd::new(Box::new(Program(old.into())))).unwrap(), Found::Nothing);
    }
    // An encrypted config, without its password, is locked, and asks for nothing.
    std::env::set_var("RCLONE_CONFIG", lab.join("enc.conf"));
    std::env::remove_var("RCLONE_CONFIG_PASS");
    let locked = Rcd::new(Box::new(Program(detect::program().unwrap())));
    assert_eq!(detect::detect(&locked).unwrap(), Found::Locked);
    std::env::set_var("RCLONE_CONFIG_PASS", "hunter2");
    let unlocked = Rcd::new(Box::new(Program(detect::program().unwrap())));
    assert!(matches!(detect::detect(&unlocked).unwrap(), Found::Remotes(remotes) if remotes.len() == 2), "with RCLONE_CONFIG_PASS it reads as rclone does");
}
