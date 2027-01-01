//! The requests to one bucket, each signed for its region. Answers are read
//! up to a limit, downloads stream, and uploads go up in parts of a fixed
//! size, so memory stays flat whatever the file. A multipart upload or copy
//! that fails or is cancelled is aborted, even when its bucket is removed
//! meanwhile, so it leaves no parts behind. A copy or a move's download reads
//! one version of its source, by its ETag, and a write counts as done only
//! when the provider's answer says so.

use std::io::Read;
use std::sync::{Arc, PoisonError, RwLock};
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
/// Bounds total entries and key/prefix/ETag bytes accumulated by a single
/// `Client::list` call so a lying endpoint cannot exhaust memory.
const MAX_LIST_ENTRIES: usize = 250_000;
const MAX_LIST_BYTES: usize = 64 * 1024 * 1024;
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
    /// Shared by every copy of this client, until `end` drops them.
    keys: Arc<RwLock<Option<Keys>>>,
    agent: ureq::Agent,
    clock: fn() -> DateTime<Utc>,
    part_size: u64,
    /// The largest object copied in one request, and the part size above it.
    copy_limit: u64,
    copy_part: u64,
    max_list_entries: usize,
    max_list_bytes: usize,
}

/// An object's size and time.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Head {
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<i64>,
    pub version: Version,
    /// The headers S3 keeps with it, which CopyObject carries over.
    pub stored: Vec<(String, String)>,
}

/// Which version of an object a listing or HeadObject saw, by its ETag. A
/// copy or a move's download reads only that version, and a move deletes
/// its original only while it is still that one. A version ID is never
/// sent: AWS then wants `s3:GetObjectVersion`, which keys that may read
/// often lack, and the ETag condition already keeps the read to one version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Version {
    /// Without its quotes (`xml::etag`); none from a server that sends none.
    pub etag: Option<String>,
}

/// What a write's answer must be to count as done.
struct Expected<'a> {
    /// The answer's root element, such as `CopyObjectResult`.
    root: &'static str,
    /// Whether it must name the new object's ETag.
    etag: bool,
    /// The object the write makes, and its size, which HeadObject checks
    /// when the answer is neither the result nor an `<Error>`.
    key: &'a str,
    size: u64,
}

/// A multipart upload under way, by its upload ID. It keeps the keys it
/// started with only to abort itself: Remove ends the client meanwhile,
/// and its parts must still go. Nothing else is signed with them.
struct Multipart {
    id: String,
    abort: Keys,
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
    headers: Vec<(String, String)>,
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
        self.headers.push((name.to_string(), value.into()));
        self
    }

    fn headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers.extend(headers);
        self
    }

    fn body(self, body: Body<'a>) -> Self {
        Self { body, ..self }
    }
}

impl Client {
    pub(crate) fn new(bucket: Bucket, keys: Keys) -> Self {
        let agent = ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout_read(IO_TIMEOUT).timeout_write(IO_TIMEOUT).redirects(0).build();
        Self {
            bucket,
            keys: Arc::new(RwLock::new(Some(keys))),
            agent,
            clock: Utc::now,
            part_size: PART_SIZE,
            copy_limit: MAX_COPY,
            copy_part: COPY_PART,
            max_list_entries: MAX_LIST_ENTRIES,
            max_list_bytes: MAX_LIST_BYTES,
        }
    }

    /// Drops the keys from this client and every copy of it: each request
    /// from now on, and each download under way, fails without reaching the
    /// provider. Only a multipart upload under way still aborts itself.
    pub(crate) fn end(&self) {
        *self.keys.write().unwrap_or_else(PoisonError::into_inner) = None;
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

    #[cfg(test)]
    pub(crate) fn with_list_limits(self, max_list_entries: usize, max_list_bytes: usize) -> Self {
        Self { max_list_entries, max_list_bytes, ..self }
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
        let mut bytes: usize = 0;
        for _ in 0..MAX_PAGES {
            let page = self.page(prefix, delimited, token.as_deref(), None)?;
            let entries = all.objects.len() + all.prefixes.len() + page.objects.len() + page.prefixes.len();
            let page_bytes: usize = page.objects.iter().map(|object| object.key.len() + object.etag.as_ref().map_or(0, String::len)).sum::<usize>()
                + page.prefixes.iter().map(String::len).sum::<usize>();
            bytes = bytes.saturating_add(page_bytes);
            anyhow::ensure!(entries <= self.max_list_entries && bytes <= self.max_list_bytes, UNREADABLE);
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

    /// One ListObjectsV2 page. Keys and folders outside `prefix`, which only
    /// a broken or lying provider sends, are left out, so each one a caller
    /// gets starts with `prefix`.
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
        let mut page = xml::page(&read_text(self.send(call)?)?)?;
        let sent = page.objects.len() + page.prefixes.len();
        page.objects.retain(|object| object.key.starts_with(prefix));
        page.prefixes.retain(|folder| folder.starts_with(prefix));
        let strays = sent - page.objects.len() - page.prefixes.len();
        if strays > 0 {
            log::warn!("{} listed {strays} key(s) outside the prefix {prefix:?} it was asked for; they are left out", self.bucket.host());
        }
        Ok(page)
    }

    /// The object's size and time, or `None` when there is no such object.
    pub(crate) fn head(&self, key: &str) -> Result<Option<Head>> {
        match self.send(Call::new("HEAD", Some(key), Action::Read)) {
            Ok(response) => Ok(Some(Head {
                size: response.header("content-length").and_then(|length| length.parse().ok()).context(UNREADABLE)?,
                modified: response.header("last-modified").and_then(|time| DateTime::parse_from_rfc2822(time).ok()).map(|time| time.timestamp_millis()),
                version: Version { etag: response.header("etag").and_then(xml::etag) },
                stored: response.headers_names().into_iter().filter(|name| kept(name)).filter_map(|name| Some((name.clone(), response.header(&name)?.to_string()))).collect(),
            })),
            Err(error) if matches!(error.downcast_ref::<Problem>(), Some(Problem::Gone)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The object's bytes as they stream in, only while it is still `seen`
    /// where that names an ETag: the provider answers 412 for one that
    /// changed. A body cut short fails its read, and so does one whose
    /// bucket is removed meanwhile.
    pub(crate) fn get(&self, key: &str, seen: &Version) -> Result<Box<dyn Read + Send>> {
        let call = Call::new("GET", Some(key), Action::Read).headers(if_match("if-match", seen));
        let reader = self.send(call)?.into_reader();
        Ok(Box::new(UntilEnded { reader, keys: self.keys.clone() }))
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
        let upload = self.start_multipart(key, vec![("content-type".into(), content_type(key))])?;
        let sent = self.send_parts(key, &upload.id, source, size, part_size).and_then(|parts| self.complete(key, &upload.id, &parts, size).map(drop));
        if sent.is_err() {
            self.abort(key, &upload);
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

    /// Starts a multipart upload of an object that `headers` describe.
    fn start_multipart(&self, key: &str, headers: Vec<(String, String)>) -> Result<Multipart> {
        let keys = self.keys()?;
        let call = Call::new("POST", Some(key), Action::Write).query("uploads", "").headers(headers).body(Body::Bytes(&[]));
        let id = xml::upload_id(&read_text(self.signed(call, &keys)?)?)?;
        Ok(Multipart { id, abort: keys })
    }

    /// Joins the parts into the object, unless the transfer was cancelled
    /// while the last one went: then the caller aborts the upload.
    fn complete(&self, key: &str, id: &str, parts: &[(u32, String)], size: u64) -> Result<Version> {
        crate::progress::check()?;
        let body = xml::complete(parts);
        let call = Call::new("POST", Some(key), Action::Write).query("uploadId", id).header("content-type", "application/xml").body(Body::Bytes(body.as_bytes()));
        self.confirmed(call, Expected { root: "CompleteMultipartUploadResult", etag: false, key, size })
    }

    /// Drops an unfinished upload's parts, with the keys it started with,
    /// so the parts go even when the bucket was removed meanwhile. It runs
    /// after a failure or a cancel, so its own failure is only logged.
    fn abort(&self, key: &str, upload: &Multipart) {
        if let Err(error) = self.signed(Call::new("DELETE", Some(key), Action::Delete).query("uploadId", upload.id.as_str()), &upload.abort) {
            log::warn!("the storage provider did not abort an upload to {key}: {error:#}");
        }
    }

    /// Copies `from`, the version of it `seen` names, to `to` on the
    /// provider, without the bytes passing through this computer:
    /// CopyObject up to 5 GiB, in parts beyond. In parts the copy is a new
    /// upload, so it is given the headers the original keeps, as CopyObject
    /// does, and every part reads the ETag its HeadObject found. Returns the
    /// version copied, which a move checks before it deletes `from`.
    pub(crate) fn copy(&self, from: &str, seen: &Version, to: &str, size: u64) -> Result<Version> {
        self.copy_with_dest(from, seen, to, size).map(|(source, _)| source)
    }

    /// As `copy`, returning both the source version read and the destination
    /// version written so callers can safely roll back only what they created.
    pub(crate) fn copy_with_dest(&self, from: &str, seen: &Version, to: &str, size: u64) -> Result<(Version, Version)> {
        if size <= self.copy_limit {
            let call = Call::new("PUT", Some(to), Action::Write).headers(self.copy_source(from, seen)).body(Body::Bytes(&[]));
            let dest = self.confirmed(call, Expected { root: "CopyObjectResult", etag: true, key: to, size })?;
            return Ok((seen.clone(), dest));
        }
        let original = self.head(from)?.ok_or(Problem::Gone)?;
        let source = self.copy_source(from, &original.version);
        let upload = self.start_multipart(to, original.stored)?;
        let copied = self.copy_parts(&source, to, &upload.id, original.size).and_then(|parts| self.complete(to, &upload.id, &parts, original.size));
        if copied.is_err() {
            self.abort(to, &upload);
        }
        copied.map(|dest| (original.version, dest))
    }

    /// `x-amz-copy-source` for `key`, read only while its ETag is still
    /// `version`'s: the provider answers 412 for a source that changed. A
    /// provider that ignores the condition copies the key as it is now.
    fn copy_source(&self, key: &str, version: &Version) -> Vec<(String, String)> {
        let mut headers = vec![("x-amz-copy-source".to_string(), self.bucket.copy_source(key))];
        headers.extend(if_match("x-amz-copy-source-if-match", version));
        headers
    }

    /// UploadPartCopy for each range of the source.
    fn copy_parts(&self, source: &[(String, String)], to: &str, id: &str, size: u64) -> Result<Vec<(u32, String)>> {
        let mut parts = Vec::new();
        for (index, start) in (0..size).step_by(usize::try_from(self.copy_part)?).enumerate() {
            crate::progress::check()?;
            let number = u32::try_from(index + 1)?;
            let range = format!("bytes={start}-{}", (start + self.copy_part).min(size) - 1);
            let call = Call::new("PUT", Some(to), Action::Write)
                .query("partNumber", number.to_string())
                .query("uploadId", id)
                .headers(source.to_vec())
                .header("x-amz-copy-source-range", range)
                .body(Body::Bytes(&[]));
            parts.push((number, xml::copied_part(&read_text(self.send(call)?)?)?));
        }
        Ok(parts)
    }

    pub(crate) fn delete(&self, key: &str) -> Result<()> {
        self.send(Call::new("DELETE", Some(key), Action::Delete)).map(drop)
    }

    /// Deletes a move's original at `key` only while it is still `version`,
    /// the one its copy or download read: what another app put there since
    /// stays. An
    /// original already gone is left so. Without an ETag to compare, from a
    /// server that sends none, it is deleted as before.
    pub(crate) fn delete_original(&self, key: &str, version: &Version) -> Result<()> {
        if version.etag.is_some() {
            match self.head(key)? {
                None => return Ok(()),
                Some(now) if now.version.etag == version.etag => {}
                Some(_) => return Err(Problem::Changed.into()),
            }
        }
        self.delete(key)
    }

    /// Sends a write whose 200 may still carry an `<Error>`, as
    /// CompleteMultipartUpload's and CopyObject's can. It is done when the
    /// answer is the result `expected` names; any other answer, empty or
    /// not S3's, counts only if HeadObject finds the object it makes.
    fn confirmed(&self, call: Call<'_>, expected: Expected<'_>) -> Result<Version> {
        let (action, sent) = (call.action, (self.clock)());
        let text = read_text(self.send(call)?)?;
        if let Some(failure) = xml::failure(&text) {
            return Err(Problem::of(200, Some(failure), self.context(action, None, sent)).into());
        }
        if let Some(etag) = xml::result_etag(&text, expected.root, expected.etag) {
            return Ok(Version { etag });
        }
        match self.head(expected.key)? {
            Some(head) if head.size == expected.size => {
                log::info!("{} answered a write to {} with no {}, but the object is there", self.bucket.host(), expected.key, expected.root);
                Ok(head.version)
            }
            _ => anyhow::bail!(UNREADABLE),
        }
    }

    /// The keys every request signs with, until `end` drops them.
    fn keys(&self) -> Result<Keys> {
        self.keys.read().unwrap_or_else(PoisonError::into_inner).clone().ok_or_else(|| Problem::Removed.into())
    }

    fn send(&self, call: Call<'_>) -> Result<ureq::Response> {
        let keys = self.keys()?;
        self.signed(call, &keys)
    }

    /// Sends `call` signed with `keys`.
    fn signed(&self, call: Call<'_>, keys: &Keys) -> Result<ureq::Response> {
        let address = self.bucket.address(call.key);
        let query = sigv4::query(&call.query);
        let url = if query.is_empty() { address.url.clone() } else { format!("{}?{query}", address.url) };
        let payload = match &call.body {
            Body::Empty => sigv4::EMPTY_SHA256.to_string(),
            Body::Bytes(bytes) | Body::Counted(bytes) => sigv4::sha256_hex(bytes),
        };
        let time = (self.clock)();
        let mut headers = vec![("host", address.host.clone()), ("x-amz-content-sha256", payload.clone()), ("x-amz-date", sigv4::amz_date(time))];
        headers.extend(call.headers.iter().map(|(name, value)| (name.as_str(), value.clone())));
        let signed = sigv4::Request { method: call.method, path: &address.path, query: &call.query, headers: &headers, payload: &payload };
        let authorization = sigv4::authorization(&signed, &sigv4::Scope { region: self.bucket.region(), service: "s3", time }, keys);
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

/// The header `name` asking for `version`'s ETag, when it names one.
fn if_match(name: &str, version: &Version) -> Vec<(String, String)> {
    version.etag.iter().map(|etag| (name.to_string(), format!("\"{etag}\""))).collect()
}

/// Whether S3 keeps the header `name` with an object: how it is served,
/// and the metadata its uploader gave.
pub(super) fn kept(name: &str) -> bool {
    matches!(name, "content-type" | "content-disposition" | "content-encoding" | "content-language" | "cache-control" | "expires") || name.starts_with("x-amz-meta-")
}

/// The type a key's name says, which a provider serves the object with.
fn content_type(key: &str) -> String {
    crate::local::mime::from_name(std::path::Path::new(key)).unwrap_or_else(|| "application/octet-stream".into())
}

/// A download that stops once its client is ended.
struct UntilEnded {
    reader: Box<dyn Read + Send>,
    keys: Arc<RwLock<Option<Keys>>>,
}

impl Read for UntilEnded {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.keys.read().unwrap_or_else(PoisonError::into_inner).is_none() {
            return Err(std::io::Error::other(Problem::Removed));
        }
        self.reader.read(buffer)
    }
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
