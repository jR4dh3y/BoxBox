//! One `rclone rcd` for the whole app: started on the first call, started
//! again when it has died, and stopped with the app. It listens on
//! 127.0.0.1 behind a random user and password, which reach it through its
//! environment, so other users' `ps` cannot read them.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Read as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

/// rclone loads its backends before it listens; on a slow disk that takes a while.
const READY_WITHIN: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// A large folder is listed in one answer, after rclone has read every page.
const READ_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_ANSWER_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ERROR_BYTES: u64 = 64 * 1024;
/// What rclone said last before it stopped, for the reason.
const KEPT_LINES: usize = 20;

/// rclone answered a call with an error.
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

/// Starts a server that answers rclone's rc calls: rclone itself, or a test's fake.
pub(crate) trait Launch: Send + Sync {
    fn launch(&self) -> Result<Launched>;
}

pub(crate) struct Launched {
    /// Such as `http://127.0.0.1:41234`, without a trailing slash.
    pub url: String,
    pub user: String,
    pub password: String,
    pub process: Box<dyn Process>,
}

/// A running server, stopped when dropped.
pub(crate) trait Process: Send {
    fn id(&self) -> u32;
    /// Why it ended, once it has.
    fn ended(&mut self) -> Option<String>;
}

#[derive(Clone)]
struct Address {
    /// Which start this is, so a caller that saw one die does not stop the next.
    generation: u64,
    url: String,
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

pub(crate) struct Rcd {
    launch: Box<dyn Launch>,
    /// The server in use. Held while one starts, so callers share one start.
    running: Mutex<Option<Running>>,
    starts: AtomicU64,
    agent: ureq::Agent,
}

impl Rcd {
    pub(crate) fn new(launch: Box<dyn Launch>) -> Self {
        // No proxy: the server is on this computer.
        let agent = ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout_read(READ_TIMEOUT).build();
        Self { launch, running: Mutex::new(None), starts: AtomicU64::new(0), agent }
    }

    /// The rc call `path` with `input`, starting rclone first if it is not
    /// running, and again if it died during the call. Blocks.
    pub(crate) fn call<T: DeserializeOwned>(&self, path: &str, input: &Value) -> Result<T> {
        let address = self.address()?;
        match self.post(&address, path, input) {
            Err(Failed::Unreachable(error)) if self.ended(&address) => {
                log::info!("rclone stopped during {path} ({error:#}); starting it again");
                let address = self.address()?;
                self.post(&address, path, input).map_err(Failed::into_error)
            }
            result => result.map_err(Failed::into_error),
        }
    }

    /// Stops rclone if it runs; the next call starts it again.
    pub(crate) fn stop(&self) {
        if self.lock().take().is_some() {
            log::info!("stopped rclone");
        }
    }

    /// Whether rclone is running now.
    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.lock().as_mut().is_some_and(|running| running.process.ended().is_none())
    }

    /// The running rclone's process ID.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn pid(&self) -> Option<u32> {
        let mut running = self.lock();
        let running = running.as_mut()?;
        running.process.ended().is_none().then(|| running.process.id())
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
        *running = None;
        let started = self.start()?;
        let address = started.address.clone();
        *running = Some(started);
        Ok(address)
    }

    /// Whether the server at `address` has stopped. A dying process may
    /// refuse connections a moment before it can be seen to have ended.
    fn ended(&self, address: &Address) -> bool {
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let mut running = self.lock();
            match running.as_mut() {
                Some(current) if current.address.generation == address.generation => {
                    if current.process.ended().is_some() {
                        return true;
                    }
                }
                // Started again meanwhile, or stopped.
                _ => return true,
            }
            drop(running);
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Starts a server and waits until it answers as itself. A port another
    /// program took after it was chosen makes the start fail, so it is tried
    /// a few times.
    fn start(&self) -> Result<Running> {
        let mut failure = anyhow!("rclone did not start");
        for _ in 0..3 {
            let launched = self.launch.launch()?;
            let generation = self.starts.fetch_add(1, Ordering::Relaxed) + 1;
            match self.ready(launched, generation) {
                Ok(running) => return Ok(running),
                Err(error) => {
                    log::info!("rclone did not start: {error:#}");
                    failure = error;
                }
            }
        }
        Err(failure)
    }

    fn ready(&self, mut launched: Launched, generation: u64) -> Result<Running> {
        #[derive(Deserialize)]
        struct Pid {
            pid: u32,
        }
        let address = Address { generation, url: launched.url.clone(), authorization: basic(&launched.user, &launched.password) };
        let deadline = Instant::now() + READY_WITHIN;
        loop {
            if let Some(why) = launched.process.ended() {
                anyhow::bail!("rclone stopped as it started: {why}");
            }
            match self.post::<Pid>(&address, "core/pid", &json!({})) {
                // Its own process ID: not another program that took the port.
                Ok(Pid { pid }) if pid == launched.process.id() => {
                    log::info!("started rclone at {}", launched.url);
                    return Ok(Running { address, process: launched.process });
                }
                Ok(_) => anyhow::bail!("another program answers where rclone should"),
                Err(Failed::Unreachable(_)) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
                Err(failed) => return Err(failed.into_error()).context("rclone did not start"),
            }
        }
    }

    fn post<T: DeserializeOwned>(&self, address: &Address, path: &str, input: &Value) -> Result<T, Failed> {
        let request = self.agent.post(&format!("{}/{path}", address.url)).set("Authorization", &address.authorization);
        let response = match request.send_json(input) {
            Ok(response) => response,
            Err(ureq::Error::Status(status, response)) => return Err(Failed::Refused(refusal(status, response))),
            Err(ureq::Error::Transport(transport)) => return Err(Failed::Unreachable(anyhow!("cannot reach rclone: {transport}"))),
        };
        let mut bytes = Vec::new();
        response.into_reader().take(MAX_ANSWER_BYTES + 1).read_to_end(&mut bytes).map_err(|error| Failed::Unreachable(anyhow!("rclone stopped answering: {error}")))?;
        if bytes.len() as u64 > MAX_ANSWER_BYTES {
            return Err(Failed::Other(anyhow!("rclone’s answer is larger than 256 MB")));
        }
        serde_json::from_slice(&bytes).map_err(|error| Failed::Other(anyhow!("rclone sent an answer BoxBox does not understand: {error}")))
    }
}

impl Drop for Rcd {
    fn drop(&mut self) {
        self.stop();
    }
}

/// rclone's error, as `{"error": "…"}` says it.
fn refusal(status: u16, response: ureq::Response) -> Refusal {
    #[derive(Deserialize)]
    struct Body {
        error: String,
    }
    let mut bytes = Vec::new();
    let _ = response.into_reader().take(MAX_ERROR_BYTES).read_to_end(&mut bytes);
    let message = match serde_json::from_slice::<Body>(&bytes) {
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

/// rclone itself: the program at this path.
pub(crate) struct Program(pub PathBuf);

impl Launch for Program {
    fn launch(&self) -> Result<Launched> {
        let port = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let (user, password) = (secret()?, secret()?);
        let mut command = Command::new(&self.0);
        command
            .arg("rcd")
            .arg(format!("--rc-addr=127.0.0.1:{port}"))
            // An encrypted config fails its calls instead of waiting for a password.
            .arg("--ask-password=false")
            // A finished download's job must still answer when it is next asked about.
            .arg("--rc-job-expire-duration=1h");
        // Nothing the user's environment sets for rc servers, such as serving files.
        for (key, _) in std::env::vars_os() {
            if key.to_str().is_some_and(|key| key.starts_with("RCLONE_RC_")) {
                command.env_remove(key);
            }
        }
        command.env("RCLONE_RC_USER", &user).env("RCLONE_RC_PASS", &password).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = spawn(command).with_context(|| format!("cannot start {}", self.0.display()))?;
        let said = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stderr) = child.stderr.take() {
            let kept = said.clone();
            let _ = std::thread::Builder::new().name("rclone output".into()).spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    log::debug!("rclone: {line}");
                    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                    if kept.len() == KEPT_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            });
        }
        Ok(Launched { url: format!("http://127.0.0.1:{port}"), user, password, process: Box::new(Rclone { child, said }) })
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
}

impl Process for Rclone {
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn ended(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => {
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
        assert!(!rclone.alive(), "stopping it ends its process");
        assert!(!rcd.running());
    }

    #[test]
    fn a_refusal_carries_the_words_of_rclone() {
        let rclone = FakeRclone::new();
        let error = rclone.rcd().call::<Value>("config/nope", &json!({})).unwrap_err();
        let refusal = error.downcast_ref::<Refusal>().expect("a refusal");
        assert!(refusal.message.contains("couldn't find method"), "{}", refusal.message);
    }

    #[test]
    fn a_server_that_is_not_its_own_process_is_not_used() {
        let rclone = FakeRclone::new();
        rclone.answer_with_another_pid();
        let error = rclone.rcd().call::<Value>("core/version", &json!({})).unwrap_err();
        assert!(format!("{error:#}").contains("another program"), "{error:#}");
        assert!(rclone.calls().iter().all(|call| call.path == "core/pid"), "nothing but the check reached it: {:?}", rclone.calls());
    }
}
