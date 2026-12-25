//! The requests to one bucket, each signed for its region. Answers are read
//! up to a limit, downloads stream, and uploads go up in parts of a fixed
//! size, so memory stays flat whatever the file. A multipart upload or copy
//! that fails or is cancelled is aborted, so it leaves no parts behind.

use std::io::Read;
use std::time::Duration;

use anyhow::{Context as _, Result};
use chrono::{DateTime, Utc};

use super::problem::{Action, Context, Problem};
use super::service::Bucket;
use super::sigv4::{self, Keys};
use super::xml::{self, Page};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const IO_TIMEOUT: Duration = Duration::from_secs(60);
/// A listing page holds at most 1,000 keys of at most 1 KB each.
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ERROR_BYTES: u64 = 64 * 1024;
/// A folder that keeps sending pages past this many is not a real one.
const MAX_PAGES: usize = 1000;
/// Files up to this size go up in one request; larger ones in parts this
/// size, or larger to stay within S3's 10,000 parts.
const PART_SIZE: u64 = 8 * 1024 * 1024;
const MAX_PARTS: u64 = 10_000;
/// CopyObject copies at most 5 GiB; larger objects are copied in parts.
const MAX_COPY: u64 = 5 * 1024 * 1024 * 1024;
const COPY_PART: u64 = 1024 * 1024 * 1024;
const UNREADABLE: &str = "the storage provider sent an answer BoxBox does not understand";
const CHANGED: &str = "the file changed while it was being uploaded";

#[derive(Clone)]
pub(crate) struct Client {
    bucket: Bucket,
    keys: Keys,
    agent: ureq::Agent,
    clock: fn() -> DateTime<Utc>,
    part_size: u64,
    /// The largest object copied in one request, and the part size above it.
    copy_limit: u64,
    copy_part: u64,
}

/// An object's size and time.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Head {
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<i64>,
}

enum Body<'a> {
    Empty,
    Bytes(&'a [u8]),
    /// Counted towards the transfer's progress as it goes out, and stopped
    /// by its Cancel.
    Counted(&'a [u8]),
}

/// One request: about `key`, or the bucket itself.
struct Call<'a> {
    method: &'static str,
    key: Option<&'a str>,
    query: Vec<(&'static str, String)>,
    headers: Vec<(&'static str, String)>,
    body: Body<'a>,
    action: Action,
}

impl<'a> Call<'a> {
    fn new(method: &'static str, key: Option<&'a str>, action: Action) -> Self {
        Self { method, key, query: Vec::new(), headers: Vec::new(), body: Body::Empty, action }
    }

    fn query(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.query.push((name, value.into()));
        self
    }

    fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn body(self, body: Body<'a>) -> Self {
        Self { body, ..self }
    }
}

impl Client {
    pub(crate) fn new(bucket: Bucket, keys: Keys) -> Self {
        let agent = ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout_read(IO_TIMEOUT).timeout_write(IO_TIMEOUT).redirects(0).build();
        Self { bucket, keys, agent, clock: Utc::now, part_size: PART_SIZE, copy_limit: MAX_COPY, copy_part: COPY_PART }
    }

    /// Sends every request to `server`, whatever its host, as a test's fake answers them all.
    #[cfg(test)]
    pub(crate) fn resolving_to(mut self, server: std::net::SocketAddr) -> Self {
        self.agent = ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout_read(IO_TIMEOUT).redirects(0).resolver(move |_: &str| Ok(vec![server])).build();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_clock(self, clock: fn() -> DateTime<Utc>) -> Self {
        Self { clock, ..self }
    }

    #[cfg(test)]
    pub(crate) fn with_part_size(self, part_size: u64) -> Self {
        Self { part_size, ..self }
    }

    #[cfg(test)]
    pub(crate) fn with_copy_parts(self, copy_limit: u64, copy_part: u64) -> Self {
        Self { copy_limit, copy_part, ..self }
    }

    pub(crate) fn bucket(&self) -> &Bucket {
        &self.bucket
    }

    /// Lists one key under `prefix`, which proves the keys, the bucket, its
    /// region, the clock and the right to list.
    pub(crate) fn check(&self, prefix: &str) -> Result<()> {
        self.page(prefix, true, None, Some(1)).map(drop)
    }

    /// Every key under `prefix`: with `delimited`, only what is directly
    /// inside, and the folders there as prefixes.
    pub(crate) fn list(&self, prefix: &str, delimited: bool) -> Result<Page> {
        let mut all = Page::default();
        let mut token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let page = self.page(prefix, delimited, token.as_deref(), None)?;
            all.objects.extend(page.objects);
            all.prefixes.extend(page.prefixes);
            match page.next {
                Some(next) => token = Some(next),
                None => return Ok(all),
            }
            crate::progress::check()?;
        }
        anyhow::bail!("the bucket kept sending more pages of this folder")
    }

    /// One ListObjectsV2 page.
    pub(crate) fn page(&self, prefix: &str, delimited: bool, token: Option<&str>, max_keys: Option<u32>) -> Result<Page> {
        let mut call = Call::new("GET", None, Action::List).query("list-type", "2").query("encoding-type", "url").query("prefix", prefix);
        if delimited {
            call = call.query("delimiter", "/");
        }
        if let Some(token) = token {
            call = call.query("continuation-token", token);
        }
        if let Some(max_keys) = max_keys {
            call = call.query("max-keys", max_keys.to_string());
        }
        xml::page(&read_text(self.send(call)?)?)
    }

    /// The object's size and time, or `None` when there is no such object.
    pub(crate) fn head(&self, key: &str) -> Result<Option<Head>> {
        match self.send(Call::new("HEAD", Some(key), Action::Read)) {
            Ok(response) => Ok(Some(Head {
                size: response.header("content-length").and_then(|length| length.parse().ok()).context(UNREADABLE)?,
                modified: response.header("last-modified").and_then(|time| DateTime::parse_from_rfc2822(time).ok()).map(|time| time.timestamp_millis()),
            })),
            Err(error) if matches!(error.downcast_ref::<Problem>(), Some(Problem::Gone)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The object's bytes as they stream in. A body cut short fails its read.
    pub(crate) fn get(&self, key: &str) -> Result<Box<dyn Read + Send>> {
        Ok(Box::new(self.send(Call::new("GET", Some(key), Action::Read))?.into_reader()))
    }

    /// One PutObject, counted as it goes out.
    pub(crate) fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        self.send(Call::new("PUT", Some(key), Action::Write).header("content-type", content_type(key)).body(Body::Counted(bytes))).map(drop)
    }

    /// Puts `size` bytes from `source` at `key`: in one request up to the
    /// part size, else as a multipart upload.
    pub(crate) fn upload(&self, key: &str, source: &mut impl Read, size: u64) -> Result<()> {
        if size <= self.part_size {
            let mut body = Vec::with_capacity(usize::try_from(size)?);
            source.take(size + 1).read_to_end(&mut body)?;
            anyhow::ensure!(body.len() as u64 == size, CHANGED);
            return self.put(key, &body);
        }
        let part_size = self.part_size.max(size.div_ceil(MAX_PARTS));
        let id = self.start_multipart(key)?;
        let sent = self.send_parts(key, &id, source, size, part_size).and_then(|parts| self.complete(key, &id, &parts));
        if sent.is_err() {
            self.abort(key, &id);
        }
        sent
    }

    fn send_parts(&self, key: &str, id: &str, source: &mut impl Read, size: u64, part_size: u64) -> Result<Vec<(u32, String)>> {
        let mut buffer = vec![0u8; usize::try_from(part_size)?];
        let (mut parts, mut left) = (Vec::new(), size);
        while left > 0 {
            crate::progress::check()?;
            let length = usize::try_from(left.min(part_size))?;
            source.read_exact(&mut buffer[..length]).context(CHANGED)?;
            let number = u32::try_from(parts.len() + 1)?;
            let call = Call::new("PUT", Some(key), Action::Write).query("partNumber", number.to_string()).query("uploadId", id).body(Body::Counted(&buffer[..length]));
            let response = self.send(call)?;
            let tag = response.header("etag").filter(|tag| !tag.is_empty()).context("the storage provider did not confirm a part")?.to_string();
            parts.push((number, tag));
            left -= length as u64;
        }
        anyhow::ensure!(source.read(&mut [0u8; 1])? == 0, CHANGED);
        Ok(parts)
    }

    fn start_multipart(&self, key: &str) -> Result<String> {
        let call = Call::new("POST", Some(key), Action::Write).query("uploads", "").header("content-type", content_type(key)).body(Body::Bytes(&[]));
        xml::upload_id(&read_text(self.send(call)?)?)
    }

    fn complete(&self, key: &str, id: &str, parts: &[(u32, String)]) -> Result<()> {
        let body = xml::complete(parts);
        let call = Call::new("POST", Some(key), Action::Write).query("uploadId", id).header("content-type", "application/xml").body(Body::Bytes(body.as_bytes()));
        self.confirmed(call).map(drop)
    }

    /// Drops an unfinished upload's parts. It runs after a failure or a
    /// cancel, so its own failure is only logged.
    fn abort(&self, key: &str, id: &str) {
        if let Err(error) = self.send(Call::new("DELETE", Some(key), Action::Delete).query("uploadId", id)) {
            log::warn!("the storage provider did not abort an upload to {key}: {error:#}");
        }
    }

    /// Copies `from` to `to` on the provider, without the bytes passing
    /// through this computer: CopyObject up to 5 GiB, in parts beyond.
    pub(crate) fn copy(&self, from: &str, to: &str, size: u64) -> Result<()> {
        let source = self.bucket.copy_source(from);
        if size <= self.copy_limit {
            return self.confirmed(Call::new("PUT", Some(to), Action::Write).header("x-amz-copy-source", source).body(Body::Bytes(&[]))).map(drop);
        }
        let id = self.start_multipart(to)?;
        let copied = self.copy_parts(&source, to, &id, size).and_then(|parts| self.complete(to, &id, &parts));
        if copied.is_err() {
            self.abort(to, &id);
        }
        copied
    }

    /// UploadPartCopy for each range of the source.
    fn copy_parts(&self, source: &str, to: &str, id: &str, size: u64) -> Result<Vec<(u32, String)>> {
        let mut parts = Vec::new();
        for (index, start) in (0..size).step_by(usize::try_from(self.copy_part)?).enumerate() {
            crate::progress::check()?;
            let number = u32::try_from(index + 1)?;
            let range = format!("bytes={start}-{}", (start + self.copy_part).min(size) - 1);
            let call = Call::new("PUT", Some(to), Action::Write)
                .query("partNumber", number.to_string())
                .query("uploadId", id)
                .header("x-amz-copy-source", source)
                .header("x-amz-copy-source-range", range)
                .body(Body::Bytes(&[]));
            parts.push((number, xml::copied_part(&read_text(self.send(call)?)?)?));
        }
        Ok(parts)
    }

    pub(crate) fn delete(&self, key: &str) -> Result<()> {
        self.send(Call::new("DELETE", Some(key), Action::Delete)).map(drop)
    }

    /// The answer of a request whose 200 may still carry an `<Error>`, as
    /// CompleteMultipartUpload's and CopyObject's can.
    fn confirmed(&self, call: Call<'_>) -> Result<String> {
        let (action, sent) = (call.action, (self.clock)());
        let text = read_text(self.send(call)?)?;
        match xml::failure(&text) {
            Some(failure) => Err(Problem::of(200, Some(failure), self.context(action, None, sent)).into()),
            None => Ok(text),
        }
    }

    fn send(&self, call: Call<'_>) -> Result<ureq::Response> {
        let address = self.bucket.address(call.key);
        let query = sigv4::query(&call.query);
        let url = if query.is_empty() { address.url.clone() } else { format!("{}?{query}", address.url) };
        let payload = match &call.body {
            Body::Empty => sigv4::EMPTY_SHA256.to_string(),
            Body::Bytes(bytes) | Body::Counted(bytes) => sigv4::sha256_hex(bytes),
        };
        let time = (self.clock)();
        let mut headers = vec![("host", address.host.clone()), ("x-amz-content-sha256", payload.clone()), ("x-amz-date", sigv4::amz_date(time))];
        headers.extend(call.headers);
        let signed = sigv4::Request { method: call.method, path: &address.path, query: &call.query, headers: &headers, payload: &payload };
        let authorization = sigv4::authorization(&signed, &sigv4::Scope { region: self.bucket.region(), service: "s3", time }, &self.keys);
        let request = headers.iter().fold(self.agent.request(call.method, &url), |request, (name, value)| request.set(name, value)).set("authorization", &authorization);
        let answer = match call.body {
            Body::Empty => request.call(),
            Body::Bytes(bytes) => request.send_bytes(bytes),
            Body::Counted(bytes) => request.set("content-length", &bytes.len().to_string()).send(Counted(bytes)),
        };
        match answer {
            Ok(response) if (200..300).contains(&response.status()) => Ok(response),
            Ok(response) | Err(ureq::Error::Status(_, response)) => {
                let status = response.status();
                let region = response.header("x-amz-bucket-region").map(str::to_string);
                let mut body = Vec::new();
                let _ = response.into_reader().take(MAX_ERROR_BYTES).read_to_end(&mut body);
                let failure = xml::failure(&String::from_utf8_lossy(&body));
                Err(Problem::of(status, failure, self.context(call.action, region.as_deref(), time)).into())
            }
            Err(ureq::Error::Transport(transport)) => {
                // Cut off by the transfer's Cancel, not by the network.
                crate::progress::check()?;
                log::info!("{} did not answer: {transport}", self.bucket.host());
                Err(Problem::Unreachable { host: self.bucket.host().to_string() }.into())
            }
        }
    }

    fn context<'a>(&'a self, action: Action, region: Option<&'a str>, sent: DateTime<Utc>) -> Context<'a> {
        Context { action, bucket: self.bucket.name(), region, sent }
    }
}

/// An answer's text, up to 8 MB.
fn read_text(response: ureq::Response) -> Result<String> {
    let mut bytes = Vec::new();
    response.into_reader().take(MAX_ANSWER_BYTES + 1).read_to_end(&mut bytes).context("the storage provider’s answer stopped part way")?;
    anyhow::ensure!(bytes.len() as u64 <= MAX_ANSWER_BYTES, "the storage provider’s answer is larger than 8 MB");
    String::from_utf8(bytes).context(UNREADABLE)
}

/// The type a key's name says, which a provider serves the object with.
fn content_type(key: &str) -> String {
    crate::local::mime::from_name(std::path::Path::new(key)).unwrap_or_else(|| "application/octet-stream".into())
}

/// A body that counts what goes out and stops when the transfer is cancelled.
struct Counted<'a>(&'a [u8]);

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        crate::progress::check().map_err(std::io::Error::other)?;
        let length = buffer.len().min(self.0.len()).min(64 * 1024);
        buffer[..length].copy_from_slice(&self.0[..length]);
        self.0 = &self.0[length..];
        crate::progress::advance(length as u64);
        Ok(length)
    }
}
