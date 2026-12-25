//! Files and folders into Google Drive. A folder is made from its metadata,
//! a file of up to 5 MiB goes in one multipart request, and a larger one
//! through a resumable session in 8 MiB chunks: after a dropped connection
//! or a 5xx, Google is asked how much arrived and the upload goes on from
//! there, waiting twice as long each time up to half a minute. A chunk
//! Google answers without taking any of it counts as a failed try too. The
//! session's address lives only in this upload's memory. A new item carries
//! an ID Google gave beforehand, so a retry of a create that did land finds
//! it instead of making a second one. A file counts as uploaded only once
//! Drive's size and MD5 match what was sent. Once the account's sign-in
//! ends, nothing more is sent.

use std::fs::File;
use std::io::{Read, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use md5::{Digest as _, Md5};
use serde::Deserialize;

use super::{DriveV3, WireFile, FILE_FIELDS};
use crate::api::drive::{DriveFile, UploadTo};
use crate::google::session::Session;
use crate::google::{failure, read_json, Rejected, Unreachable};

/// A multiple of the 256 KiB Google takes chunks in.
const CHUNK: usize = 32 * 256 * 1024;
/// Files of up to this size go in one request.
const MULTIPART_MAX: u64 = 5 * 1024 * 1024;
/// Tries in a row without progress before an upload gives up.
const TRIES: u32 = 8;
/// The first wait between tries; each one doubles, up to `MAX_WAIT`.
const FIRST_WAIT: Duration = if cfg!(test) { Duration::from_millis(5) } else { Duration::from_secs(1) };
const MAX_WAIT: Duration = if cfg!(test) { Duration::from_millis(40) } else { Duration::from_secs(32) };
const FOLDER: &str = "application/vnd.google-apps.folder";
const JSON: &str = "application/json; charset=UTF-8";
/// How many IDs for new items are asked for at once.
const ID_BATCH: &str = "20";
/// When Google keeps answering chunks without taking them.
const STALLED: &str = "Google Drive stopped accepting this upload.";

/// What Google says of a resumable session.
enum Answer {
    /// The file is whole; Drive's record of it.
    Done(Box<WireFile>),
    /// Google holds this many bytes of it.
    Holds(u64),
}

/// Why a session stopped short.
enum Stop {
    /// Google forgot the session: the upload starts again with a new one.
    Expired,
    Failed(anyhow::Error),
}

impl DriveV3 {
    fn upload_url(&self, path: &str) -> String {
        format!("{}{path}", self.session.endpoints().upload)
    }

    pub(super) fn make_folder(&self, parent: &str, name: &str) -> Result<DriveFile> {
        let id = self.fresh_id()?;
        let body = serde_json::json!({ "id": id, "name": name, "mimeType": FOLDER, "parents": [parent] }).to_string();
        let made = self.create(&id, || self.session.send_bytes(|| self.agent.post(&self.url("/files")).query("fields", FILE_FIELDS).set("Content-Type", JSON), body.as_bytes()))?;
        Ok(made.into())
    }

    pub(super) fn upload_file(&self, source: &Path, to: UploadTo<'_>) -> Result<DriveFile> {
        let size = std::fs::metadata(source).with_context(|| format!("cannot inspect {}", source.display()))?.len();
        let (made, md5) = match size <= MULTIPART_MAX {
            true => self.multipart(source, size, to)?,
            false => self.resumable(source, size, to)?,
        };
        // An empty file may come back without a checksum; its size says enough.
        anyhow::ensure!(matches_upload(&made, size, &md5), "Google Drive holds a different copy than the one this computer sent");
        Ok(made.into())
    }

    /// The metadata a new file starts with, and the ID it is made with. A
    /// new version of a file changes neither.
    fn metadata(&self, to: UploadTo<'_>) -> Result<(String, Option<String>)> {
        match to {
            UploadTo::New { parent, name } => {
                let id = self.fresh_id()?;
                Ok((serde_json::json!({ "id": id, "name": name, "parents": [parent] }).to_string(), Some(id)))
            }
            UploadTo::Version { .. } => Ok(("{}".into(), None)),
        }
    }

    /// Where an upload begins: a new file, or a new version of one.
    fn upload_request(&self, to: UploadTo<'_>, kind: &str) -> ureq::Request {
        let request = match to {
            UploadTo::New { .. } => self.agent.post(&self.upload_url("/files")),
            UploadTo::Version { id } => self.agent.request("PATCH", &self.upload_url(&format!("/files/{id}"))),
        };
        request.query("uploadType", kind).query("fields", &format!("{FILE_FIELDS},md5Checksum"))
    }

    fn multipart(&self, source: &Path, size: u64, to: UploadTo<'_>) -> Result<(WireFile, String)> {
        let bytes = std::fs::read(source).with_context(|| format!("cannot read {}", source.display()))?;
        anyhow::ensure!(bytes.len() as u64 == size, "{} changed while it was being uploaded", source.display());
        let md5 = hex::encode(Md5::digest(&bytes));
        let (metadata, id) = self.metadata(to)?;
        let boundary = format!("boxbox-{}", random_hex()?);
        let mut body = Vec::with_capacity(bytes.len() + metadata.len() + 256);
        write!(body, "--{boundary}\r\nContent-Type: {JSON}\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n")?;
        body.extend_from_slice(&bytes);
        write!(body, "\r\n--{boundary}--\r\n")?;
        let content_type = format!("multipart/related; boundary={boundary}");
        let send = || self.session.send_bytes(|| self.upload_request(to, "multipart").set("Content-Type", &content_type), &body);
        let made = match (&id, to) {
            (Some(id), _) => self.create(id, send)?,
            (None, UploadTo::Version { id }) => self.update_version(id, size, &md5, send)?,
            (None, UploadTo::New { .. }) => unreachable!("new files always carry a generated ID"),
        };
        crate::progress::advance(size);
        Ok((made, md5))
    }

    fn resumable(&self, source: &Path, size: u64, to: UploadTo<'_>) -> Result<(WireFile, String)> {
        let file = File::open(source).with_context(|| format!("cannot read {}", source.display()))?;
        let mut read = Hashed { file, md5: Md5::new(), read: 0, size };
        let (metadata, id) = self.metadata(to)?;
        let mut backoff = Backoff::new();
        loop {
            go_on(&self.session)?;
            let opened = self.session.send_bytes(|| self.upload_request(to, "resumable").set("Content-Type", JSON).set("X-Upload-Content-Length", &size.to_string()), metadata.as_bytes());
            let session = match opened.and_then(|response| self.session_url(response.header("location"))) {
                Ok(session) => session,
                Err(error) if taken(&error) => match &id {
                    // An earlier session finished after all.
                    Some(id) => return Ok((self.landed(id)?, read.finish()?)),
                    None => return Err(error),
                },
                Err(error) if transient(&error) => {
                    backoff.wait(error)?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            match self.send(&session, &mut read, &mut backoff) {
                Ok(made) => return Ok((made, read.finish()?)),
                Err(Stop::Expired) => backoff.wait(anyhow::anyhow!("Google Drive forgot the upload"))?,
                Err(Stop::Failed(error)) => {
                    // A sign-in that ended sends nothing more, not even this.
                    if !crate::api::stopped(&error) {
                        self.abandon(&session);
                    }
                    return Err(error);
                }
            }
        }
    }

    /// Sends the file to `session` chunk by chunk, from where Google says it is.
    fn send(&self, session: &str, read: &mut Hashed, backoff: &mut Backoff) -> Result<WireFile, Stop> {
        let mut buffer = vec![0; CHUNK];
        let mut held = 0;
        loop {
            go_on(&self.session).map_err(Stop::Failed)?;
            let whole = held == read.size;
            let sent = match whole {
                // Every byte is there and only the answer was lost.
                true => self.ask(session, read.size),
                false => {
                    let length = (read.size - held).min(CHUNK as u64) as usize;
                    let chunk = read.at(held, &mut buffer[..length]).map_err(Stop::Failed)?;
                    self.put(session, held, chunk, read.size)
                }
            };
            // After a failure, `recover` has waited and counted the try already.
            let (answer, recovered) = match sent {
                Ok(answer) => (answer, false),
                Err(error) => (self.recover(session, read.size, error, backoff)?, true),
            };
            match answer {
                Answer::Done(made) => return Ok(*made),
                Answer::Holds(holds) if holds > read.read => return Err(Stop::Failed(anyhow::anyhow!("Google Drive says it holds more of the file than was sent"))),
                Answer::Holds(_) if whole => return Err(Stop::Failed(anyhow::anyhow!("Google Drive holds the whole file but did not finish the upload"))),
                Answer::Holds(holds) => {
                    if holds > held {
                        backoff.progressed();
                    } else if !recovered {
                        // Google answered the chunk and kept none of it: a failed try too.
                        backoff.wait(anyhow::anyhow!(STALLED)).map_err(Stop::Failed)?;
                    }
                    held = holds;
                }
            }
        }
    }

    /// After a chunk failed: waits, then asks Google how much it holds,
    /// until it says or the tries run out.
    fn recover(&self, session: &str, size: u64, mut error: anyhow::Error, backoff: &mut Backoff) -> Result<Answer, Stop> {
        loop {
            go_on(&self.session).map_err(Stop::Failed)?;
            if expired(&error) {
                return Err(Stop::Expired);
            }
            if !transient(&error) {
                return Err(Stop::Failed(error));
            }
            backoff.wait(error).map_err(Stop::Failed)?;
            go_on(&self.session).map_err(Stop::Failed)?;
            match self.ask(session, size) {
                Ok(answer) => return Ok(answer),
                Err(next) => error = next,
            }
        }
    }

    /// One chunk. The session's address is its own credential, so no token goes with it.
    fn put(&self, session: &str, offset: u64, chunk: &[u8], size: u64) -> Result<Answer> {
        let end = offset + chunk.len() as u64 - 1;
        let response = self
            .agent
            .put(session)
            .set("Content-Length", &chunk.len().to_string())
            .set("Content-Range", &format!("bytes {offset}-{end}/{size}"))
            .send(Cancellable { bytes: chunk, session: &self.session })
            .map_err(failure)?;
        answer(response, size)
    }

    /// How much of the file Google holds.
    fn ask(&self, session: &str, size: u64) -> Result<Answer> {
        let response = self.agent.put(session).set("Content-Range", &format!("bytes */{size}")).send_bytes(&[]).map_err(failure)?;
        answer(response, size)
    }

    /// Tells Google a session will not be finished. It would hold nothing in
    /// Drive either way, and expire within a week.
    fn abandon(&self, session: &str) {
        // Not the error itself: it names the session's address, which is its credential.
        match self.agent.delete(session).timeout(Duration::from_secs(5)).call() {
            // 499: the session is cancelled.
            Ok(_) | Err(ureq::Error::Status(499, _)) => {}
            Err(ureq::Error::Status(status, _)) => log::info!("Google Drive answered an abandoned upload with HTTP {status}"),
            Err(ureq::Error::Transport(_)) => log::info!("Google Drive could not be told an upload was abandoned"),
        }
    }

    /// A session's address, which must be on Drive's upload origin: the file's bytes go there.
    fn session_url(&self, location: Option<&str>) -> Result<String> {
        let upload = url::Url::parse(&self.session.endpoints().upload).context("the upload endpoint is not a URL")?;
        let session = upload.join(location.context("Google Drive started no upload")?).context("Google Drive started an upload BoxBox cannot read")?;
        anyhow::ensure!(session.origin() == upload.origin(), "Google Drive started an upload on another site");
        Ok(session.into())
    }

    /// Sends the create of the item `id` until it lands. A retry that finds
    /// `id` taken means the try before landed and its answer was lost.
    fn create(&self, id: &str, send: impl Fn() -> Result<ureq::Response>) -> Result<WireFile> {
        let mut backoff = Backoff::new();
        loop {
            crate::progress::check()?;
            // An answer cut short leaves the create unknown, as no answer does.
            match send().and_then(|response| read_json(response).map_err(|error| error.context(Unreachable))) {
                Ok(made) => return Ok(made),
                Err(error) if taken(&error) => return self.landed(id),
                Err(error) if transient(&error) => backoff.wait(error)?,
                Err(error) => return Err(error),
            }
        }
    }

    /// Sends a small version update until it lands. If the reply is lost,
    /// checks Drive before repeating the PATCH so an update that already
    /// landed does not create a duplicate revision.
    fn update_version(&self, id: &str, size: u64, md5: &str, send: impl Fn() -> Result<ureq::Response>) -> Result<WireFile> {
        let mut backoff = Backoff::new();
        loop {
            crate::progress::check()?;
            match send().and_then(|response| read_json(response).map_err(|error| error.context(Unreachable))) {
                Ok(made) => return Ok(made),
                Err(error) if error.downcast_ref::<Unreachable>().is_some() => {
                    if let Ok(current) = self.landed(id) {
                        if matches_upload(&current, size, md5) {
                            return Ok(current);
                        }
                    }
                    backoff.wait(error)?;
                }
                Err(error) if transient(&error) => backoff.wait(error)?,
                Err(error) => return Err(error),
            }
        }
    }

    /// The item `id`, made by an earlier try.
    fn landed(&self, id: &str) -> Result<WireFile> {
        again(|| self.session.send(|| self.agent.get(&self.url(&format!("/files/{id}"))).query("fields", &format!("{FILE_FIELDS},md5Checksum"))).and_then(read_json))
    }

    /// An ID for a new item, asked of Google ahead in batches.
    fn fresh_id(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct Generated {
            ids: Vec<String>,
        }
        if let Some(id) = self.fresh_ids.lock().unwrap_or_else(PoisonError::into_inner).pop() {
            return Ok(id);
        }
        let generated: Generated = again(|| {
            self.session.send(|| self.agent.get(&self.url("/files/generateIds")).query("count", ID_BATCH).query("space", "drive").query("type", "files")).and_then(read_json)
        })?;
        // Each goes into a path and a URL.
        let mut fresh: Vec<String> = generated.ids.into_iter().filter(|id| (1..=256).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))).collect();
        let id = fresh.pop().context("Google Drive gave no IDs for new items")?;
        self.fresh_ids.lock().unwrap_or_else(PoisonError::into_inner).extend(fresh);
        Ok(id)
    }
}

/// Whether Drive's record matches the bytes this computer sent.
fn matches_upload(made: &WireFile, size: u64, md5: &str) -> bool {
    made.size == Some(size) && made.md5_checksum.as_deref().map_or(size == 0, |sum| sum.eq_ignore_ascii_case(md5))
}

/// Google's answer to a chunk or a question about a session.
fn answer(response: ureq::Response, size: u64) -> Result<Answer> {
    match response.status() {
        // An answer cut short is asked for again, as no answer is.
        200 | 201 => Ok(Answer::Done(Box::new(read_json(response).map_err(|error| error.context(Unreachable))?))),
        // Resume Incomplete: `Range: bytes=0-<last>` once Google holds any of it.
        308 => {
            let holds = match response.header("range") {
                None => 0,
                Some(range) => range.strip_prefix("bytes=0-").and_then(|last| last.parse::<u64>().ok()).context("Google Drive said how much it holds in a way BoxBox cannot read")? + 1,
            };
            anyhow::ensure!(holds <= size, "Google Drive says it holds more than the whole file");
            Ok(Answer::Holds(holds))
        }
        status => bail!("Google Drive answered the upload with HTTP {status}"),
    }
}

/// Whether trying again may work: no answer came, Google had trouble, or it asked to slow down.
fn transient(error: &anyhow::Error) -> bool {
    if error.downcast_ref::<Unreachable>().is_some() {
        return true;
    }
    error.downcast_ref::<Rejected>().is_some_and(|rejected| match rejected.status {
        408 | 429 | 500..=599 => true,
        403 => rejected.failure.code.as_deref().is_some_and(|code| code.to_ascii_lowercase().ends_with("ratelimitexceeded")),
        _ => false,
    })
}

/// Google no longer knows the session.
fn expired(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Rejected>().is_some_and(|rejected| matches!(rejected.status, 404 | 410))
}

/// The ID a create carried is in use: the create landed before.
fn taken(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Rejected>().is_some_and(|rejected| rejected.status == 409)
}

/// Fails once the transfer is cancelled, or the account's sign-in ended:
/// Google refused it, or it was disconnected here.
fn go_on(session: &Session) -> Result<()> {
    crate::progress::check()?;
    match session.stopped() {
        Some(stopped) => Err(std::io::Error::other(stopped).into()),
        None => Ok(()),
    }
}

/// Runs `step` until it works, waiting longer between tries that may work next time.
fn again<T>(step: impl Fn() -> Result<T>) -> Result<T> {
    let mut backoff = Backoff::new();
    loop {
        match step() {
            Err(error) if transient(&error) => backoff.wait(error)?,
            result => return result,
        }
    }
}

fn random_hex() -> Result<String> {
    let mut bytes = [0; 12];
    getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("the system has no randomness to offer: {error}"))?;
    Ok(hex::encode(bytes))
}

/// Waits between tries, twice as long each time, while nothing moves forward.
struct Backoff {
    tries: u32,
    wait: Duration,
}

impl Backoff {
    fn new() -> Self {
        Self { tries: 0, wait: FIRST_WAIT }
    }

    /// Waits before the next try, or hands `error` back once the tries run
    /// out. A cancel ends the wait.
    fn wait(&mut self, error: anyhow::Error) -> Result<()> {
        self.tries += 1;
        if self.tries >= TRIES {
            return Err(error);
        }
        log::info!("trying Google Drive again in {:?}: {error:#}", self.wait);
        let until = Instant::now() + self.wait;
        loop {
            crate::progress::check()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
        self.wait = (self.wait * 2).min(MAX_WAIT);
        Ok(())
    }

    /// Google took more of the file, so the count starts again.
    fn progressed(&mut self) {
        *self = Self::new();
    }
}

/// The file being uploaded, read at any offset. Each byte counts once
/// towards its MD5 and the progress, however often a chunk is sent again.
struct Hashed {
    file: File,
    md5: Md5,
    /// How far the file has been read.
    read: u64,
    size: u64,
}

impl Hashed {
    /// The bytes at `offset`, which is never past what was read before.
    fn at<'b>(&mut self, offset: u64, buffer: &'b mut [u8]) -> Result<&'b [u8]> {
        anyhow::ensure!(offset <= self.read, "the upload skipped part of the file");
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(buffer).context("the file changed while it was being uploaded")?;
        let end = offset + buffer.len() as u64;
        if end > self.read {
            let new = &buffer[(self.read - offset) as usize..];
            self.md5.update(new);
            crate::progress::advance(new.len() as u64);
            self.read = end;
        }
        Ok(buffer)
    }

    /// The MD5 of the whole file, reading what was never sent.
    fn finish(&mut self) -> Result<String> {
        let mut buffer = vec![0; CHUNK];
        while self.read < self.size {
            let length = (self.size - self.read).min(CHUNK as u64) as usize;
            let read = self.read;
            self.at(read, &mut buffer[..length])?;
        }
        Ok(hex::encode(self.md5.clone().finalize()))
    }
}

/// A chunk's bytes, which stop coming once the transfer is cancelled or the sign-in ends.
struct Cancellable<'a> {
    bytes: &'a [u8],
    session: &'a Session,
}

impl Read for Cancellable<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        go_on(self.session).map_err(|stopped| std::io::Error::other(stopped.to_string()))?;
        self.bytes.read(buffer)
    }
}
