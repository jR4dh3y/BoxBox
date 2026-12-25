//! One `rclone rcd` for the whole app: started on the first call, started
//! again when it has died, and stopped with the app. It answers only where
//! no other program can listen: on Linux a Unix socket in a folder only this
//! user can open, on Windows the loopback port rclone itself says it took.
//! A random user and password reach it through its environment, so other
//! users' `ps` cannot read them.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Read, Write};
#[cfg(unix)]
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::Deserialize;
use serde_json::{json, Value};

#[cfg(unix)]
use crate::transfer::TempDir;

/// rclone loads its backends before it listens; on a slow disk that takes a while.
const READY_WITHIN: Duration = Duration::from_secs(20);
#[cfg(not(unix))]
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// A large folder is listed in one answer, after rclone has read every page.
const READ_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_ANSWER_BYTES: u64 = 256 * 1024 * 1024;
/// The status line and headers before an answer.
const MAX_HEAD_BYTES: u64 = 64 * 1024;
/// What rclone said last before it stopped, for the reason.
const KEPT_LINES: usize = 20;

/// rclone answered a call with an error, or stopped as it started, saying why.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub message: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "rclone: {}", self.message)
    }
}

impl std::error::Error for Refusal {}

/// The rclone a call was for has stopped, and its jobs with it.
#[derive(Debug)]
pub(crate) struct Ended;

impl std::fmt::Display for Ended {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("rclone on this computer stopped.")
    }
}

impl std::error::Error for Ended {}

/// Starts a server that answers rclone's rc calls: rclone itself, or a test's fake.
pub(crate) trait Launch: Send + Sync {
    fn launch(&self) -> Result<Launched>;
}

pub(crate) struct Launched {
    pub endpoint: Endpoint,
    pub user: String,
    pub password: String,
    pub process: Box<dyn Process>,
}

/// Where a started server answers: a place only it can hold, so the
/// password is never sent to another program.
#[derive(Clone, Debug)]
pub(crate) enum Endpoint {
    /// A socket in a folder only this user can open.
    #[cfg(unix)]
    Socket(PathBuf),
    /// The port on 127.0.0.1 that rclone said it listens on. It asked the
    /// system for any free port and has held it since.
    #[cfg(not(unix))]
    Port(u16),
}

impl Endpoint {
    #[cfg(unix)]
    fn connect(&self) -> std::io::Result<std::os::unix::net::UnixStream> {
        let Self::Socket(path) = self;
        let stream = std::os::unix::net::UnixStream::connect(path)?;
        stream.set_read_timeout(Some(READ_TIMEOUT))?;
        stream.set_write_timeout(Some(SEND_TIMEOUT))?;
        Ok(stream)
    }

    #[cfg(not(unix))]
    fn connect(&self) -> std::io::Result<std::net::TcpStream> {
        let Self::Port(port) = self;
        let stream = std::net::TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, *port).into(), CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(READ_TIMEOUT))?;
        stream.set_write_timeout(Some(SEND_TIMEOUT))?;
        Ok(stream)
    }
}

/// A running server, stopped when dropped.
pub(crate) trait Process: Send {
    /// Why it ended, once it has.
    fn ended(&mut self) -> Option<String>;
}

/// One start of rclone. What it runs, such as a copy, ends with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Start(u64);

#[derive(Clone)]
struct Address {
    start: Start,
    endpoint: Endpoint,
    authorization: String,
}

struct Running {
    address: Address,
    process: Box<dyn Process>,
}

/// How a call failed.
enum Failed {
    /// No answer: rclone may have died.
    Unreachable(anyhow::Error),
    Refused(Refusal),
    Other(anyhow::Error),
}

impl Failed {
    fn into_error(self) -> anyhow::Error {
        match self {
            Self::Unreachable(error) | Self::Other(error) => error,
            Self::Refused(refusal) => refusal.into(),
        }
    }
}

enum EndedKind {
    Running,
    /// Stopped explicitly through `Rcd::stop`; callers must not restart it.
    Stopped,
    /// Ended on its own, with its last stderr words if any.
    Crashed(Option<String>),
}

pub(crate) struct Rcd {
    launch: Box<dyn Launch>,
    /// The server in use. Held while one starts, so callers share one start.
    running: Mutex<Option<Running>>,
    starts: AtomicU64,
    /// Highest `Start` explicitly stopped via `Rcd::stop`.
    stopped_up_to: AtomicU64,
}

impl Rcd {
    pub(crate) fn new(launch: Box<dyn Launch>) -> Self {
        Self { launch, running: Mutex::new(None), starts: AtomicU64::new(0), stopped_up_to: AtomicU64::new(0) }
    }

    /// The rc call `path` with `input`, starting rclone first if it is not
    /// running, and again if it died during the call. Blocks.
    pub(crate) fn call<T: DeserializeOwned>(&self, path: &str, input: &Value) -> Result<T> {
        self.call_started(path, input).map(|(answer, _)| answer)
    }

    /// As `call`, saying which start of rclone answered.
    pub(crate) fn call_started<T: DeserializeOwned>(&self, path: &str, input: &Value) -> Result<(T, Start)> {
        let address = self.address()?;
        match self.post(&address, path, input) {
            Err(Failed::Unreachable(error)) => match self.ended(&address) {
                EndedKind::Running => Err(error),
                EndedKind::Stopped => Err(Ended.into()),
                EndedKind::Crashed(_) => {
                    log::info!("rclone stopped during {path} ({error:#}); starting it again");
                    let address = self.address()?;
                    match self.post(&address, path, input) {
                        // It stopped on this call again, as rclone 1.67 does on a config it cannot decrypt: its last words say why.
                        Err(Failed::Unreachable(error)) => match self.ended(&address) {
                            EndedKind::Crashed(Some(why)) => Err(anyhow::Error::from(Refusal { message: why }).context(format!("rclone stopped during {path}"))),
                            EndedKind::Stopped => Err(Ended.into()),
                            _ => Err(error),
                        },
                        result => result.map(|answer| (answer, address.start)).map_err(Failed::into_error),
                    }
                }
            },
            result => result.map(|answer| (answer, address.start)).map_err(Failed::into_error),
        }
    }

    /// The rc call `path` to `start` only, for what that start runs. It
    /// never starts rclone: once `start` has stopped, so has all it ran,
    /// and the call fails with `Ended`. Blocks.
    pub(crate) fn call_on<T: DeserializeOwned>(&self, start: Start, path: &str, input: &Value) -> Result<T> {
        let address = {
            let mut running = self.lock();
            match running.as_mut() {
                Some(current) if current.address.start == start => match current.process.ended() {
                    None => current.address.clone(),
                    Some(_) => return Err(Ended.into()),
                },
                _ => return Err(Ended.into()),
            }
        };
        self.post(&address, path, input).map_err(Failed::into_error)
    }

    /// Stops rclone if it runs; the next call starts it again. It waits for
    /// a start in progress, so it is called off the UI thread.
    pub(crate) fn stop(&self) {
        let running = {
            let mut guard = self.lock();
            let running = guard.take();
            if let Some(ref current) = running {
                self.stopped_up_to.fetch_max(current.address.start.0, Ordering::SeqCst);
            }
            running
        };
        if let Some(running) = running {
            log::info!("stopping rclone");
            end(running);
        }
    }

    /// Whether rclone is running now.
    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.lock().as_mut().is_some_and(|running| running.process.ended().is_none())
    }

    fn lock(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the running server answers, starting one if none runs.
    fn address(&self) -> Result<Address> {
        let mut running = self.lock();
        if let Some(current) = running.as_mut() {
            match current.process.ended() {
                None => return Ok(current.address.clone()),
                Some(why) => log::info!("rclone stopped ({why}); starting it again"),
            }
        }
        if let Some(dead) = running.take() {
            end(dead);
        }
        let started = self.start()?;
        let address = started.address.clone();
        *running = Some(started);
        Ok(address)
    }

    /// Whether the server at `address` has stopped, distinguishing an
    /// explicit `stop()` from a crash (with its last words if any). A dying
    /// process may refuse connections a moment before it can be seen to have ended.
    fn ended(&self, address: &Address) -> EndedKind {
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            if self.stopped_up_to.load(Ordering::SeqCst) >= address.start.0 {
                return EndedKind::Stopped;
            }
            let mut running = self.lock();
            if self.stopped_up_to.load(Ordering::SeqCst) >= address.start.0 {
                return EndedKind::Stopped;
            }
            match running.as_mut() {
                Some(current) if current.address.start == address.start => {
                    if let Some(why) = current.process.ended() {
                        return EndedKind::Crashed(Some(why));
                    }
                }
                // Started again meanwhile after a crash.
                _ => return EndedKind::Crashed(None),
            }
            drop(running);
            if Instant::now() >= deadline {
                return EndedKind::Running;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Starts a server and waits until it answers.
    fn start(&self) -> Result<Running> {
        let mut launched = self.launch.launch()?;
        let start = Start(self.starts.fetch_add(1, Ordering::Relaxed) + 1);
        let address = Address { start, endpoint: launched.endpoint.clone(), authorization: basic(&launched.user, &launched.password) };
        let deadline = Instant::now() + READY_WITHIN;
        loop {
            // Its last words, such as an older rclone's on a config it cannot decrypt.
            if let Some(why) = launched.process.ended() {
                return Err(Refusal { message: why }).context("rclone stopped as it started");
            }
            match self.post::<IgnoredAny>(&address, "core/pid", &json!({})) {
                Ok(_) => {
                    log::info!("started rclone");
                    return Ok(Running { address, process: launched.process });
                }
                Err(Failed::Unreachable(_)) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
                Err(failed) => return Err(failed.into_error()).context("rclone did not start"),
            }
        }
    }

    fn post<T: DeserializeOwned>(&self, address: &Address, path: &str, input: &Value) -> Result<T, Failed> {
        let stream = address.endpoint.connect().map_err(|error| Failed::Unreachable(anyhow!("cannot reach rclone: {error}")))?;
        let body = serde_json::to_vec(input).map_err(|error| Failed::Other(error.into()))?;
        let (status, answer) = exchange(stream, path, &address.authorization, &body)?;
        if status != 200 {
            return Err(Failed::Refused(refusal(status, &answer)));
        }
        serde_json::from_slice(&answer).map_err(|error| Failed::Other(anyhow!("rclone sent an answer BoxBox does not understand: {error}")))
    }
}

impl Drop for Rcd {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Ends a server on a thread of its own: stopping a process and waiting
/// for it is process work, kept off whichever thread lets go of it.
fn end(running: Running) {
    let _ = std::thread::Builder::new().name("rclone stop".into()).spawn(move || drop(running));
}

/// One call on a connection of its own, as HTTP/1.0: rclone ends its answer
/// by closing the connection, and never sends it in chunks. The status and
/// the body.
fn exchange(mut stream: impl Read + Write, path: &str, authorization: &str, body: &[u8]) -> Result<(u16, Vec<u8>), Failed> {
    let head = format!("POST /{path} HTTP/1.0\r\nHost: rclone\r\nAuthorization: {authorization}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
    stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body)).map_err(|error| Failed::Unreachable(anyhow!("cannot reach rclone: {error}")))?;
    let mut answer = Vec::new();
    stream.take(MAX_HEAD_BYTES + MAX_ANSWER_BYTES + 1).read_to_end(&mut answer).map_err(|error| Failed::Unreachable(anyhow!("rclone stopped answering: {error}")))?;
    let Some(end) = answer.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err(Failed::Unreachable(anyhow!("rclone stopped answering")));
    };
    let unclear = || Failed::Other(anyhow!("rclone sent an answer BoxBox does not understand"));
    let head = std::str::from_utf8(&answer[..end]).map_err(|_| unclear())?;
    let mut lines = head.split("\r\n");
    let status = lines.next().and_then(|line| line.split(' ').nth(1)).and_then(|code| code.parse::<u16>().ok()).ok_or_else(unclear)?;
    let length = lines.filter_map(|line| line.split_once(':')).find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length")).map(|(_, value)| value.trim().parse::<usize>().map_err(|_| unclear())).transpose()?;
    let mut answer = answer.split_off(end + 4);
    if answer.len() as u64 > MAX_ANSWER_BYTES {
        return Err(Failed::Other(anyhow!("rclone’s answer is larger than 256 MB")));
    }
    if let Some(length) = length {
        if answer.len() < length {
            return Err(Failed::Unreachable(anyhow!("rclone stopped answering")));
        }
        answer.truncate(length);
    }
    Ok((status, answer))
}

/// rclone's error, as `{"error": "…"}` says it.
fn refusal(status: u16, body: &[u8]) -> Refusal {
    #[derive(Deserialize)]
    struct Body {
        error: String,
    }
    let message = match serde_json::from_slice::<Body>(body) {
        Ok(body) => body.error.chars().filter(|letter| !letter.is_control()).take(1000).collect(),
        Err(_) => format!("HTTP {status}"),
    };
    Refusal { message }
}

/// `user:password` as an HTTP Basic `Authorization` value (RFC 7617).
pub(super) fn basic(user: &str, password: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = format!("{user}:{password}").into_bytes();
    let mut value = String::from("Basic ");
    for chunk in bytes.chunks(3) {
        let at = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let triple = (at(0) << 16) | (at(1) << 8) | at(2);
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            value.push(if index <= chunk.len() { char::from(ALPHABET[(triple >> shift & 63) as usize]) } else { '=' });
        }
    }
    value
}

/// A new folder only this user can open, for a server's socket: in the
/// session's runtime folder, else the temporary one.
#[cfg(unix)]
pub(super) fn socket_folder() -> Result<TempDir> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|dir| dir.is_absolute()).unwrap_or_else(std::env::temp_dir);
    crate::transfer::temp_dir_in(&runtime, "boxbox-rclone")
}

/// Settings in the user's environment that rclone does not get: rc
/// servers', such as serving files, and where and how much rclone logs,
/// since its last words say why it stopped, and on Windows where it listens.
fn left_out(key: &str) -> bool {
    key.starts_with("RCLONE_RC_") || matches!(key, "RCLONE_LOG_FILE" | "RCLONE_LOG_LEVEL" | "RCLONE_QUIET")
}

/// The port in rclone's "Serving remote control on http://127.0.0.1:<port>/".
#[cfg(any(not(unix), test))]
fn served_at(line: &str) -> Option<u16> {
    let (_, rest) = line.split_once("Serving remote control on http://127.0.0.1:")?;
    rest.split('/').next()?.parse().ok().filter(|port| *port != 0)
}

/// rclone itself: the program at this path.
pub(crate) struct Program(pub std::path::PathBuf);

impl Launch for Program {
    fn launch(&self) -> Result<Launched> {
        let (user, password) = (secret()?, secret()?);
        let mut command = Command::new(&self.0);
        command
            .arg("rcd")
            // An encrypted config fails its calls instead of waiting for a password.
            .arg("--ask-password=false")
            // A finished download's job must still answer when it is next asked about.
            .arg("--rc-job-expire-duration=1h");
        #[cfg(unix)]
        let folder = socket_folder()?;
        #[cfg(unix)]
        let socket = folder.path().join("rc.sock");
        #[cfg(unix)]
        command.arg({
            let mut address = std::ffi::OsString::from("--rc-addr=unix://");
            address.push(&socket);
            address
        });
        // Any free port, which rclone holds from the moment it gets it.
        #[cfg(not(unix))]
        command.arg("--rc-addr=127.0.0.1:0");
        for (key, _) in std::env::vars_os() {
            if key.to_str().is_some_and(left_out) {
                command.env_remove(key);
            }
        }
        command.env("RCLONE_RC_USER", &user).env("RCLONE_RC_PASS", &password).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = spawn(command).with_context(|| format!("cannot start {}", self.0.display()))?;
        let said = Arc::new(Mutex::new(VecDeque::new()));
        // Closed once its output has all been read.
        let (read_all, finished) = std::sync::mpsc::channel::<()>();
        #[cfg(not(unix))]
        let (tell, told) = std::sync::mpsc::channel();
        if let Some(stderr) = child.stderr.take() {
            let kept = said.clone();
            let _ = std::thread::Builder::new().name("rclone output".into()).spawn(move || {
                let _read_all = read_all;
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    log::debug!("rclone: {line}");
                    // Only this rclone writes here, so the port is the one it holds.
                    #[cfg(not(unix))]
                    if let Some(port) = served_at(&line) {
                        let _ = tell.send(port);
                    }
                    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                    if kept.len() == KEPT_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            });
        }
        let process = Rclone {
            child,
            said,
            finished,
            #[cfg(unix)]
            _folder: folder,
        };
        #[cfg(unix)]
        let endpoint = Endpoint::Socket(socket);
        #[cfg(not(unix))]
        let endpoint = match told.recv_timeout(READY_WITHIN) {
            Ok(port) => Endpoint::Port(port),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => anyhow::bail!("rclone did not say where it listens"),
            // Its output ended: it stopped, and its last words say why.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let mut process = process;
                let deadline = Instant::now() + Duration::from_secs(2);
                loop {
                    if let Some(why) = process.ended() {
                        return Err(Refusal { message: why }).context("rclone stopped as it started");
                    }
                    anyhow::ensure!(Instant::now() < deadline, "rclone did not say where it listens");
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        };
        Ok(Launched { endpoint, user, password, process: Box::new(process) })
    }
}

/// 128 random bits as text.
fn secret() -> Result<String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| anyhow!("the system has no randomness to offer: {error}"))?;
    Ok(hex::encode(random))
}

struct Rclone {
    child: Child,
    /// Its last lines on stderr.
    said: Arc<Mutex<VecDeque<String>>>,
    /// Disconnected once all it wrote to stderr is in `said`.
    finished: std::sync::mpsc::Receiver<()>,
    /// Its socket's folder, removed once it has exited.
    #[cfg(unix)]
    _folder: TempDir,
}

impl Process for Rclone {
    fn ended(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => {
                // Its last words may still be on their way from the pipe.
                let _ = self.finished.recv_timeout(Duration::from_millis(500));
                let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
                Some(said.back().cloned().unwrap_or_else(|| status.to_string()))
            }
            Err(error) => Some(error.to_string()),
        }
    }
}

impl Drop for Rclone {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts rclone so it ends with the app, even if the app crashes. On
/// Linux the kernel kills it when the thread that started it ends, so one
/// thread that lives as long as the app starts every rclone.
#[cfg(target_os = "linux")]
fn spawn(mut command: Command) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt as _;
    use std::sync::{mpsc, OnceLock};
    type Order = (Command, mpsc::Sender<std::io::Result<Child>>);
    static SPAWNER: OnceLock<Option<Mutex<mpsc::Sender<Order>>>> = OnceLock::new();
    // SAFETY: prctl is async-signal-safe and changes only the child.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let spawner = SPAWNER.get_or_init(|| {
        let (orders, waiting) = mpsc::channel::<Order>();
        let started = std::thread::Builder::new().name("rclone starter".into()).spawn(move || {
            for (mut command, reply) in waiting {
                let _ = reply.send(command.spawn());
            }
        });
        started.ok().map(|_| Mutex::new(orders))
    });
    let Some(spawner) = spawner else { return Err(std::io::Error::other("cannot start a thread for rclone")) };
    let (reply, answer) = mpsc::channel();
    spawner.lock().unwrap_or_else(PoisonError::into_inner).send((command, reply)).map_err(|_| std::io::Error::other("the thread that starts rclone stopped"))?;
    answer.recv().map_err(|_| std::io::Error::other("the thread that starts rclone stopped"))?
}

/// Starts rclone in a job that Windows ends when the app's handle to it
/// closes, which it does when the app ends, however it ends.
#[cfg(windows)]
fn spawn(mut command: Command) -> std::io::Result<Child> {
    use std::os::windows::io::AsRawHandle as _;
    use std::os::windows::process::CommandExt as _;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    // The job's handle, never closed while the app runs; 0 when there is none.
    static JOB: OnceLock<usize> = OnceLock::new();
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let child = command.spawn()?;
    let job = *JOB.get_or_init(|| {
        // SAFETY: plain calls on a job this function owns; the limits outlive the call.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&limits).cast(), size) == 0 {
                return 0;
            }
            job as usize
        }
    });
    // SAFETY: both handles are open: the job for the app's life, the child's while `child` lives.
    if job == 0 || unsafe { AssignProcessToJobObject(job as windows_sys::Win32::Foundation::HANDLE, child.as_raw_handle()) } == 0 {
        log::info!("rclone may outlive BoxBox: Windows did not put it in a job");
    }
    Ok(child)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn spawn(mut command: Command) -> std::io::Result<Child> {
    command.spawn()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rclone::fake::FakeRclone;

    #[test]
    fn basic_authorization_follows_rfc_7617() {
        assert_eq!(basic("Aladdin", "open sesame"), "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
        assert_eq!(basic("a", ""), "Basic YTo=");
        assert_eq!(basic("ab", "c"), "Basic YWI6Yw==");
        assert_eq!(basic("ab", "cd"), "Basic YWI6Y2Q=");
    }

    #[test]
    fn starts_on_the_first_call_with_its_credentials_and_again_after_it_dies() {
        let rclone = FakeRclone::new();
        let rcd = rclone.rcd();
        assert_eq!(rclone.launches(), 0, "nothing starts before a call");
        let version: Value = rcd.call("core/version", &json!({})).unwrap();
        assert_eq!(version["decomposed"], json!([1, 76, 1]));
        assert_eq!(rclone.launches(), 1);
        // Each start has its own user and password, and every call carries them.
        assert!(rclone.calls().iter().all(|call| call.authorized), "{:?}", rclone.calls());
        rcd.call::<Value>("core/version", &json!({})).unwrap();
        assert_eq!(rclone.launches(), 1, "one server for every call");

        // It dies between calls: the next call starts it again.
        rclone.kill();
        rcd.call::<Value>("core/version", &json!({})).unwrap();
        assert_eq!(rclone.launches(), 2);

        // It dies during a call: the call is made again on a new start.
        rclone.die_on_next_call();
        let listed: Value = rcd.call("config/listremotes", &json!({})).unwrap();
        assert!(listed["remotes"].is_array());
        assert_eq!(rclone.launches(), 3);

        rcd.stop();
        assert!(!rcd.running());
        rclone.wait_stopped();
    }

    #[test]
    fn a_refusal_carries_the_words_of_rclone() {
        let rclone = FakeRclone::new();
        let error = rclone.rcd().call::<Value>("config/nope", &json!({})).unwrap_err();
        let refusal = error.downcast_ref::<Refusal>().expect("a refusal");
        assert!(refusal.message.contains("couldn't find method"), "{}", refusal.message);
    }

    #[test]
    fn a_call_for_a_start_that_ended_starts_nothing() {
        let rclone = FakeRclone::new();
        let rcd = rclone.rcd();
        let (_, start) = rcd.call_started::<Value>("core/version", &json!({})).unwrap();
        rcd.call_on::<Value>(start, "core/version", &json!({})).unwrap();
        rclone.kill();
        let error = rcd.call_on::<Value>(start, "job/stop", &json!({"jobid": 1})).unwrap_err();
        assert!(error.downcast_ref::<Ended>().is_some(), "{error:#}");
        rcd.stop();
        assert!(rcd.call_on::<Value>(start, "job/stop", &json!({"jobid": 1})).unwrap_err().downcast_ref::<Ended>().is_some());
        assert_eq!(rclone.launches(), 1, "rclone was not started again");
        // A new start is another start.
        let (_, again) = rcd.call_started::<Value>("core/version", &json!({})).unwrap();
        assert_ne!(again, start);
    }

    #[test]
    fn letting_go_of_rclone_stops_it_on_a_thread_of_its_own() {
        let rclone = FakeRclone::new();
        let rcd = rclone.rcd();
        rcd.call::<Value>("core/version", &json!({})).unwrap();
        drop(rcd);
        rclone.wait_stopped();
        assert_eq!(rclone.stopped_on(), ["rclone stop"]);
    }

    #[test]
    fn an_answer_ends_where_rclone_says_it_does() {
        let answer = |raw: &[u8]| {
            let mut stream = Duplex { sent: Vec::new(), answer: std::io::Cursor::new(raw.to_vec()) };
            let result = exchange(&mut stream, "core/version", "Basic YTo=", b"{}");
            (result, String::from_utf8(stream.sent).unwrap())
        };
        let (result, sent) = answer(b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}");
        assert_eq!(sent, "POST /core/version HTTP/1.0\r\nHost: rclone\r\nAuthorization: Basic YTo=\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}");
        assert!(matches!(result, Ok((200, body)) if body == b"{}"));
        // No length: the body runs to the end of the connection.
        assert!(matches!(answer(b"HTTP/1.0 500 Internal Server Error\r\n\r\n{\"error\":\"x\"}").0, Ok((500, body)) if body == b"{\"error\":\"x\"}"));
        // Cut short, or nothing at all: rclone may have died.
        assert!(matches!(answer(b"HTTP/1.0 200 OK\r\nContent-Length: 10\r\n\r\n{}").0, Err(Failed::Unreachable(_))));
        assert!(matches!(answer(b"").0, Err(Failed::Unreachable(_))));
        assert!(matches!(answer(b"nonsense\r\n\r\n").0, Err(Failed::Other(_))));
    }

    struct Duplex {
        sent: Vec<u8>,
        answer: std::io::Cursor<Vec<u8>>,
    }

    impl Read for Duplex {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.answer.read(buffer)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.sent.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_users_rc_and_log_settings_are_not_passed_on() {
        for key in ["RCLONE_RC_SERVE", "RCLONE_RC_ADDR", "RCLONE_RC_USER", "RCLONE_LOG_FILE", "RCLONE_LOG_LEVEL", "RCLONE_QUIET"] {
            assert!(left_out(key), "{key}");
        }
        for key in ["RCLONE_CONFIG", "RCLONE_CONFIG_PASS", "HTTPS_PROXY", "RCLONE_DRIVE_CHUNK_SIZE"] {
            assert!(!left_out(key), "{key}");
        }
    }

    #[test]
    fn the_port_is_the_one_rclone_says_it_serves_on() {
        assert_eq!(served_at("2026/12/25 04:12:04 NOTICE: Serving remote control on http://127.0.0.1:36771/"), Some(36771));
        assert_eq!(served_at(r#"{"time":"…","level":"notice","msg":"Serving remote control on http://127.0.0.1:5572/"}"#), Some(5572));
        assert_eq!(served_at("NOTICE: Serving remote control on http://127.0.0.1:0/"), None);
        assert_eq!(served_at("NOTICE: Serving remote control on http://[::1]:5572/"), None);
        assert_eq!(served_at("ERROR: something else"), None);
    }

    /// rclone's own socket is in a folder only this user can open, and goes with it.
    #[cfg(target_os = "linux")]
    #[test]
    fn rclone_listens_in_a_folder_only_this_user_can_open() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = crate::api::drive::files_test::Scratch::new();
        let program = dir.0.join("rclone");
        // Says how it was started, then waits to be stopped.
        std::fs::write(&program, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"\nenv > \"$(dirname \"$0\")/env\"\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let launched = Program(program).launch().unwrap();
        let Endpoint::Socket(socket) = &launched.endpoint;
        let folder = socket.parent().unwrap().to_path_buf();
        assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !dir.0.join("env").exists() {
            assert!(Instant::now() < deadline, "the program ran");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        let args = std::fs::read_to_string(dir.0.join("args")).unwrap();
        assert!(args.lines().any(|arg| arg == format!("--rc-addr=unix://{}", socket.display())), "{args}");
        let env = std::fs::read_to_string(dir.0.join("env")).unwrap();
        assert!(env.lines().any(|line| line == format!("RCLONE_RC_PASS={}", launched.password)), "the password is in its environment, not its arguments");
        assert!(!args.contains(&launched.password));
        drop(launched);
        while folder.exists() {
            assert!(Instant::now() < deadline, "the socket's folder goes with rclone");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
