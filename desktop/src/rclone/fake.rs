//! `rclone rcd`, faked for tests: each start is a loopback server with its
//! own user and password that answers the rc calls BoxBox makes as rclone
//! 1.76 does, and records them. Its Google Drive is the one rclone showed
//! on the VM against a fake Drive (`scripts/rclone-lab`): two `report.txt`
//! files, a Doc, a form, the folder Docs, and shortcuts to Docs, to the
//! second report and to a deleted file.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::rcd::{Endpoint, Launch, Launched, Process, Rcd};
use crate::google::fake::{FakeServer, Reply};

/// One rc call as the fake heard it.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    pub path: String,
    pub input: Value,
    /// It carried the user and password of the start it reached.
    pub authorized: bool,
}

struct Job {
    finished: bool,
    error: String,
    stopped: bool,
}

struct State {
    launches: u64,
    /// The start that is running; an older one is dead.
    current: u64,
    alive: bool,
    die_on_next_call: bool,
    calls: Vec<Call>,
    version: [u64; 3],
    query: bool,
    locked: bool,
    /// The config is encrypted, and rclone dies on the first call that reads it, as 1.67 does.
    dies_at_locked_config: bool,
    /// Each remote's config section, in rclone's order.
    remotes: Vec<(String, Value)>,
    /// Listings by the Drive ID they are asked for.
    folders: HashMap<String, Value>,
    /// Bytes by Drive ID, and `<id>.<extension>` for a conversion.
    files: HashMap<String, Vec<u8>>,
    /// The running start's jobs: a new start knows nothing of the last one's.
    jobs: HashMap<u64, Arc<Mutex<Job>>>,
    /// How long the copy of each chunk takes, so a test can catch it running.
    chunk_pause: Duration,
    /// Remotes whose account is slow: their calls wait until released.
    held: HashSet<String>,
    /// The inode of each file copyid wrote.
    #[cfg(unix)]
    written: Vec<u64>,
    /// The thread each process was stopped on.
    stopped_on: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct FakeRclone {
    state: Arc<Mutex<State>>,
}

pub(crate) const SECOND_REPORT: &[u8] = b"SECOND report: these are the bytes BoxBox must get\n";

fn item(name: &str, id: &str, mime: &str, size: i64, dir: bool) -> Value {
    json!({"Path": name, "Name": name, "Size": size, "MimeType": mime, "ModTime": "2026-01-02T03:04:05.000Z", "IsDir": dir, "ID": id})
}

fn my_drive() -> Value {
    json!([
        item("Docs", "fDocs", "inode/directory", 0, true),
        item("Docs link", "fDocs\tsFolder1", "inode/directory", 0, true),
        item("Plan", "gDoc1", "application/vnd.google-apps.document", -1, false),
        item("Survey", "gForm1", "application/vnd.google-apps.form", -1, false),
        item("gone link", "sGone1", "application/vnd.google-apps.shortcut.dangling", 0, false),
        item("report link", "dupB\tsFile1", "text/plain", SECOND_REPORT.len() as i64, false),
        {"Path": "report.txt", "Name": "report.txt", "Size": 6, "MimeType": "text/plain", "ModTime": "2025-05-05T05:05:05.000Z", "IsDir": false, "ID": "dupA"},
        item("report.txt", "dupB", "text/plain", SECOND_REPORT.len() as i64, false),
    ])
}

impl FakeRclone {
    pub(crate) fn new() -> Self {
        let remotes = vec![
            ("Personal Drive".to_string(), json!({"type": "drive", "scope": "drive.readonly", "token": "{\"access_token\":\"never-kept\"}"})),
            ("photos".to_string(), json!({"type": "s3", "provider": "AWS"})),
            ("work".to_string(), json!({"type": "drive", "team_drive": "0ABCteam", "token": "{}"})),
        ];
        let folders = HashMap::from([
            ("root".to_string(), my_drive()),
            ("fDocs".to_string(), json!([item("deep", "fDeep", "inode/directory", 0, true), item("inner.txt", "inner1", "text/plain", 11, false)])),
            ("0ABCteam".to_string(), json!([item("team.txt", "team1", "text/plain", 4, false)])),
        ]);
        let files = HashMap::from([
            ("dupA".to_string(), b"first!".to_vec()),
            ("dupB".to_string(), SECOND_REPORT.to_vec()),
            ("inner1".to_string(), b"inner text\n".to_vec()),
            ("gDoc1.docx".to_string(), b"PK fake docx of Plan".to_vec()),
            ("gDoc1.pdf".to_string(), b"%PDF-1.4 fake pdf of Plan".to_vec()),
        ]);
        let state = State {
            launches: 0,
            current: 0,
            alive: false,
            die_on_next_call: false,
            calls: Vec::new(),
            version: [1, 76, 1],
            query: true,
            locked: false,
            dies_at_locked_config: false,
            remotes,
            folders,
            files,
            jobs: HashMap::new(),
            chunk_pause: Duration::from_millis(10),
            held: HashSet::new(),
            #[cfg(unix)]
            written: Vec::new(),
            stopped_on: Vec::new(),
        };
        Self { state: Arc::new(Mutex::new(state)) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// What starts this fake, as `detect::program` starts rclone.
    pub(crate) fn launcher(&self) -> Box<dyn Launch> {
        Box::new(FakeLaunch(self.state.clone()))
    }

    pub(crate) fn rcd(&self) -> Rcd {
        Rcd::new(self.launcher())
    }

    pub(crate) fn launches(&self) -> u64 {
        self.state().launches
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        self.state().calls.clone()
    }

    /// The paths of every call so far.
    pub(crate) fn paths(&self) -> Vec<String> {
        self.state().calls.iter().map(|call| call.path.clone()).collect()
    }

    pub(crate) fn alive(&self) -> bool {
        self.state().alive
    }

    /// Waits until the process has been stopped, which happens on a thread of its own.
    pub(crate) fn wait_stopped(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.alive() {
            assert!(std::time::Instant::now() < deadline, "rclone was stopped");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The name of the thread each process was stopped on.
    pub(crate) fn stopped_on(&self) -> Vec<String> {
        self.state().stopped_on.clone()
    }

    /// The inode of each file copyid wrote, so a test can tell it moved rather than copied.
    #[cfg(unix)]
    pub(crate) fn written(&self) -> Vec<u64> {
        self.state().written.clone()
    }

    /// The process dies, as `kill -9` ends it.
    pub(crate) fn kill(&self) {
        self.state().alive = false;
    }

    /// The process dies as the next call reaches it.
    pub(crate) fn die_on_next_call(&self) {
        self.state().die_on_next_call = true;
    }

    pub(crate) fn set_version(&self, version: [u64; 3]) {
        self.state().version = version;
    }

    /// A Google Drive backend from before `query`.
    pub(crate) fn without_query(&self) {
        self.state().query = false;
    }

    /// The config is encrypted and RCLONE_CONFIG_PASS is not set.
    pub(crate) fn lock(&self) {
        self.state().locked = true;
    }

    /// The config is encrypted and RCLONE_CONFIG_PASS is not set, and
    /// rclone dies on the first call that reads it, saying why, as 1.67 does.
    pub(crate) fn die_at_locked_config(&self) {
        self.state().dies_at_locked_config = true;
    }

    pub(crate) fn set_remotes(&self, remotes: Vec<(&str, Value)>) {
        self.state().remotes = remotes.into_iter().map(|(name, section)| (name.to_string(), section)).collect();
    }

    /// Calls on `remote` wait from now on, as a slow or rate-limited account's do; the others go on.
    #[cfg(target_os = "linux")]
    pub(crate) fn hold(&self, remote: &str) {
        self.state().held.insert(remote.to_string());
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn release(&self, remote: &str) {
        self.state().held.remove(remote);
    }

    /// What listing the folder `id` gives, as rclone's `operations/list` answers.
    pub(crate) fn set_folder(&self, id: &str, listing: Value) {
        self.state().folders.insert(id.to_string(), listing);
    }

    pub(crate) fn set_file(&self, id: &str, bytes: &[u8]) {
        self.state().files.insert(id.to_string(), bytes.to_vec());
    }

    pub(crate) fn set_chunk_pause(&self, pause: Duration) {
        self.state().chunk_pause = pause;
    }

    /// Whether every job copyid started has finished or was stopped.
    pub(crate) fn jobs_stopped(&self) -> Vec<bool> {
        self.state().jobs.values().map(|job| job.lock().unwrap().stopped).collect()
    }
}

struct FakeLaunch(Arc<Mutex<State>>);

impl Launch for FakeLaunch {
    fn launch(&self) -> Result<Launched> {
        let generation = {
            let mut state = self.0.lock().unwrap();
            state.launches += 1;
            state.current = state.launches;
            state.alive = true;
            state.jobs.clear();
            state.current
        };
        let (user, password) = (format!("user-{generation}"), format!("password-{generation}"));
        let expected = super::rcd::basic(&user, &password);
        let state = self.0.clone();
        let handler = move |request: &crate::google::fake::Request| {
            let mut locked = state.lock().unwrap();
            let path = request.path().trim_start_matches('/').to_string();
            if locked.current != generation || !locked.alive {
                return Reply::nothing();
            }
            if locked.die_on_next_call && path != "core/pid" {
                locked.die_on_next_call = false;
                locked.alive = false;
                return Reply::nothing();
            }
            let input: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
            let authorized = request.header("authorization") == Some(expected.as_str());
            locked.calls.push(Call { path: path.clone(), input: input.clone(), authorized });
            if !authorized {
                return Reply::status(401, r#"{"error":"Unauthorized"}"#);
            }
            let reads_config = (path.starts_with("config/") && path != "config/providers") || path.starts_with("operations/") || path.starts_with("backend/");
            if locked.dies_at_locked_config && reads_config {
                locked.alive = false;
                return Reply::nothing();
            }
            while input["fs"].as_str().is_some_and(|fs| locked.held.contains(&parse_fs(fs).0)) {
                drop(locked);
                std::thread::sleep(Duration::from_millis(10));
                locked = state.lock().unwrap();
                if locked.current != generation || !locked.alive {
                    return Reply::nothing();
                }
            }
            answer(&mut locked, &state, generation, &path, &input)
        };
        // Where rclone itself would answer: a socket in a private folder, or a loopback port.
        #[cfg(unix)]
        let (endpoint, server, folder) = {
            let folder = super::rcd::socket_folder()?;
            let socket = folder.path().join("rc.sock");
            (Endpoint::Socket(socket.clone()), FakeServer::start_unix(&socket, handler), folder)
        };
        #[cfg(not(unix))]
        let (endpoint, server) = {
            let server = FakeServer::start(handler);
            (Endpoint::Port(server.url.rsplit(':').next().and_then(|port| port.parse().ok()).expect("a port")), server)
        };
        let process = FakeProcess {
            state: self.0.clone(),
            generation,
            _server: server,
            #[cfg(unix)]
            _folder: folder,
        };
        Ok(Launched { endpoint, user, password, process: Box::new(process) })
    }
}

struct FakeProcess {
    state: Arc<Mutex<State>>,
    generation: u64,
    _server: FakeServer,
    #[cfg(unix)]
    _folder: crate::transfer::TempDir,
}

impl Process for FakeProcess {
    fn ended(&mut self) -> Option<String> {
        let state = self.state.lock().unwrap();
        let said = if state.dies_at_locked_config { LOCKED_1_67 } else { "killed" };
        (state.current != self.generation || !state.alive).then(|| said.to_string())
    }
}

impl Drop for FakeProcess {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.stopped_on.push(std::thread::current().name().unwrap_or_default().to_string());
        if state.current == self.generation {
            state.alive = false;
        }
    }
}

fn refuse(status: u16, message: &str) -> Reply {
    Reply::status(status, json!({"error": message, "status": status}).to_string())
}

const LOCKED: &str = "panic received: fatal error: Failed to load config file \"/home/ann/.config/rclone/rclone.conf\": unable to decrypt configuration and not allowed to ask for password - set RCLONE_CONFIG_PASS to your configuration password";

const LOCKED_1_67: &str = "2026/12/25 06:11:09 Failed to load config file \"/home/ann/.config/rclone/rclone.conf\": unable to decrypt configuration and not allowed to ask for password - set RCLONE_CONFIG_PASS to your configuration password";

/// The remote, its root folder override and its export format, from a
/// connection string such as `Personal Drive,root_folder_id=root,export_formats=docx:`.
fn parse_fs(fs: &str) -> (String, HashMap<String, String>) {
    let fs = fs.strip_suffix(':').unwrap_or(fs);
    let mut parts = fs.split(',');
    let name = parts.next().unwrap_or_default().to_string();
    let options = parts.filter_map(|part| part.split_once('=')).map(|(key, value)| (key.to_string(), value.to_string())).collect();
    (name, options)
}

fn answer(state: &mut State, shared: &Arc<Mutex<State>>, generation: u64, path: &str, input: &Value) -> Reply {
    match path {
        "core/pid" => Reply::json(json!({"pid": 4000 + generation}).to_string()),
        "core/version" => Reply::json(json!({"version": format!("v{}.{}.{}", state.version[0], state.version[1], state.version[2]), "decomposed": state.version}).to_string()),
        "config/providers" => {
            let mut commands = vec![json!({"Name": "get"}), json!({"Name": "copyid"})];
            if state.query {
                commands.push(json!({"Name": "query"}));
            }
            Reply::json(json!({"providers": [{"Name": "local", "CommandHelp": null}, {"Name": "drive", "Options": [], "CommandHelp": commands}]}).to_string())
        }
        "config/listremotes" if state.locked => refuse(500, LOCKED),
        "config/listremotes" => Reply::json(json!({"remotes": state.remotes.iter().map(|(name, _)| name).collect::<Vec<_>>()}).to_string()),
        "config/get" if state.locked => refuse(500, LOCKED),
        "config/get" => {
            let name = input["name"].as_str().unwrap_or_default();
            Reply::json(state.remotes.iter().find(|(remote, _)| remote == name).map_or_else(|| json!({}), |(_, section)| section.clone()).to_string())
        }
        "operations/list" | "operations/about" | "backend/command" => {
            let (name, options) = parse_fs(input["fs"].as_str().unwrap_or_default());
            if state.locked {
                return refuse(500, LOCKED);
            }
            if !state.remotes.iter().any(|(remote, _)| *remote == name) {
                return refuse(500, &format!("didn't find section in config file (\"{name}\")"));
            }
            match path {
                "operations/list" => {
                    let folder = options.get("root_folder_id").map_or("", String::as_str);
                    Reply::json(json!({"list": state.folders.get(folder).cloned().unwrap_or_else(|| json!([]))}).to_string())
                }
                "operations/about" => Reply::json(r#"{"free":14997500000,"other":500000,"total":15000000000,"trashed":1000,"used":2000000}"#),
                _ => command(state, shared, generation, &options, input),
            }
        }
        "job/status" => match state.jobs.get(&input["jobid"].as_u64().unwrap_or_default()) {
            Some(job) => {
                let job = job.lock().unwrap();
                Reply::json(json!({"finished": job.finished, "success": job.finished && job.error.is_empty(), "error": job.error}).to_string())
            }
            None => refuse(500, "job not found"),
        },
        "job/stop" => match state.jobs.get(&input["jobid"].as_u64().unwrap_or_default()) {
            Some(job) => {
                job.lock().unwrap().stopped = true;
                Reply::json("{}")
            }
            None => refuse(500, "job not found"),
        },
        _ => refuse(404, &format!("couldn't find method \"{path}\"")),
    }
}

/// `backend/command`: copyid, which writes the file where it is told, a
/// chunk at a time, as rclone does with `Inplace`. It stops when told to,
/// and when the process that runs it ends.
fn command(state: &mut State, shared: &Arc<Mutex<State>>, generation: u64, options: &HashMap<String, String>, input: &Value) -> Reply {
    if input["command"] != "copyid" {
        return refuse(404, "command not found");
    }
    let (Some(id), Some(destination)) = (input["arg"][0].as_str(), input["arg"][1].as_str()) else { return refuse(500, "need an id and a destination") };
    let key = match options.get("export_formats") {
        Some(extension) => format!("{id}.{extension}"),
        None => id.to_string(),
    };
    let Some(bytes) = state.files.get(&key).cloned() else {
        return refuse(404, &format!("command \"copyid\" failed: failed copyid \"{id}\" to \"{destination}\": couldn't find id: googleapi: Error 404: File not found: {id}., notFound"));
    };
    let destination = std::path::PathBuf::from(destination);
    let mut file = match std::fs::File::create(&destination) {
        Ok(file) => file,
        Err(error) => return refuse(500, &format!("command \"copyid\" failed: {error}")),
    };
    #[cfg(unix)]
    state.written.push(std::os::unix::fs::MetadataExt::ino(&file.metadata().unwrap()));
    static JOBS: AtomicU64 = AtomicU64::new(1);
    let jobid = JOBS.fetch_add(1, Ordering::Relaxed);
    let job = Arc::new(Mutex::new(Job { finished: false, error: String::new(), stopped: false }));
    state.jobs.insert(jobid, job.clone());
    let (pause, shared) = (state.chunk_pause, shared.clone());
    std::thread::spawn(move || {
        use std::io::Write as _;
        for chunk in bytes.chunks(bytes.len().div_ceil(3).max(1)) {
            std::thread::sleep(pause);
            if job.lock().unwrap().stopped {
                drop(file);
                let _ = std::fs::remove_file(&destination);
                let mut job = job.lock().unwrap();
                (job.finished, job.error) = (true, "copyid failed: context canceled".into());
                return;
            }
            // The process died, and its copy with it.
            let ended = {
                let state = shared.lock().unwrap();
                state.current != generation || !state.alive
            };
            if ended {
                return;
            }
            file.write_all(chunk).unwrap();
            file.flush().unwrap();
        }
        job.lock().unwrap().finished = true;
    });
    Reply::json(json!({"jobid": jobid}).to_string())
}

mod tests {
    use super::*;
    use crate::api::drive::files_test::Scratch;

    #[test]
    fn a_new_start_knows_nothing_of_the_copies_of_one_that_died() {
        let rclone = FakeRclone::new();
        rclone.set_chunk_pause(Duration::from_millis(200));
        let rcd = rclone.rcd();
        let dir = Scratch::new();
        let destination = dir.0.join("copy");
        let copy = json!({"command": "copyid", "fs": "Personal Drive,root_folder_id=root:", "arg": ["dupB", destination.to_str().unwrap()], "_async": true});
        let started: Value = rcd.call("backend/command", &copy).unwrap();
        rclone.kill();
        rcd.call::<Value>("core/version", &json!({})).unwrap();
        assert_eq!(rclone.launches(), 2);
        let error = rcd.call::<Value>("job/status", &json!({"jobid": started["jobid"]})).unwrap_err();
        assert!(format!("{error:#}").contains("job not found"), "{error:#}");
        // The copy wrote nothing more once its process had died.
        std::thread::sleep(Duration::from_millis(800));
        assert!(std::fs::metadata(&destination).unwrap().len() < SECOND_REPORT.len() as u64);
    }
}
