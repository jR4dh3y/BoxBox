//! A loopback S3 server for tests. It checks every request's signature as
//! S3 does, from what arrived on the wire; keeps objects, their versions
//! when asked to, and multipart uploads in memory; lists with a prefix, a
//! delimiter and continuation tokens; copies only the version and ETag a
//! copy names; and records each request.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{NaiveDateTime, Utc};

use super::service::{Bucket, Style};
use super::sigv4::{self, Keys};
use super::Client;

pub(crate) const KEY_ID: &str = "AKIDFAKE";
pub(crate) const SECRET: &str = "fake/secret+key";
pub(crate) const BUCKET: &str = "photos";

pub(crate) fn keys() -> Keys {
    Keys { id: KEY_ID.into(), secret: SECRET.into() }
}

/// A request as it arrived.
pub(crate) struct Seen {
    pub method: String,
    pub host: String,
    /// The path with its query, as sent.
    pub target: String,
}

/// Another app's write of `bytes` at `key`, made once the request `after`
/// names (as `METHOD target`) has been handled, before its answer goes out.
pub(crate) struct Meanwhile {
    pub after: String,
    pub key: String,
    pub bytes: Vec<u8>,
}

/// A multipart upload's key, the headers it was started with, and each
/// part's bytes and ETag by number.
pub(crate) struct Upload {
    key: String,
    stored: Vec<(String, String)>,
    parts: BTreeMap<u32, (Vec<u8>, String)>,
}

#[derive(Default)]
pub(crate) struct State {
    pub objects: BTreeMap<String, Vec<u8>>,
    /// The headers S3 keeps that each object was put with, such as `content-type`.
    pub stored: HashMap<String, Vec<(String, String)>>,
    /// Unfinished multipart uploads by ID.
    pub uploads: HashMap<String, Upload>,
    pub requests: Vec<Seen>,
    /// At most this many keys and prefixes a page; S3's own is 1,000.
    pub page_size: usize,
    /// Listing is refused, as for keys that may only read and write.
    pub deny_list: bool,
    /// HeadObject and GetObject are refused, as for keys that may list and write but not read.
    pub deny_read: bool,
    /// CopyObject and CompleteMultipartUpload answer 200 with this body, as
    /// a broken server or proxy might; with `true` the write still happens.
    pub odd_answer: Option<(String, bool)>,
    /// This part number fails, as a dropped connection would.
    pub fail_part: Option<u32>,
    /// Called with each part's number once it is kept.
    pub on_part: Option<Box<dyn FnMut(u32) + Send>>,
    /// Keys every listing adds whatever its prefix, as a lying server's
    /// would; one ending in `/` as a folder.
    pub strays: Vec<String>,
    /// The region requests must be signed for, as the bucket's own.
    pub region: String,
    /// The bucket keeps every version written from now on, and HeadObject names each.
    pub versioned: bool,
    /// Copies read the key as it is now, whatever version or ETag they
    /// name, as a server without conditional copies would.
    pub ignore_conditions: bool,
    pub meanwhile: Option<Meanwhile>,
    /// Each kept version's key and bytes, by its ID.
    versions: HashMap<String, (String, Vec<u8>)>,
    next_upload: u64,
}

impl State {
    /// Writes `bytes` at `key`, keeping the version when the bucket keeps versions.
    pub(crate) fn keep(&mut self, key: String, bytes: Vec<u8>) {
        if self.versioned {
            self.versions.insert(version_id(&key, &bytes), (key.clone(), bytes.clone()));
        }
        self.objects.insert(key, bytes);
    }
}

/// An object's ETag, quoted as S3 sends it: its bytes' hash, as S3's MD5 is.
pub(crate) fn etag(bytes: &[u8]) -> String {
    format!("\"{}\"", &sigv4::sha256_hex(bytes)[..32])
}

/// A version's ID, from its key and bytes.
fn version_id(key: &str, bytes: &[u8]) -> String {
    format!("v-{}", &sigv4::sha256_hex(&[key.as_bytes(), b"\0", bytes].concat())[..16])
}

pub(crate) struct FakeS3 {
    pub addr: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl FakeS3 {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State { page_size: 1000, region: "us-east-1".into(), ..State::default() }));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                serve(stream, &shared);
            }
        });
        Self { addr, state }
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub(crate) fn put(&self, key: &str, bytes: &[u8]) {
        self.state().keep(key.into(), bytes.to_vec());
    }

    pub(crate) fn object(&self, key: &str) -> Option<Vec<u8>> {
        self.state().objects.get(key).cloned()
    }

    pub(crate) fn keys(&self) -> Vec<String> {
        self.state().objects.keys().cloned().collect()
    }

    /// Every request so far as `METHOD target`.
    pub(crate) fn lines(&self) -> Vec<String> {
        self.state().requests.iter().map(|seen| format!("{} {}", seen.method, seen.target)).collect()
    }

    /// The bucket at this server, path-style, as MinIO serves one.
    pub(crate) fn bucket(&self) -> Bucket {
        Bucket::at(&self.addr.to_string(), BUCKET, Style::Path)
    }

    /// A client of the bucket with the right keys.
    pub(crate) fn client(&self, style: Style) -> Client {
        let bucket = match style {
            Style::Path => self.bucket(),
            Style::VirtualHosted => Bucket::at(&format!("s3.test:{}", self.addr.port()), BUCKET, Style::VirtualHosted),
        };
        Client::new(bucket, keys()).resolving_to(self.addr)
    }
}

struct Request {
    method: String,
    target: String,
    path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    fn query(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn xml(body: String) -> Self {
        Self { status: 200, headers: vec![("Content-Type".into(), "application/xml".into())], body: body.into_bytes() }
    }

    fn empty(status: u16) -> Self {
        Self { status, headers: Vec::new(), body: Vec::new() }
    }

    fn error(status: u16, code: &str, extra: &str) -> Self {
        let body = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{code}</Message>{extra}<RequestId>fake</RequestId></Error>");
        Self { status, ..Self::xml(body) }
    }
}

fn serve(mut stream: TcpStream, state: &Mutex<State>) {
    let Some(request) = read(&stream) else { return };
    let reply = {
        let mut state = state.lock().unwrap();
        let seen = Seen { method: request.method.clone(), host: request.header("host").unwrap_or_default().to_string(), target: request.target.clone() };
        state.requests.push(seen);
        let reply = match authenticate(&request, &state.region) {
            Err(reply) => reply,
            Ok(()) => answer(&mut state, &request),
        };
        match state.meanwhile.take() {
            Some(write) if write.after == format!("{} {}", request.method, request.target) => state.keep(write.key, write.bytes),
            other => state.meanwhile = other,
        }
        reply
    };
    // A HEAD's length is the object's, with no body after it.
    let mut head = format!("HTTP/1.1 {} Fake\r\nContent-Length: {}\r\nConnection: close\r\n", reply.status, reply.body.len());
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    if request.method != "HEAD" {
        let _ = stream.write_all(&reply.body);
    }
}

fn read(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? <= 2 {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let length = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let query = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect();
    Some(Request { method, path: path.to_string(), target: target.clone(), query, headers, body })
}

/// Percent-decoding as S3 reads paths and queries: a `+` stays a plus.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = text
            .get(index + 1..index + 3)
            .filter(|hex| bytes[index] == b'%' && hex.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match byte {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// S3's own check of the `Authorization` header, made from what arrived.
fn authenticate(request: &Request, bucket_region: &str) -> Result<(), Reply> {
    let authorization = request.header("authorization").ok_or_else(|| Reply::error(403, "AccessDenied", ""))?;
    let field = |name: &str| authorization.split([' ', ',']).find_map(|part| part.strip_prefix(name)).unwrap_or_default().to_string();
    let credential = field("Credential=");
    let scope: Vec<&str> = credential.split('/').collect();
    let [id, day, region, service, "aws4_request"] = scope.as_slice() else { return Err(Reply::error(403, "AuthorizationHeaderMalformed", "")) };
    if *id != KEY_ID {
        return Err(Reply::error(403, "InvalidAccessKeyId", ""));
    }
    let date = request.header("x-amz-date").unwrap_or_default();
    let Ok(time) = NaiveDateTime::parse_from_str(date, "%Y%m%dT%H%M%SZ").map(|time| time.and_utc()) else {
        return Err(Reply::error(403, "AccessDenied", ""));
    };
    let now = Utc::now();
    if (now - time).num_minutes().abs() > 15 {
        let times = format!("<RequestTime>{date}</RequestTime><ServerTime>{}</ServerTime>", now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        return Err(Reply::error(403, "RequestTimeTooSkewed", &times));
    }
    if *region != bucket_region {
        return Err(Reply::error(400, "AuthorizationHeaderMalformed", &format!("<Region>{bucket_region}</Region>")));
    }
    let payload = request.header("x-amz-content-sha256").unwrap_or_default();
    if payload != sigv4::sha256_hex(&request.body) {
        return Err(Reply::error(400, "XAmzContentSHA256Mismatch", ""));
    }
    let signed = field("SignedHeaders=");
    let names: Vec<&str> = signed.split(';').collect();
    if !names.contains(&"host") || *day != time.format("%Y%m%d").to_string() || *service != "s3" {
        return Err(Reply::error(403, "SignatureDoesNotMatch", ""));
    }
    let headers: Vec<(&str, String)> = names.iter().map(|name| (*name, request.header(name).unwrap_or_default().to_string())).collect();
    let query: Vec<(&str, String)> = request.query.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
    let expected = sigv4::authorization(
        &sigv4::Request { method: &request.method, path: &request.path, query: &query, headers: &headers, payload },
        &sigv4::Scope { region, service, time },
        &keys(),
    );
    if expected != authorization {
        return Err(Reply::error(403, "SignatureDoesNotMatch", ""));
    }
    Ok(())
}

/// The bucket and key a request names, by its host or else its path.
fn locate(request: &Request) -> Option<(String, Option<String>)> {
    let host = request.header("host").unwrap_or_default();
    let path = request.path.strip_prefix('/')?;
    if host.strip_prefix(&format!("{BUCKET}.")).is_some_and(|rest| !rest.is_empty()) {
        return Some((BUCKET.to_string(), (!path.is_empty()).then(|| decode(path))));
    }
    let (bucket, key) = path.split_once('/').map_or((path, None), |(bucket, key)| (bucket, Some(key)));
    Some((decode(bucket), key.map(decode)))
}

fn answer(state: &mut State, request: &Request) -> Reply {
    let Some((bucket, key)) = locate(request) else { return Reply::error(400, "InvalidRequest", "") };
    if bucket != BUCKET {
        return Reply::error(404, "NoSuchBucket", "");
    }
    let Some(key) = key else {
        return match (request.method.as_str(), request.query("list-type")) {
            ("GET", Some("2")) if state.deny_list => Reply::error(403, "AccessDenied", ""),
            ("GET", Some("2")) => list(state, request),
            _ => Reply::error(400, "InvalidRequest", ""),
        };
    };
    let upload = request.query("uploadId").map(str::to_string);
    match (request.method.as_str(), upload) {
        ("HEAD" | "GET", None) if state.deny_read => Reply::empty(403),
        ("HEAD", None) => match state.objects.get(&key) {
            Some(bytes) => {
                let mut headers = vec![("Last-Modified".to_string(), "Fri, 02 Jan 2026 03:04:05 GMT".to_string()), ("ETag".to_string(), etag(bytes))];
                if state.versioned {
                    headers.push(("x-amz-version-id".to_string(), version_id(&key, bytes)));
                }
                headers.extend(state.stored.get(&key).cloned().unwrap_or_default());
                Reply { status: 200, headers, body: bytes.clone() }
            }
            None => Reply::empty(404),
        },
        ("GET", None) => match state.objects.get(&key) {
            Some(bytes) => Reply { status: 200, headers: vec![("Content-Type".into(), "application/octet-stream".into())], body: bytes.clone() },
            None => Reply::error(404, "NoSuchKey", ""),
        },
        ("PUT", None) => match request.header("x-amz-copy-source") {
            Some(_) => match copy_source(state, request) {
                Ok((from, bytes)) => {
                    let (answer, lands) = state.odd_answer.clone().unwrap_or_else(|| ("<CopyObjectResult><ETag>\"copied\"</ETag></CopyObjectResult>".into(), true));
                    if lands {
                        let stored = state.stored.get(&from).cloned().unwrap_or_default();
                        state.stored.insert(key.clone(), stored);
                        state.keep(key, bytes);
                    }
                    Reply::xml(answer)
                }
                Err(reply) => reply,
            },
            None => {
                state.stored.insert(key.clone(), stored(request));
                state.keep(key, request.body.clone());
                Reply { status: 200, headers: vec![("ETag".into(), "\"whole\"".into())], body: Vec::new() }
            }
        },
        ("PUT", Some(id)) => part(state, request, &id),
        ("POST", None) if request.query("uploads").is_some() => {
            state.next_upload += 1;
            let id = format!("upload-{}", state.next_upload);
            state.uploads.insert(id.clone(), Upload { key, stored: stored(request), parts: BTreeMap::new() });
            Reply::xml(format!("<InitiateMultipartUploadResult><Bucket>{BUCKET}</Bucket><Key>k</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"))
        }
        ("POST", Some(id)) => {
            let Some(Upload { key: upload_key, stored, parts }) = state.uploads.remove(&id) else { return Reply::error(404, "NoSuchUpload", "") };
            let body = std::str::from_utf8(&request.body).unwrap_or_default();
            let listed: Vec<(u32, String)> = roxmltree::Document::parse(body)
                .map(|document| {
                    let text = |part: roxmltree::Node<'_, '_>, name: &str| part.children().find(|child| child.has_tag_name(name)).and_then(|child| child.text()).map(str::to_string);
                    document.descendants().filter(|node| node.has_tag_name("Part")).filter_map(|part| Some((text(part, "PartNumber")?.parse().ok()?, text(part, "ETag")?))).collect()
                })
                .unwrap_or_default();
            let kept: Vec<(u32, String)> = parts.iter().map(|(number, (_, tag))| (*number, tag.clone())).collect();
            // S3 answers a failed completion with 200 and an error inside.
            if upload_key != key || listed.is_empty() || listed != kept {
                return Reply::xml("<Error><Code>InvalidPart</Code><Message>One or more of the specified parts could not be found.</Message></Error>".into());
            }
            let (answer, lands) = state.odd_answer.clone().unwrap_or_else(|| ("<CompleteMultipartUploadResult><ETag>\"whole\"</ETag></CompleteMultipartUploadResult>".into(), true));
            if lands {
                state.stored.insert(key.clone(), stored);
                state.keep(key, parts.into_values().flat_map(|(bytes, _)| bytes).collect());
            }
            Reply::xml(answer)
        }
        ("DELETE", Some(id)) => {
            state.uploads.remove(&id);
            Reply::empty(204)
        }
        ("DELETE", None) => {
            state.objects.remove(&key);
            Reply::empty(204)
        }
        _ => Reply::error(400, "InvalidRequest", ""),
    }
}

/// UploadPart, or UploadPartCopy with a source and a range.
fn part(state: &mut State, request: &Request, id: &str) -> Reply {
    let Some(number) = request.query("partNumber").and_then(|number| number.parse::<u32>().ok()) else { return Reply::error(400, "InvalidArgument", "") };
    if state.fail_part == Some(number) {
        return Reply::error(500, "InternalError", "");
    }
    let copied = request.header("x-amz-copy-source").is_some();
    let bytes = match copied {
        true => {
            let whole = match copy_source(state, request) {
                Ok((_, whole)) => whole,
                Err(reply) => return reply,
            };
            let range = request.header("x-amz-copy-source-range").and_then(|range| range.strip_prefix("bytes=")).and_then(|range| range.split_once('-'));
            let bounds = range.and_then(|(start, end)| Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?)));
            match bounds {
                Some((start, end)) if start <= end && end < whole.len() => whole[start..=end].to_vec(),
                _ => return Reply::error(400, "InvalidArgument", ""),
            }
        }
        false => request.body.clone(),
    };
    let tag = format!("\"part-{number}-{}\"", &sigv4::sha256_hex(&bytes)[..8]);
    let Some(upload) = state.uploads.get_mut(id) else { return Reply::error(404, "NoSuchUpload", "") };
    upload.parts.insert(number, (bytes, tag.clone()));
    if let Some(hook) = state.on_part.as_mut() {
        hook(number);
    }
    match copied {
        true => Reply::xml(format!("<CopyPartResult><ETag>{}</ETag></CopyPartResult>", tag.replace('"', "&quot;"))),
        false => Reply { status: 200, headers: vec![("ETag".into(), tag)], body: Vec::new() },
    }
}

/// The key and bytes a copy reads: what `x-amz-copy-source` names
/// (`bucket/key`, encoded, then `?versionId=` for one version), refused
/// with 412 unless its ETag is the one `x-amz-copy-source-if-match` asks for.
fn copy_source(state: &State, request: &Request) -> Result<(String, Vec<u8>), Reply> {
    let source = request.header("x-amz-copy-source").unwrap_or_default();
    let (path, version) = source.split_once("?versionId=").map_or((source, None), |(path, id)| (path, Some(decode(id))));
    let decoded = decode(path.trim_start_matches('/'));
    let Some(key) = decoded.split_once('/').filter(|(bucket, _)| *bucket == BUCKET).map(|(_, key)| key) else { return Err(Reply::error(404, "NoSuchKey", "")) };
    let bytes = match version.filter(|_| !state.ignore_conditions) {
        Some(id) => state.versions.get(&id).filter(|(kept, _)| kept == key).map(|(_, bytes)| bytes.clone()).ok_or_else(|| Reply::error(404, "NoSuchVersion", ""))?,
        None => state.objects.get(key).cloned().ok_or_else(|| Reply::error(404, "NoSuchKey", ""))?,
    };
    let wanted = request.header("x-amz-copy-source-if-match").filter(|_| !state.ignore_conditions);
    if wanted.is_some_and(|tag| tag.trim_matches('"') != etag(&bytes).trim_matches('"')) {
        return Err(Reply::error(412, "PreconditionFailed", ""));
    }
    Ok((key.to_string(), bytes))
}

/// The request's headers that S3 keeps with the object it makes.
fn stored(request: &Request) -> Vec<(String, String)> {
    request.headers.iter().filter(|(name, _)| super::client::kept(name)).cloned().collect()
}

/// ListObjectsV2 over the kept keys.
fn list(state: &State, request: &Request) -> Reply {
    let prefix = request.query("prefix").unwrap_or_default();
    let delimited = request.query("delimiter") == Some("/");
    let after = request.query("continuation-token").map(|token| String::from_utf8(hex::decode(token).unwrap_or_default()).unwrap_or_default());
    let limit = request.query("max-keys").and_then(|max| max.parse::<usize>().ok()).unwrap_or(1000).min(state.page_size);
    // Keys and folders in key order, each folder once: keys that share a
    // prefix sit together. A key has its size and ETag.
    let mut entries: Vec<(String, Option<(usize, String)>)> = Vec::new();
    for (key, bytes) in state.objects.range(prefix.to_string()..).take_while(|(key, _)| key.starts_with(prefix)) {
        let rest = &key[prefix.len()..];
        match rest.find('/').filter(|_| delimited) {
            Some(slash) => {
                let folder = format!("{prefix}{}", &rest[..=slash]);
                if entries.last().map(|(last, _)| last) != Some(&folder) {
                    entries.push((folder, None));
                }
            }
            None => entries.push((key.clone(), Some((bytes.len(), etag(bytes))))),
        }
    }
    entries.extend(state.strays.iter().map(|key| (key.clone(), (!key.ends_with('/')).then(|| (1, etag(b"x"))))));
    entries.sort();
    let start = after.map_or(0, |after| entries.iter().position(|(key, _)| *key > after).unwrap_or(entries.len()));
    let page = &entries[start..(start + limit).min(entries.len())];
    let truncated = start + page.len() < entries.len();
    let encoded = request.query("encoding-type") == Some("url");
    let name = |key: &str| if encoded { url_encode(key) } else { key.to_string() };
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>{BUCKET}</Name><Prefix>{}</Prefix><KeyCount>{}</KeyCount><IsTruncated>{truncated}</IsTruncated>",
        name(prefix),
        page.len()
    );
    if encoded {
        xml.push_str("<EncodingType>url</EncodingType>");
    }
    for (key, object) in page {
        match object {
            Some((size, tag)) => xml.push_str(&format!("<Contents><Key>{}</Key><LastModified>2026-01-02T03:04:05.000Z</LastModified><ETag>{tag}</ETag><Size>{size}</Size></Contents>", name(key))),
            None => xml.push_str(&format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", name(key))),
        }
    }
    if let Some((last, _)) = page.last().filter(|_| truncated) {
        xml.push_str(&format!("<NextContinuationToken>{}</NextContinuationToken>", hex::encode(last)));
    }
    xml.push_str("</ListBucketResult>");
    Reply::xml(xml)
}

/// `encoding-type=url` as S3 writes it: a space as `+`, other reserved bytes as `%XX`.
fn url_encode(key: &str) -> String {
    sigv4::encode(key, false).replace("%20", "+")
}
