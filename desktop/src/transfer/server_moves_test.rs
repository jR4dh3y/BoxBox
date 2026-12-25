//! Moves between this computer and a server: the original goes only once the
//! other side holds the file, a folder only once it is empty, and the bytes
//! count once towards the progress.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::{run, Answer, Job, Mode, Outcome, Question};
use crate::api::Api;
use crate::progress::Progress;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn local(files: &[(&str, &str)]) -> (Root, Arc<Api>) {
    let root = std::env::temp_dir().join(format!("boxbox-server-move-{}-{}", std::process::id(), super::next_stage()));
    fs::create_dir_all(&root).unwrap();
    for (name, content) in files {
        fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        fs::write(root.join(name), content).unwrap();
    }
    let api = Arc::new(Api::local_with_root(root.clone()).unwrap());
    (Root(root), api)
}

/// How the fake server answers uploads and downloads.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Behaviour {
    Works,
    RefusesUploads,
    /// Promises more bytes than it sends, then hangs up.
    CutsDownloads,
    /// Cuts the first download after sending partial bytes, then succeeds.
    CutFirstDownload,
    /// Accepts the first upload chunk, refuses the second chunk once, then succeeds.
    FailSecondUploadChunkOnce,
    /// Another client adds `new.jpg` to a folder while its first file downloads.
    AddsDuringMove,
    /// Another client renames the file being downloaded to `old.txt`, and
    /// `other.txt` to its name.
    SwapsDuringMove,
}

/// A BoxBox server holding one drive, `media`, in memory, its folders kept
/// as `name/`. Records each request line.
pub(crate) struct FakeServer {
    pub url: String,
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeServer {
    pub fn start(files: &[(&str, &str)], behaviour: Behaviour) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let files = Arc::new(Mutex::new(files.iter().map(|(name, content)| (name.to_string(), content.as_bytes().to_vec())).collect::<BTreeMap<_, _>>()));
        let uploads = Arc::new(Mutex::new(BTreeMap::<String, Vec<u8>>::new()));
        let failed_once = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (held, log) = (files.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                serve(stream, &held, &uploads, &failed_once, &log, behaviour);
            }
        });
        Self { url, files, requests }
    }

    pub fn api(&self) -> Arc<Api> {
        Arc::new(Api::new(&self.url, None))
    }

    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(name).cloned()
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn serve(
    stream: std::net::TcpStream,
    files: &Mutex<BTreeMap<String, Vec<u8>>>,
    uploads: &Mutex<BTreeMap<String, Vec<u8>>>,
    failed_once: &AtomicBool,
    log: &Mutex<Vec<String>>,
    behaviour: Behaviour,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut length = 0;
    let mut directory = false;
    let mut upload_id = String::new();
    let mut chunk_index: usize = 0;
    let mut total_chunks: usize = 1;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) <= 2 {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                length = value.parse().unwrap();
            } else if name.eq_ignore_ascii_case("x-upload-type") && value == "directory" {
                directory = true;
            } else if name.eq_ignore_ascii_case("x-upload-id") {
                upload_id = value.to_string();
            } else if name.eq_ignore_ascii_case("x-chunk-index") {
                chunk_index = value.parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case("x-total-chunks") {
                total_chunks = value.parse().unwrap_or(1);
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
    log.lock().unwrap().push(format!("{method} {target}"));
    let path = target.split('?').next().unwrap().trim_start_matches("/api/v1");
    let name = |prefix: &str| path.strip_prefix(prefix).map(|name| name.to_string());
    let json = |status: &str, body: String| (status.to_string(), body.into_bytes(), None);
    let (status, reply, promised) = match method.as_str() {
        "GET" if path.starts_with("/files/list/media") => {
            let folder = path.trim_start_matches("/files/list/media").trim_start_matches('/');
            let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
            let items: Vec<String> = files
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(name, data)| {
                    let rest = name.strip_prefix(&prefix)?;
                    match rest.strip_suffix('/') {
                        Some(sub) if !sub.is_empty() && !sub.contains('/') => Some(format!(r#"{{"name":"{sub}","size":0,"isDir":true}}"#)),
                        None if !rest.is_empty() && !rest.contains('/') => Some(format!(r#"{{"name":"{rest}","size":{},"isDir":false}}"#, data.len())),
                        _ => None,
                    }
                })
                .collect();
            let shown = if folder.is_empty() { "media".to_string() } else { format!("media/{folder}") };
            json("200 OK", format!(r#"{{"path":"{shown}","items":[{}]}}"#, items.join(",")))
        }
        "GET" => match name("/stream/download/media/").and_then(|name| files.lock().unwrap().get(&name).cloned().map(|data| (name, data))).map(|(name, data)| {
            if behaviour == Behaviour::AddsDuringMove {
                if let Some((folder, _)) = name.rsplit_once('/') {
                    files.lock().unwrap().entry(format!("{folder}/new.jpg")).or_insert_with(|| b"new".to_vec());
                }
            }
            if behaviour == Behaviour::SwapsDuringMove {
                let mut held = files.lock().unwrap();
                if let Some(original) = held.remove(&name) {
                    held.insert("old.txt".into(), original);
                    if let Some(other) = held.remove("other.txt") {
                        held.insert(name.clone(), other);
                    }
                }
            }
            data
        }) {
            Some(data) if behaviour == Behaviour::CutsDownloads => {
                let promised = data.len() + 100;
                ("200 OK".to_string(), data, Some(promised))
            }
            Some(data) if behaviour == Behaviour::CutFirstDownload && !failed_once.swap(true, Ordering::SeqCst) => {
                let half = (data.len() / 2).max(1);
                ("200 OK".to_string(), data[..half].to_vec(), Some(data.len()))
            }
            Some(data) => ("200 OK".to_string(), data, None),
            None => json("404 Not Found", r#"{"error":"not found"}"#.into()),
        },
        "POST" if path == "/files/media" => {
            let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let folder = request["name"].as_str().unwrap().to_string();
            assert_eq!(request["type"], "directory");
            files.lock().unwrap().insert(format!("{folder}/"), Vec::new());
            json("201 Created", format!(r#"{{"name":"{folder}","path":"media/{folder}","size":0,"isDir":true}}"#))
        }
        "POST" => match name("/stream/upload/media/") {
            Some(_) if behaviour == Behaviour::RefusesUploads => json("507 Insufficient Storage", r#"{"error":"the disk is full"}"#.into()),
            Some(_) if behaviour == Behaviour::FailSecondUploadChunkOnce && chunk_index == 1 && !failed_once.swap(true, Ordering::SeqCst) => {
                uploads.lock().unwrap().remove(&upload_id);
                json("507 Insufficient Storage", r#"{"error":"temporary failure on chunk 2"}"#.into())
            }
            Some(name) => {
                if directory {
                    files.lock().unwrap().insert(format!("{name}/"), Vec::new());
                    json("200 OK", r#"{"uploadId":"u","chunkIndex":0,"receivedChunks":1,"totalChunks":1,"complete":true}"#.into())
                } else if total_chunks > 1 {
                    let mut staged = uploads.lock().unwrap();
                    let entry = staged.entry(upload_id.clone()).or_default();
                    entry.extend_from_slice(&body);
                    let complete = chunk_index + 1 == total_chunks;
                    if complete {
                        let finished = staged.remove(&upload_id).unwrap_or_default();
                        files.lock().unwrap().insert(name, finished);
                    }
                    json(
                        "200 OK",
                        format!(r#"{{"uploadId":"{upload_id}","chunkIndex":{chunk_index},"receivedChunks":{},"totalChunks":{total_chunks},"complete":{complete}}}"#, chunk_index + 1),
                    )
                } else {
                    files.lock().unwrap().insert(name, body);
                    json("200 OK", r#"{"uploadId":"u","chunkIndex":0,"receivedChunks":1,"totalChunks":1,"complete":true}"#.into())
                }
            }
            None => json("404 Not Found", r#"{"error":"not found"}"#.into()),
        },
        "DELETE" => match (name("/files/media/"), name("/empty-directories/media/")) {
            // As the server does, a folder goes with everything in it.
            (Some(name), _) => {
                let mut held = files.lock().unwrap();
                held.remove(&name);
                let inside = format!("{name}/");
                held.retain(|key, _| !key.starts_with(&inside));
                ("204 No Content".to_string(), Vec::new(), None)
            }
            (None, Some(name)) => {
                let mut held = files.lock().unwrap();
                let folder = format!("{name}/");
                if held.keys().any(|key| key.starts_with(&folder) && *key != folder) {
                    json("409 Conflict", r#"{"error":"the folder is not empty"}"#.into())
                } else {
                    held.remove(&folder);
                    ("204 No Content".to_string(), Vec::new(), None)
                }
            }
            (None, None) => json("404 Not Found", r#"{"error":"not found"}"#.into()),
        },
        _ => json("404 Not Found", r#"{"error":"not found"}"#.into()),
    };
    let mut stream = stream;
    let length = promised.unwrap_or(reply.len());
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    let _ = stream.write_all(&reply);
}

/// Runs `job` in a progress scope, answering every question with Skip; returns
/// the questions, the outcome and the bytes counted.
fn moved(job: &Job) -> (Vec<Question>, Outcome, (u64, u64)) {
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |question: Question, _| {
        asked.borrow_mut().push(question);
        (Answer::Skip, false)
    };
    let progress = Progress::default();
    let outcome = progress.scope(|| {
        super::measure(job);
        run(job, &ask).unwrap()
    });
    (asked.into_inner(), outcome, (progress.done(), progress.total()))
}

#[test]
fn a_move_from_a_server_keeps_the_file_that_took_the_name_of_the_one_it_downloaded() {
    let (root, home) = local(&[]);
    let server = FakeServer::start(&[("a.txt", "the original file"), ("other.txt", "never copied")], Behaviour::SwapsDuringMove);
    let api = server.api();
    let job = Job { mode: Mode::Move, items: vec![(api.clone(), api.stat("media/a.txt").unwrap())], destination: home, parent: "home".into() };
    let (asked, outcome, _) = moved(&job);
    assert_eq!(fs::read_to_string(root.0.join("a.txt")).unwrap(), "the original file");
    assert_eq!((server.file("a.txt").as_deref(), server.file("old.txt").as_deref()), (Some(&b"never copied"[..]), Some(&b"the original file"[..])), "both stay on the server");
    let [Question::Unavailable { name, reason }] = asked.as_slice() else { panic!("one note: {asked:?}") };
    assert_eq!((name.as_str(), reason.as_str()), ("a.txt", "“a.txt” changed while BoxBox was moving it, so the original was kept. The copy may be out of date."));
    assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
    assert!(!server.requests().iter().any(|line| line.starts_with("DELETE")), "nothing was deleted: {:?}", server.requests());
}

#[test]
fn a_file_moved_to_a_server_leaves_for_trash_once_the_upload_completes() {
    let (root, home) = local(&[("notes.txt", "eleven byte")]);
    let server = FakeServer::start(&[], Behaviour::Works);
    let item = home.stat("home/notes.txt").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(home.clone(), item)], destination: server.api(), parent: "media".into() };
    let (asked, outcome, progress) = moved(&job);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 1, skipped: 0, kept: Vec::new() });
    assert_eq!(server.file("notes.txt").as_deref(), Some(&b"eleven byte"[..]));
    assert!(!root.0.join("notes.txt").exists());
    assert!(root.0.join(".local/share/Trash/files/notes.txt").is_file(), "the original is in Trash, not gone");
    assert_eq!(progress, (11, 11), "the upload counts once; staging does not");
}

#[test]
fn a_refused_upload_keeps_the_original() {
    let (root, home) = local(&[("notes.txt", "eleven byte")]);
    let server = FakeServer::start(&[], Behaviour::RefusesUploads);
    let item = home.stat("home/notes.txt").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(home.clone(), item)], destination: server.api(), parent: "media".into() };
    let (asked, outcome, _) = moved(&job);
    assert!(matches!(&asked[..], [Question::Failed { error, .. }] if error.contains("the disk is full")), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
    assert_eq!(fs::read_to_string(root.0.join("notes.txt")).unwrap(), "eleven byte");
}

#[test]
fn a_file_moved_from_a_server_is_deleted_there_after_it_lands_here() {
    let (root, home) = local(&[]);
    let server = FakeServer::start(&[("report.pdf", "server bytes")], Behaviour::Works);
    let api = server.api();
    let item = api.stat("media/report.pdf").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(api, item)], destination: home, parent: "home".into() };
    let (asked, outcome, progress) = moved(&job);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 1, skipped: 0, kept: Vec::new() });
    assert_eq!(fs::read_to_string(root.0.join("report.pdf")).unwrap(), "server bytes");
    assert_eq!(server.file("report.pdf"), None);
    let requests = server.requests();
    let downloaded = requests.iter().position(|line| line.starts_with("GET /api/v1/stream/download/")).unwrap();
    let deleted = requests.iter().position(|line| line.starts_with("DELETE /api/v1/files/media/report.pdf")).unwrap();
    assert!(downloaded < deleted, "{requests:?}");
    assert_eq!(progress, (12, 12), "the download counts once; the copy out of staging does not");
}

#[test]
fn a_folder_moved_from_a_server_is_removed_there_once_empty() {
    let (root, home) = local(&[]);
    let server = FakeServer::start(&[("photos/", ""), ("photos/a.jpg", "aaa"), ("photos/b.jpg", "bbb")], Behaviour::Works);
    let api = server.api();
    let item = api.stat("media/photos").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(api, item)], destination: home, parent: "home".into() };
    let (asked, outcome, _) = moved(&job);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 3, skipped: 0, kept: Vec::new() });
    assert_eq!(fs::read_to_string(root.0.join("photos/b.jpg")).unwrap(), "bbb");
    assert_eq!((server.file("photos/a.jpg"), server.file("photos/"), server.file("photos/b.jpg")), (None, None, None));
    let requests = server.requests();
    assert!(requests.iter().any(|line| line.starts_with("DELETE /api/v1/empty-directories/media/photos")), "{requests:?}");
    assert!(!requests.iter().any(|line| line.starts_with("DELETE /api/v1/files/media/photos?") || line == "DELETE /api/v1/files/media/photos"), "never the whole folder: {requests:?}");
}

#[test]
fn a_folder_moved_from_a_server_keeps_what_arrived_during_the_move() {
    let (root, home) = local(&[]);
    let server = FakeServer::start(&[("photos/", ""), ("photos/a.jpg", "aaa"), ("photos/b.jpg", "bbb")], Behaviour::AddsDuringMove);
    let api = server.api();
    let item = api.stat("media/photos").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(api, item)], destination: home, parent: "home".into() };
    let (asked, outcome, _) = moved(&job);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!((fs::read_to_string(root.0.join("photos/a.jpg")).unwrap(), fs::read_to_string(root.0.join("photos/b.jpg")).unwrap()), ("aaa".into(), "bbb".into()));
    assert!(!root.0.join("photos/new.jpg").exists(), "it came after the folder was read");
    assert_eq!(server.file("photos/new.jpg").as_deref(), Some(&b"new"[..]), "what arrived during the move stays");
    assert_eq!((server.file("photos/a.jpg"), server.file("photos/b.jpg")), (None, None), "what was copied left");
    assert!(server.file("photos/").is_some(), "so does the folder that holds it");
    assert_eq!(outcome.kept, ["photos"]);
}

#[test]
fn a_folder_moved_to_a_server_leaves_only_what_it_copied() {
    let (root, home) = local(&[("photos/a.jpg", "aaa"), ("photos/b.jpg", "bbb"), ("music/c.mp3", "ccc")]);
    let server = FakeServer::start(&[("photos/", ""), ("photos/a.jpg", "old")], Behaviour::Works);
    let items = ["home/photos", "home/music"].map(|path| (home.clone(), home.stat(path).unwrap())).to_vec();
    let job = Job { mode: Mode::Move, items, destination: server.api(), parent: "media".into() };
    // A photo is saved into the folder while the move asks about a.jpg.
    let added = root.0.join("photos/new.jpg");
    let ask = |question: Question, _| match question {
        Question::Conflict { name, .. } if name == "photos" => (Answer::Merge, false),
        Question::Conflict { name, .. } if name == "a.jpg" => {
            fs::write(&added, "new").unwrap();
            (Answer::Replace, false)
        }
        question => panic!("nothing else to ask: {question:?}"),
    };
    let outcome = run(&job, &ask).unwrap();
    let on_server = ["photos/a.jpg", "photos/b.jpg", "music/c.mp3"].map(|name| server.file(name).map(|bytes| String::from_utf8(bytes).unwrap()));
    assert_eq!(on_server, ["aaa", "bbb", "ccc"].map(|bytes| Some(bytes.to_string())));
    assert_eq!(fs::read_to_string(&added).unwrap(), "new", "what arrived during the move stays");
    assert!(!root.0.join("photos/a.jpg").exists() && !root.0.join("photos/b.jpg").exists(), "what was copied left");
    assert!(!root.0.join("music").exists(), "a folder the move emptied goes");
    assert_eq!(outcome.kept, ["photos"]);
}

#[test]
fn a_cut_download_keeps_the_server_original() {
    let (root, home) = local(&[]);
    let server = FakeServer::start(&[("report.pdf", "server bytes")], Behaviour::CutsDownloads);
    let api = server.api();
    let item = api.stat("media/report.pdf").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(api, item)], destination: home, parent: "home".into() };
    let (asked, outcome, _) = moved(&job);
    assert!(matches!(&asked[..], [Question::Failed { .. }]), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
    assert!(!root.0.join("report.pdf").exists(), "no partial file is left");
    assert_eq!(server.file("report.pdf").as_deref(), Some(&b"server bytes"[..]));
    assert!(server.requests().iter().all(|line| !line.starts_with("DELETE")), "{:?}", server.requests());
}

#[test]
fn a_retried_download_counts_its_bytes_once() {
    let (root, home) = local(&[]);
    let server = FakeServer::start(&[("report.pdf", "server bytes")], Behaviour::CutFirstDownload);
    let api = server.api();
    let item = api.stat("media/report.pdf").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(api, item)], destination: home, parent: "home".into() };
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |question: Question, _| {
        asked.borrow_mut().push(question);
        (Answer::Retry, false)
    };
    let progress = Progress::default();
    let outcome = progress.scope(|| {
        super::measure(&job);
        run(&job, &ask).unwrap()
    });
    assert_eq!(asked.borrow().len(), 1, "asked once on the cut download");
    assert_eq!(outcome, Outcome { done: 1, skipped: 0, kept: Vec::new() });
    assert_eq!(fs::read_to_string(root.0.join("report.pdf")).unwrap(), "server bytes");
    assert_eq!(server.file("report.pdf"), None);
    assert_eq!((progress.done(), progress.total()), (12, 12), "partial bytes from the failed download are not double-counted");
}

#[test]
fn a_retried_multi_chunk_upload_counts_its_bytes_once() {
    let payload = vec![b'x'; 1024 * 1024 + 512];
    let (root, home) = local(&[]);
    fs::write(root.0.join("big.bin"), &payload).unwrap();
    let server = FakeServer::start(&[], Behaviour::FailSecondUploadChunkOnce);
    let item = home.stat("home/big.bin").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(home.clone(), item)], destination: server.api(), parent: "media".into() };
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |question: Question, _| {
        asked.borrow_mut().push(question);
        (Answer::Retry, false)
    };
    let progress = Progress::default();
    let outcome = progress.scope(|| {
        super::measure(&job);
        run(&job, &ask).unwrap()
    });
    let expected = payload.len() as u64;
    assert_eq!(asked.borrow().len(), 1, "asked once when chunk 2 failed");
    assert_eq!(outcome, Outcome { done: 1, skipped: 0, kept: Vec::new() });
    assert_eq!(server.file("big.bin").as_deref(), Some(payload.as_slice()));
    assert!(!root.0.join("big.bin").exists());
    assert!(root.0.join(".local/share/Trash/files/big.bin").is_file());
    assert_eq!((progress.done(), progress.total()), (expected, expected), "chunk 1 from the failed upload is not double-counted");
}

