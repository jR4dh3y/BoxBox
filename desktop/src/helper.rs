//! Helper processes for files the user did not make. PDFs, video, audio and
//! archives are read by system libraries (Poppler, GStreamer, Media
//! Foundation, libarchive) whose parsers get memory-safety fixes often, so
//! each file is read in this executable started again as `--helper <kind>`.
//! A crafted file then crashes the helper, not the app, and finds none of the
//! app's memory, such as a paired server's token. The helper's pages, frames
//! and status come back as messages on its stdout and are checked here as
//! untrusted. A helper ends when its stdin closes, so one is never left
//! behind by an app that crashed.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, ensure, Context as _, Result};

const FLAG: &str = "--helper";
/// Environment variables a helper must not inherit.
#[cfg_attr(test, allow(dead_code))]
const SECRETS: [&str; 1] = ["BOXBOX_TOKEN"];
/// The largest message read from a helper: one frame or page.
const MAX_MESSAGE: usize = 128 << 20;

/// A message: its kind, then its bytes.
pub(crate) type Message = (u8, Vec<u8>);

/// The memory a helper may use, in bytes, past which its allocations fail.
/// Linux only for now.
#[derive(Clone, Copy)]
#[cfg_attr(any(test, not(target_os = "linux")), allow(dead_code))]
pub(crate) enum Limits {
    /// All of its address space.
    AddressSpace(u64),
    /// Its heap and other private writable memory, for a helper whose GPU
    /// decoders map large regions of address space that this leaves out.
    Data(u64),
}

/// A started helper and its stdin and stdout.
type Started = (Process, Box<dyn Write + Send>, Box<dyn Read + Send>);

/// The helper's side of the pipes: its stdin and stdout, or a test's thread.
pub(crate) type Input = Box<dyn Read + Send>;
pub(crate) type Output = Box<dyn Write + Send>;

/// Commands waiting for a helper that is slow to read them; past this, a
/// command fails rather than wait. `send_latest` keeps a burst of one kind
/// (a seek bar dragged) to one command, so only a stuck helper gets here.
const PENDING_COMMANDS: usize = 64;

/// Commands on their way to a helper's stdin.
#[derive(Default)]
struct Queue {
    commands: std::collections::VecDeque<Message>,
    /// Set when the helper is stopped: the writer sends what is left, then closes stdin.
    closed: bool,
}

/// A running helper. Dropping it closes its stdin and kills it.
///
/// Commands go through a writer thread, so a helper that stops reading never
/// blocks the caller, which may be the UI thread. Messages are handed over
/// one at a time: the reader waits until the last is taken, so a helper
/// cannot queue more than one message of memory in the app.
pub(crate) struct Helper {
    process: Mutex<Option<Process>>,
    queue: std::sync::Arc<(Mutex<Queue>, std::sync::Condvar)>,
    messages: Mutex<mpsc::Receiver<Message>>,
}

enum Process {
    #[cfg_attr(test, allow(dead_code))]
    Child(std::process::Child),
    /// Tests run the helper on a thread of the test binary, which has no `--helper`.
    #[cfg(test)]
    Thread,
}

impl Helper {
    /// Starts the `kind` helper on `args` (`serve`).
    pub(crate) fn spawn(kind: &str, args: Vec<OsString>, limits: Limits) -> Result<Self> {
        let (process, input, output) = start(kind, args, limits)?;
        let (sender, messages) = mpsc::sync_channel(0);
        let queue = std::sync::Arc::new((Mutex::new(Queue::default()), std::sync::Condvar::new()));
        let helper = Self { process: Mutex::new(Some(process)), queue: queue.clone(), messages: Mutex::new(messages) };
        std::thread::Builder::new()
            .name(format!("{kind}-helper-reader"))
            .spawn(move || {
                let mut output = output;
                // Ends at end of file, which a helper that exits or is killed
                // gives, or when the helper is dropped and no one takes messages.
                while let Ok(message) = receive(&mut output) {
                    if sender.send(message).is_err() {
                        break;
                    }
                }
            })
            .context("cannot read the helper")?;
        std::thread::Builder::new()
            .name(format!("{kind}-helper-writer"))
            .spawn(move || {
                let mut input = input;
                let (lock, ready) = &*queue;
                // Ends when the helper is stopped, which closes its stdin, or stops reading and is killed.
                loop {
                    let next = {
                        let mut pending = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        while pending.commands.is_empty() && !pending.closed {
                            pending = ready.wait(pending).unwrap_or_else(|poisoned| poisoned.into_inner());
                        }
                        pending.commands.pop_front()
                    };
                    let Some((tag, payload)) = next else { break };
                    if send(&mut input, tag, &payload).is_err() {
                        break;
                    }
                }
            })
            .context("cannot write to the helper")?;
        Ok(helper)
    }

    /// Queues a command for the helper without waiting for it to be read.
    pub(crate) fn send(&self, tag: u8, payload: &[u8]) -> Result<()> {
        self.queue_command(tag, payload, false)
    }

    /// Queues a command that sets a value, such as a position: one of the
    /// same kind still waiting at the back of the queue is replaced by it.
    pub(crate) fn send_latest(&self, tag: u8, payload: &[u8]) -> Result<()> {
        self.queue_command(tag, payload, true)
    }

    fn queue_command(&self, tag: u8, payload: &[u8], replace: bool) -> Result<()> {
        let (lock, ready) = &*self.queue;
        let mut pending = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        ensure!(!pending.closed, "the helper has stopped");
        match pending.commands.back_mut() {
            Some(last) if replace && last.0 == tag => last.1 = payload.to_vec(),
            _ => {
                ensure!(pending.commands.len() < PENDING_COMMANDS, "the helper is not answering");
                pending.commands.push_back((tag, payload.to_vec()));
            }
        }
        ready.notify_one();
        Ok(())
    }

    /// The next message, waiting at most `timeout`.
    pub(crate) fn receive(&self, timeout: Option<Duration>) -> Result<Message> {
        let messages = self.messages.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match timeout {
            Some(timeout) => messages.recv_timeout(timeout).map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => anyhow!("the helper took too long"),
                mpsc::RecvTimeoutError::Disconnected => anyhow!("the helper stopped"),
            }),
            None => messages.recv().map_err(|_| anyhow!("the helper stopped")),
        }
    }

    /// The next message, or `None` when none comes within `wait`.
    pub(crate) fn receive_within(&self, wait: Duration) -> Result<Option<Message>> {
        let messages = self.messages.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match messages.recv_timeout(wait) {
            Ok(message) => Ok(Some(message)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("the helper stopped"),
        }
    }

    /// Stops the helper now; a read waiting on it ends.
    pub(crate) fn kill(&self) {
        // The writer sends what is queued, then closes the helper's stdin.
        let (lock, ready) = &*self.queue;
        lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).closed = true;
        ready.notify_one();
        if let Some(process) = self.process.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            stop(process);
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(not(test))]
fn start(kind: &str, args: Vec<OsString>, limits: Limits) -> Result<Started> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(std::env::current_exe().context("cannot find the BoxBox program")?);
    command.arg(FLAG).arg(kind).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    // A helper reads untrusted files; it gets none of the app's secrets.
    for secret in SECRETS {
        command.env_remove(secret);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt as _;
        let (resource, bytes) = match limits {
            Limits::AddressSpace(bytes) => (libc::RLIMIT_AS, bytes),
            Limits::Data(bytes) => (libc::RLIMIT_DATA, bytes),
        };
        // SAFETY: prctl and setrlimit are async-signal-safe and touch only the child.
        unsafe {
            command.pre_exec(move || {
                // Gone with the app, even if it crashed before closing the pipe.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                let limit = libc::rlimit { rlim_cur: bytes, rlim_max: bytes };
                libc::setrlimit(resource, &limit);
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let _ = limits;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().context("cannot start the helper")?;
    let input = child.stdin.take().context("the helper has no input")?;
    let output = child.stdout.take().context("the helper has no output")?;
    Ok((Process::Child(child), Box::new(input), Box::new(output)))
}

#[cfg(test)]
fn start(kind: &str, args: Vec<OsString>, _: Limits) -> Result<Started> {
    let (input, to_helper) = io::pipe()?;
    let (from_helper, output) = io::pipe()?;
    let kind = kind.to_string();
    std::thread::spawn(move || {
        let mut output: Output = Box::new(output);
        if let Err(error) = serve(&kind, args, Box::new(input), &mut output) {
            let _ = send(&mut output, ERROR, format!("{error:#}").as_bytes());
        }
    });
    Ok((Process::Thread, Box::new(to_helper), Box::new(from_helper)))
}

fn stop(process: Process) {
    match process {
        Process::Child(mut child) => {
            let _ = child.kill();
            // Windows ends a process asynchronously; a helper stuck in a driver may take a moment.
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            log::warn!("a helper did not stop");
        }
        #[cfg(test)]
        Process::Thread => {}
    }
}

/// The kind every helper answers with when it cannot go on.
pub(crate) const ERROR: u8 = 0xff;

pub(crate) fn send(output: &mut (impl Write + ?Sized), tag: u8, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(payload.len()).map_err(|_| io::Error::other("message too large"))?;
    let mut header = [0u8; 5];
    header[0] = tag;
    header[1..].copy_from_slice(&length.to_le_bytes());
    output.write_all(&header)?;
    output.write_all(payload)?;
    output.flush()
}

pub(crate) fn receive(input: &mut (impl Read + ?Sized)) -> io::Result<Message> {
    let mut header = [0u8; 5];
    input.read_exact(&mut header)?;
    let length = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
    if length > MAX_MESSAGE {
        return Err(io::Error::other("message too large"));
    }
    let mut payload = vec![0; length];
    input.read_exact(&mut payload)?;
    Ok((header[0], payload))
}

/// A helper's error message as an error.
pub(crate) fn failure(payload: &[u8]) -> anyhow::Error {
    anyhow!("{}", String::from_utf8_lossy(&payload[..payload.len().min(4096)]))
}

/// Reads little-endian numbers from a message, refusing one that is too short.
pub(crate) struct Fields<'a>(pub(crate) &'a [u8]);

impl Fields<'_> {
    pub(crate) fn u32(&mut self) -> Result<u32> {
        let Some((bytes, rest)) = self.0.split_first_chunk::<4>() else { bail!("the helper sent a short message") };
        self.0 = rest;
        Ok(u32::from_le_bytes(*bytes))
    }

    pub(crate) fn u64(&mut self) -> Result<u64> {
        let Some((bytes, rest)) = self.0.split_first_chunk::<8>() else { bail!("the helper sent a short message") };
        self.0 = rest;
        Ok(u64::from_le_bytes(*bytes))
    }

    pub(crate) fn f32(&mut self) -> Result<f32> {
        self.u32().map(f32::from_bits)
    }

    pub(crate) fn rest(self) -> Vec<u8> {
        self.0.to_vec()
    }
}

/// A BGRA picture from a helper, checked against `max_edge` and its byte count.
pub(crate) fn frame(payload: Vec<u8>, max_edge: u32) -> Result<(u32, u32, Vec<u8>)> {
    let mut fields = Fields(&payload);
    let (width, height) = (fields.u32()?, fields.u32()?);
    if width == 0 || height == 0 || width > max_edge || height > max_edge {
        bail!("the helper sent a picture of {width} x {height}");
    }
    let expected = width as usize * height as usize * 4;
    let mut pixels = payload;
    pixels.drain(..8);
    if pixels.len() != expected {
        bail!("the helper sent a picture of the wrong size");
    }
    Ok((width, height, pixels))
}

pub(crate) fn frame_payload(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(8 + bgra.len());
    payload.extend_from_slice(&width.to_le_bytes());
    payload.extend_from_slice(&height.to_le_bytes());
    payload.extend_from_slice(bgra);
    payload
}

/// Runs a helper when this process was started as one; returns otherwise.
/// Call first in `main`.
pub(crate) fn dispatch() {
    let mut args = std::env::args_os().skip(1);
    if !args.next().is_some_and(|arg| arg == FLAG) {
        return;
    }
    let kind = args.next().and_then(|kind| kind.into_string().ok()).unwrap_or_default();
    let mut output: Output = Box::new(io::stdout());
    let code = match serve(&kind, args.collect(), Box::new(io::stdin()), &mut output) {
        Ok(()) => 0,
        Err(error) => {
            let _ = send(&mut output, ERROR, format!("{error:#}").as_bytes());
            1
        }
    };
    exit_now(code);
}

fn serve(kind: &str, args: Vec<OsString>, input: Input, output: &mut Output) -> Result<()> {
    match kind {
        "pdf" => crate::quick_look::pdf::serve(args, input, output),
        "media" => crate::quick_look::player::serve(args, input, output),
        "extract" => crate::local::extract::serve(args, input, output),
        other => bail!("unknown helper {other:?}"),
    }
}

/// Ends the helper without running library teardown, where some graphics
/// drivers and decoders crash.
fn exit_now(code: i32) -> ! {
    let _ = io::stdout().flush();
    #[cfg(windows)]
    // SAFETY: ends this process; nothing runs after.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code as u32);
    }
    // SAFETY: ends this process at once.
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[allow(unreachable_code)]
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_one_kind_is_one_command_and_order_holds() {
        let helper = Helper {
            process: Mutex::new(None),
            queue: std::sync::Arc::default(),
            messages: Mutex::new(mpsc::sync_channel(0).1),
        };
        for position in [1u8, 2, 3] {
            helper.send_latest(4, &[position]).unwrap();
        }
        helper.send(3, &[0]).unwrap();
        helper.send_latest(4, &[9]).unwrap();
        let queued: Vec<Message> = helper.queue.0.lock().unwrap().commands.iter().cloned().collect();
        assert_eq!(queued, [(4, vec![3]), (3, vec![0]), (4, vec![9])]);
        helper.kill();
        assert!(helper.send(3, &[1]).is_err(), "a stopped helper takes no more");
    }

    #[test]
    fn messages_read_back_and_bad_ones_are_refused() {
        let mut wire = Vec::new();
        send(&mut wire, 3, b"page").unwrap();
        send(&mut wire, 4, &frame_payload(2, 1, &[1, 2, 3, 4, 5, 6, 7, 8])).unwrap();
        let mut reader = wire.as_slice();
        assert_eq!(receive(&mut reader).unwrap(), (3, b"page".to_vec()));
        let (_, payload) = receive(&mut reader).unwrap();
        assert_eq!(frame(payload.clone(), 16).unwrap(), (2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]));
        assert!(frame(payload, 1).is_err(), "too wide");
        assert!(frame(frame_payload(4, 4, &[0; 8]), 16).is_err(), "too few pixels");
        assert!(receive(&mut reader).is_err(), "end of file");
        let huge = [9u8, 0xff, 0xff, 0xff, 0xff];
        assert!(receive(&mut huge.as_slice()).is_err());
    }
}
