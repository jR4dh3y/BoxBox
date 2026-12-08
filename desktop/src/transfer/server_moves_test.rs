//! Moves between this computer and a server: the original goes only once the
//! other side holds the file, and the bytes count once towards the progress.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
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
}

/// A BoxBox server holding one folder, `media`, in memory. Records each request line.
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
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (held, log) = (files.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                serve(stream, &held, &log, behaviour);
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

fn serve(stream: std::net::TcpStream, files: &Mutex<BTreeMap<String, Vec<u8>>>, log: &Mutex<Vec<String>>, behaviour: Behaviour) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut length = 0;
    let mut directory = false;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) <= 2 {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
            directory |= name.eq_ignore_ascii_case("x-upload-type") && value.trim() == "directory";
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
        "GET" if path == "/files/list/media" => {
            // Folders are kept as `name/`; what is inside them is not listed here.
            let items: Vec<String> = files
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(name, data)| match name.strip_suffix('/') {
                    Some(folder) if !folder.contains('/') => Some(format!(r#"{{"name":"{folder}","size":0,"isDir":true}}"#)),
                    None if !name.contains('/') => Some(format!(r#"{{"name":"{name}","size":{},"isDir":false}}"#, data.len())),
                    _ => None,
                })
                .collect();
            json("200 OK", format!(r#"{{"path":"media","items":[{}]}}"#, items.join(",")))
        }
        "GET" => match name("/stream/download/media/").and_then(|name| files.lock().unwrap().get(&name).cloned()) {
            Some(data) if behaviour == Behaviour::CutsDownloads => {
                let promised = data.len() + 100;
                ("200 OK".to_string(), data, Some(promised))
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
            Some(name) => {
                let name = if directory { format!("{name}/") } else { name };
                files.lock().unwrap().insert(name, body);
                json("200 OK", r#"{"uploadId":"u","chunkIndex":0,"receivedChunks":1,"totalChunks":1,"complete":true}"#.into())
            }
            None => json("404 Not Found", r#"{"error":"not found"}"#.into()),
        },
        "DELETE" => {
            name("/files/media/").map(|name| files.lock().unwrap().remove(&name));
            ("204 No Content".to_string(), Vec::new(), None)
        }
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
fn a_file_moved_to_a_server_leaves_for_trash_once_the_upload_completes() {
    let (root, home) = local(&[("notes.txt", "eleven byte")]);
    let server = FakeServer::start(&[], Behaviour::Works);
    let item = home.stat("home/notes.txt").unwrap();
    let job = Job { mode: Mode::Move, items: vec![(home.clone(), item)], destination: server.api(), parent: "media".into() };
    let (asked, outcome, progress) = moved(&job);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(outcome, Outcome { done: 1, skipped: 0 });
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
    assert_eq!(outcome, Outcome { done: 0, skipped: 1 });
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
    assert_eq!(outcome, Outcome { done: 1, skipped: 0 });
    assert_eq!(fs::read_to_string(root.0.join("report.pdf")).unwrap(), "server bytes");
    assert_eq!(server.file("report.pdf"), None);
    let requests = server.requests();
    let downloaded = requests.iter().position(|line| line.starts_with("GET /api/v1/stream/download/")).unwrap();
    let deleted = requests.iter().position(|line| line.starts_with("DELETE /api/v1/files/media/report.pdf")).unwrap();
    assert!(downloaded < deleted, "{requests:?}");
    assert_eq!(progress, (12, 12), "the download counts once; the copy out of staging does not");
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
    assert_eq!(outcome, Outcome { done: 0, skipped: 1 });
    assert!(!root.0.join("report.pdf").exists(), "no partial file is left");
    assert_eq!(server.file("report.pdf").as_deref(), Some(&b"server bytes"[..]));
    assert!(server.requests().iter().all(|line| !line.starts_with("DELETE")), "{:?}", server.requests());
}

