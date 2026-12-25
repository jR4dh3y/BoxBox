//! Google Drive, faked in memory for upload tests: listings and lookups by
//! name, folders, multipart and resumable uploads, new versions of a file,
//! and IDs handed out ahead. Faults drop a chunk part way, answer with 503s,
//! take no chunks, lose a create's answer, or keep other bytes than were
//! sent. Anything it does not answer goes to an extra handler, such as a
//! token endpoint.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use md5::{Digest as _, Md5};

use super::fake::{Delivery, FakeServer, Reply, Request};

pub(crate) const FOLDER: &str = "application/vnd.google-apps.folder";

/// An item Drive holds.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub id: String,
    pub name: String,
    pub parent: String,
    pub mime_type: String,
    /// `None` for a folder or a Google document.
    pub bytes: Option<Vec<u8>>,
    /// How many times its bytes were uploaded.
    pub versions: usize,
}

/// What goes wrong, each once unless it says otherwise.
#[derive(Default)]
pub(crate) struct Faults {
    /// Hangs up after this many bytes of the chunk that starts at this offset.
    pub cut_chunk: Option<(u64, usize)>,
    /// Answers this many chunks with 503 before taking one.
    pub failing_chunks: usize,
    /// From the chunk that starts at this offset on, answers this many
    /// chunks with 308 and what it held before, keeping none of them.
    pub stalled: Option<(u64, usize)>,
    /// Answers this many creates of folders and multipart files with 503.
    pub failing_creates: usize,
    /// Makes this many creates, then hangs up instead of answering.
    pub lost_answers: usize,
    /// Keeps a byte more than every upload sent, so its MD5 differs.
    pub corrupt: bool,
    /// Cuts the answer to the chunk that finishes an upload short.
    pub cut_last_answer: bool,
    /// Told the end of each chunk taken.
    pub on_chunk: Option<Box<dyn Fn(u64) + Send>>,
}

struct Session {
    /// The new file's metadata, or the ID of the file it gives a new version.
    into: Into,
    total: u64,
    received: Vec<u8>,
}

enum Into {
    New { id: String, name: String, parent: String },
    Version(String),
}

#[derive(Default)]
struct State {
    files: Vec<Stored>,
    sessions: HashMap<String, Session>,
    /// Finished sessions and the file each made.
    finished: HashMap<String, String>,
    abandoned: Vec<String>,
    faults: Faults,
    next: usize,
}

impl State {
    fn number(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    fn file(&self, id: &str) -> Option<&Stored> {
        self.files.iter().find(|file| file.id == id)
    }

    /// Stores what an upload sent, as the file `into` names.
    fn keep(&mut self, into: Into, bytes: Vec<u8>) -> Stored {
        let mut bytes = bytes;
        if self.faults.corrupt {
            bytes.push(b'!');
        }
        match into {
            Into::New { id, name, parent } => {
                let made = Stored { id, name, parent, mime_type: "application/octet-stream".into(), bytes: Some(bytes), versions: 1 };
                self.files.push(made.clone());
                made
            }
            Into::Version(id) => {
                let file = self.files.iter_mut().find(|file| file.id == id).expect("a file to give a new version");
                file.bytes = Some(bytes);
                file.versions += 1;
                file.clone()
            }
        }
    }
}

pub(crate) struct FakeDrive {
    pub server: FakeServer,
    state: Arc<Mutex<State>>,
}

impl FakeDrive {
    pub fn start() -> Self {
        Self::start_with(|_| None)
    }

    /// As `start`; `extra` answers what Drive does not.
    pub fn start_with(extra: impl Fn(&Request) -> Option<Reply> + Send + 'static) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let (cutting, answering) = (state.clone(), state.clone());
        let url = Arc::new(std::sync::OnceLock::<String>::new());
        let base = url.clone();
        let server = FakeServer::start_cutting(
            move |request| {
                let mut state = cutting.lock().unwrap();
                let (at, after) = state.faults.cut_chunk?;
                let starts = request.header("content-range").and_then(|range| range.strip_prefix("bytes ")).and_then(|range| range.split('-').next()).and_then(|start| start.parse::<u64>().ok());
                (request.method == "PUT" && starts == Some(at)).then(|| {
                    state.faults.cut_chunk = None;
                    after
                })
            },
            move |request| answer(&mut answering.lock().unwrap(), base.get().unwrap(), request).or_else(|| extra(request)).unwrap_or_else(|| Reply::status(404, NOT_FOUND)),
        );
        url.set(server.url.clone()).unwrap();
        Self { server, state }
    }

    pub fn faults(&self, set: impl FnOnce(&mut Faults)) {
        set(&mut self.state.lock().unwrap().faults);
    }

    pub fn add_folder(&self, parent: &str, name: &str) -> String {
        self.add(parent, name, FOLDER, None)
    }

    pub fn add_file(&self, parent: &str, name: &str, bytes: &[u8]) -> String {
        self.add(parent, name, "text/plain", Some(bytes.to_vec()))
    }

    pub fn add(&self, parent: &str, name: &str, mime_type: &str, bytes: Option<Vec<u8>>) -> String {
        let mut state = self.state.lock().unwrap();
        let id = format!("item{}", state.number());
        state.files.push(Stored { id: id.clone(), name: name.into(), parent: parent.into(), mime_type: mime_type.into(), bytes, versions: 1 });
        id
    }

    pub fn files(&self) -> Vec<Stored> {
        self.state.lock().unwrap().files.clone()
    }

    /// The items in `parent` named `name`.
    pub fn named(&self, parent: &str, name: &str) -> Vec<Stored> {
        self.files().into_iter().filter(|file| file.parent == parent && file.name == name).collect()
    }

    /// Sessions that were ended before they finished.
    pub fn abandoned(&self) -> Vec<String> {
        self.state.lock().unwrap().abandoned.clone()
    }

    /// Upload sessions still open.
    pub fn open_sessions(&self) -> usize {
        self.state.lock().unwrap().sessions.len()
    }
}

const NOT_FOUND: &str = r#"{"error":{"code":404,"message":"File not found.","errors":[{"reason":"notFound"}]}}"#;

fn wire(file: &Stored) -> serde_json::Value {
    let mut value = serde_json::json!({
        "id": file.id,
        "name": file.name,
        "mimeType": file.mime_type,
        "modifiedTime": "2026-01-02T03:04:05Z",
        "owners": [{ "displayName": "Ann" }],
        "capabilities": { "canDownload": true },
        "webViewLink": format!("https://drive.google.com/file/d/{}/view", file.id),
    });
    if let Some(bytes) = &file.bytes {
        value["size"] = bytes.len().to_string().into();
        value["md5Checksum"] = hex::encode(Md5::digest(bytes)).into();
    }
    value
}

fn json(value: serde_json::Value) -> Reply {
    Reply::json(value.to_string())
}

/// `'<parent>' in parents and [name = '<name>' and ]trashed = false`.
fn parse_query(query: &str) -> Option<(String, Option<String>)> {
    let (parent, rest) = query.strip_prefix('\'')?.split_once("' in parents and ")?;
    if rest == "trashed = false" {
        return Some((parent.into(), None));
    }
    let quoted = rest.strip_prefix("name = '")?.strip_suffix("' and trashed = false")?;
    let mut name = String::new();
    let mut letters = quoted.chars();
    while let Some(letter) = letters.next() {
        name.push(if letter == '\\' { letters.next()? } else { letter });
    }
    Some((parent.into(), Some(name)))
}

/// The metadata and the media of a `multipart/related` body.
fn parts(request: &Request) -> Option<(serde_json::Value, Vec<u8>)> {
    let boundary = request.header("content-type")?.split_once("boundary=")?.1.to_string();
    let body = &request.body;
    let find = |needle: &[u8], from: usize| body[from..].windows(needle.len()).position(|window| window == needle).map(|at| at + from);
    let opening = format!("--{boundary}\r\n");
    let between = format!("\r\n--{boundary}\r\n");
    let closing = format!("\r\n--{boundary}--");
    let metadata_start = find(b"\r\n\r\n", find(opening.as_bytes(), 0)?)? + 4;
    let metadata_end = find(between.as_bytes(), metadata_start)?;
    let media_start = find(b"\r\n\r\n", metadata_end + 2)? + 4;
    let media_end = find(closing.as_bytes(), media_start)?;
    Some((serde_json::from_slice(&body[metadata_start..metadata_end]).ok()?, body[media_start..media_end].to_vec()))
}

/// A 503 for a create, while the faults ask for one.
fn fault(state: &mut State) -> Option<Reply> {
    if state.faults.failing_creates > 0 {
        state.faults.failing_creates -= 1;
        return Some(Reply::status(503, r#"{"error":{"code":503,"message":"Backend Error"}}"#));
    }
    None
}

/// What a create's answer becomes: lost, if the faults say so.
fn delivered(state: &mut State, reply: Reply) -> Reply {
    match state.faults.lost_answers > 0 {
        true => {
            state.faults.lost_answers -= 1;
            reply.delivered(Delivery::Nothing)
        }
        false => reply,
    }
}

/// Google's refusal of a create whose ID is in use.
fn taken(state: &State, id: &str) -> Option<Reply> {
    state.file(id).map(|_| Reply::status(409, r#"{"error":{"code":409,"message":"A file already exists with the provided ID.","errors":[{"reason":"fileIdInUse"}]}}"#))
}

fn answer(state: &mut State, url: &str, request: &Request) -> Option<Reply> {
    let path = request.path();
    let method = request.method.as_str();
    if let Some(rest) = path.strip_prefix("/upload/drive/v3/files") {
        return Some(upload(state, url, request, rest.strip_prefix('/')));
    }
    let rest = path.strip_prefix("/drive/v3")?;
    Some(match (method, rest) {
        ("GET", "/about") => Reply::json(r#"{"storageQuota":{"limit":"1000000000","usage":"100"}}"#),
        ("GET", "/files/generateIds") => {
            let count: usize = request.query("count").and_then(|count| count.parse().ok()).unwrap_or(10);
            let ids: Vec<String> = (0..count).map(|_| format!("gen{}", state.number())).collect();
            json(serde_json::json!({ "kind": "drive#generatedIds", "space": "drive", "ids": ids }))
        }
        ("GET", "/files") => {
            let (parent, name) = parse_query(&request.query("q")?)?;
            let files: Vec<serde_json::Value> = state.files.iter().filter(|file| file.parent == parent && name.as_ref().is_none_or(|name| file.name == *name)).map(wire).collect();
            json(serde_json::json!({ "files": files }))
        }
        ("POST", "/files") => {
            let metadata: serde_json::Value = serde_json::from_slice(&request.body).ok()?;
            if let Some(reply) = fault(state) {
                return Some(reply);
            }
            let id = metadata["id"].as_str().map_or_else(|| format!("new{}", state.number()), str::to_string);
            if let Some(reply) = taken(state, &id) {
                return Some(reply);
            }
            let made = Stored {
                id,
                name: metadata["name"].as_str()?.into(),
                parent: metadata["parents"][0].as_str()?.into(),
                mime_type: metadata["mimeType"].as_str()?.into(),
                bytes: None,
                versions: 0,
            };
            state.files.push(made.clone());
            delivered(state, json(wire(&made)))
        }
        ("GET", files) => {
            let id = files.strip_prefix("/files/")?;
            match state.file(id) {
                Some(file) if request.query("alt").as_deref() == Some("media") => Reply::bytes("application/octet-stream", file.bytes.clone().unwrap_or_default()),
                Some(file) => json(wire(file)),
                None => Reply::status(404, NOT_FOUND),
            }
        }
        _ => return None,
    })
}

fn upload(state: &mut State, url: &str, request: &Request, id: Option<&str>) -> Reply {
    let kind = request.query("uploadType").unwrap_or_default();
    let into = |metadata: &serde_json::Value, state: &mut State| match id {
        Some(id) => Into::Version(id.to_string()),
        None => Into::New {
            id: metadata["id"].as_str().map_or_else(|| format!("new{}", state.number()), str::to_string),
            name: metadata["name"].as_str().unwrap_or_default().into(),
            parent: metadata["parents"][0].as_str().unwrap_or("root").into(),
        },
    };
    match (request.method.as_str(), kind.as_str()) {
        ("POST" | "PATCH", "multipart") => {
            let Some((metadata, bytes)) = parts(request) else { return Reply::status(400, r#"{"error":{"code":400,"message":"Bad multipart body"}}"#) };
            if let Some(reply) = fault(state) {
                return reply;
            }
            let into = into(&metadata, state);
            if let Into::New { id, .. } = &into {
                if let Some(reply) = taken(state, id) {
                    return reply;
                }
            }
            let made = state.keep(into, bytes);
            delivered(state, json(wire(&made)))
        }
        ("POST" | "PATCH", "resumable") => {
            let metadata: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let total = request.header("x-upload-content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
            let into = into(&metadata, state);
            if let Into::New { id, .. } = &into {
                if let Some(reply) = taken(state, id) {
                    return reply;
                }
            }
            let session = format!("s{}", state.number());
            state.sessions.insert(session.clone(), Session { into, total, received: Vec::new() });
            Reply::json("").header("Location", format!("{url}/upload/drive/v3/files?uploadType=resumable&upload_id={session}"))
        }
        ("PUT", "resumable") => chunk(state, request),
        ("DELETE", "resumable") => {
            let session = request.query("upload_id").unwrap_or_default();
            state.sessions.remove(&session);
            state.abandoned.push(session);
            Reply::status(499, "")
        }
        _ => Reply::status(400, r#"{"error":{"code":400,"message":"Bad upload"}}"#),
    }
}

/// A chunk, or a question about how much arrived.
fn chunk(state: &mut State, request: &Request) -> Reply {
    let session = request.query("upload_id").unwrap_or_default();
    if let Some(id) = state.finished.get(&session) {
        let file = state.file(id).cloned().unwrap();
        return json(wire(&file));
    }
    let range = request.header("content-range").unwrap_or_default().strip_prefix("bytes ").unwrap_or_default().to_string();
    let Some(open) = state.sessions.get_mut(&session) else { return Reply::status(404, NOT_FOUND) };
    let held = |open: &Session| match open.received.len() {
        0 => Reply::status(308, ""),
        length => Reply::status(308, "").header("Range", format!("bytes=0-{}", length - 1)),
    };
    let Some((span, _)) = range.split_once('/') else { return Reply::status(400, "{}") };
    if span == "*" {
        return held(open);
    }
    let Some(start) = span.split('-').next().and_then(|start| start.parse::<usize>().ok()) else { return Reply::status(400, "{}") };
    if start > open.received.len() {
        return Reply::status(400, r#"{"error":{"code":400,"message":"A chunk skipped bytes"}}"#);
    }
    // What arrived before a hang-up is kept, as Google keeps it.
    if request.cut {
        open.received.truncate(start);
        open.received.extend_from_slice(&request.body);
        return Reply::status(200, "");
    }
    if state.faults.failing_chunks > 0 {
        state.faults.failing_chunks -= 1;
        return Reply::status(503, r#"{"error":{"code":503,"message":"Service Unavailable"}}"#);
    }
    if let Some((from, left)) = &mut state.faults.stalled {
        if start as u64 >= *from && *left > 0 {
            *left -= 1;
            return state.sessions.get(&session).map_or_else(|| Reply::status(404, NOT_FOUND), held);
        }
    }
    let Some(open) = state.sessions.get_mut(&session) else { return Reply::status(404, NOT_FOUND) };
    open.received.truncate(start);
    open.received.extend_from_slice(&request.body);
    let end = open.received.len() as u64;
    if let Some(told) = &state.faults.on_chunk {
        told(end);
    }
    let Some(open) = state.sessions.get(&session) else { return Reply::status(404, NOT_FOUND) };
    if end < open.total {
        return held(open);
    }
    let open = state.sessions.remove(&session).unwrap();
    let made = state.keep(open.into, open.received);
    state.finished.insert(session, made.id.clone());
    match std::mem::take(&mut state.faults.cut_last_answer) {
        true => json(wire(&made)).delivered(Delivery::Cut(10)),
        false => json(wire(&made)),
    }
}
