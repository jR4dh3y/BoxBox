//! Minimal HTTP/1.1 + HTTPS client on Linux using `TcpStream` and `dlopen("libssl.so.3")`.
//! Avoids linking `ureq` + `rustls` + `ring` + `webpki-roots` (~930 KiB) while adding zero
//! `DT_NEEDED` dependencies and using the system OpenSSL trust store.

use std::ffi::{c_char, c_int, c_long, c_void, CString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd as _;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Clone, Copy)]
pub(super) struct Agent {
    connect_timeout: Option<Duration>,
    io_timeout: Option<Duration>,
}

impl Agent {
    pub(super) fn with_connect_timeout(timeout: Duration) -> Self {
        Self { connect_timeout: Some(timeout), io_timeout: None }
    }

    pub(super) fn with_timeout(timeout: Duration) -> Self {
        Self { connect_timeout: Some(timeout), io_timeout: Some(timeout) }
    }

    pub(super) fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Response, HttpError> {
        let mut current_url = url.to_owned();
        for _ in 0..=5 {
            let parsed = parse_url(&current_url).map_err(HttpError::Transport)?;
            let mut stream = connect(&parsed, self.connect_timeout, self.io_timeout)?;
            write_request(&mut stream, method, &parsed, headers, body)
                .map_err(|e| HttpError::Transport(e.to_string()))?;
            let mut reader = BufReader::new(stream);
            let (status, resp_headers) = read_response_head(&mut reader)
                .map_err(|e| HttpError::Transport(e.to_string()))?;

            if matches!(status, 301 | 302 | 303 | 307 | 308) && matches!(method, "GET" | "HEAD") {
                if let Some(loc) = header_value(&resp_headers, "location") {
                    current_url = resolve_redirect(&parsed, loc);
                    continue;
                }
            }

            let body_reader = build_body_reader(reader, method, status, &resp_headers);
            let response = Response { reader: body_reader };
            return if (200..300).contains(&status) {
                Ok(response)
            } else {
                Err(HttpError::Status(status, response))
            };
        }
        Err(HttpError::Transport("too many redirects".into()))
    }
}

pub(super) struct Response {
    reader: Box<dyn Read + Send>,
}

impl Response {
    pub(super) fn into_reader(self) -> Box<dyn Read + Send> {
        self.reader
    }
}

pub(super) enum HttpError {
    Status(u16, Response),
    Transport(String),
}

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    target: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("unsupported URL scheme".into());
    };
    let (authority, target) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let default_port = if https { 443 } else { 80 };
    let (host, port) = if let Some(bracket_end) = authority.strip_prefix('[').and_then(|s| s.find(']')) {
        let host = &authority[1..1 + bracket_end];
        let after = &authority[2 + bracket_end..];
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| "invalid port".to_string())?,
            None => default_port,
        };
        (host.to_owned(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| "invalid port".to_string())?;
        (h.to_owned(), port)
    } else {
        (authority.to_owned(), default_port)
    };
    if host.is_empty() {
        return Err("missing host".into());
    }
    Ok(ParsedUrl { https, host, port, target: target.to_owned() })
}

fn resolve_redirect(base: &ParsedUrl, location: &str) -> String {
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_owned();
    }
    let scheme = if base.https { "https" } else { "http" };
    let default_port = if base.https { 443 } else { 80 };
    let host_part = if base.host.contains(':') { format!("[{}]", base.host) } else { base.host.clone() };
    let port_part = if base.port == default_port { String::new() } else { format!(":{}", base.port) };
    if location.starts_with('/') {
        format!("{scheme}://{host_part}{port_part}{location}")
    } else {
        format!("{scheme}://{host_part}{port_part}/{location}")
    }
}

enum Transport {
    Plain(TcpStream),
    Tls(TlsStream),
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

fn connect(
    parsed: &ParsedUrl,
    connect_timeout: Option<Duration>,
    io_timeout: Option<Duration>,
) -> Result<Transport, HttpError> {
    let addrs: Vec<_> = (parsed.host.as_str(), parsed.port)
        .to_socket_addrs()
        .map_err(|e| HttpError::Transport(e.to_string()))?
        .collect();
    if addrs.is_empty() {
        return Err(HttpError::Transport("host resolution returned no addresses".into()));
    }
    let mut last_err = None;
    let mut connected = None;
    for addr in addrs {
        let res = match connect_timeout {
            Some(t) => TcpStream::connect_timeout(&addr, t),
            None => TcpStream::connect(addr),
        };
        match res {
            Ok(stream) => {
                connected = Some(stream);
                break;
            }
            Err(err) => last_err = Some(err),
        }
    }
    let stream = connected.ok_or_else(|| {
        HttpError::Transport(last_err.map_or_else(|| "connect failed".into(), |e| e.to_string()))
    })?;
    let _ = stream.set_read_timeout(io_timeout);
    let _ = stream.set_write_timeout(io_timeout);
    let _ = stream.set_nodelay(true);
    if parsed.https {
        TlsStream::connect(stream, &parsed.host)
            .map(Transport::Tls)
            .map_err(HttpError::Transport)
    } else {
        Ok(Transport::Plain(stream))
    }
}

fn write_request(
    stream: &mut Transport,
    method: &str,
    parsed: &ParsedUrl,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> io::Result<()> {
    let mut head = String::with_capacity(256);
    let default_port = if parsed.https { 443 } else { 80 };
    let host_hdr = if parsed.host.contains(':') {
        format!("[{}]", parsed.host)
    } else {
        parsed.host.clone()
    };
    use std::fmt::Write as _;
    let _ = write!(head, "{method} {} HTTP/1.1\r\n", parsed.target);
    if parsed.port == default_port {
        let _ = write!(head, "Host: {host_hdr}\r\n");
    } else {
        let _ = write!(head, "Host: {host_hdr}:{}\r\n", parsed.port);
    }
    head.push_str("Accept-Encoding: gzip\r\nConnection: close\r\n");
    for &(name, value) in headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    if let Some(bytes) = body {
        let _ = write!(head, "Content-Length: {}\r\n", bytes.len());
    } else if matches!(method, "POST" | "PUT" | "PATCH") {
        head.push_str("Content-Length: 0\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if let Some(bytes) = body {
        if !bytes.is_empty() {
            stream.write_all(bytes)?;
        }
    }
    stream.flush()
}

fn read_response_head(reader: &mut BufReader<Transport>) -> io::Result<(u16, Vec<(String, String)>)> {
    let mut status_line = String::new();
    let n = reader.read_line(&mut status_line)?;
    if n == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "empty HTTP response"));
    }
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid HTTP status line"))?;

    let mut headers = Vec::new();
    let mut line = String::new();
    for _ in 0..256 {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    Ok((status, headers))
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn build_body_reader(
    reader: BufReader<Transport>,
    method: &str,
    status: u16,
    headers: &[(String, String)],
) -> Box<dyn Read + Send> {
    if method == "HEAD" || matches!(status, 100..=199 | 204 | 304) {
        return Box::new(io::empty());
    }
    let chunked = header_value(headers, "transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let base: Box<dyn Read + Send> = if chunked {
        Box::new(ChunkedReader { inner: reader, remaining: 0, done: false })
    } else if let Some(len) = header_value(headers, "content-length").and_then(|v| v.parse::<u64>().ok()) {
        Box::new(ExactLenReader { inner: reader, remaining: len })
    } else {
        Box::new(reader)
    };
    let gzip = header_value(headers, "content-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("gzip"));
    if gzip {
        Box::new(flate2::read::GzDecoder::new(base))
    } else {
        base
    }
}

struct ExactLenReader<R: Read> {
    inner: R,
    remaining: u64,
}

impl<R: Read> Read for ExactLenReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buf.is_empty() {
            return Ok(0);
        }
        let max = (buf.len() as u64).min(self.remaining) as usize;
        let n = self.inner.read(&mut buf[..max])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "response ended before Content-Length bytes were received",
            ));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

struct ChunkedReader<R: BufRead> {
    inner: R,
    remaining: usize,
    done: bool,
}

impl<R: BufRead> Read for ChunkedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        while self.remaining == 0 {
            let mut line = String::new();
            let n = self.inner.read_line(&mut line)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "chunked response ended before terminating chunk",
                ));
            }
            let size_hex = line.trim().split(';').next().unwrap_or("").trim();
            if size_hex.is_empty() {
                continue;
            }
            let size = usize::from_str_radix(size_hex, 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk size"))?;
            if size == 0 {
                self.done = true;
                return Ok(0);
            }
            self.remaining = size;
        }
        let to_read = buf.len().min(self.remaining);
        let n = self.inner.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated chunk"));
        }
        self.remaining -= n;
        if self.remaining == 0 {
            let mut crlf = [0u8; 2];
            let _ = self.inner.read_exact(&mut crlf);
        }
        Ok(n)
    }
}

// --- OpenSSL 3.x/4.x runtime dlopen TLS bindings ---

const SSL_VERIFY_PEER: c_int = 1;
const SSL_CTRL_SET_TLSEXT_HOSTNAME: c_int = 55;
const SSL_ERROR_ZERO_RETURN: c_int = 6;

struct OpenSsl {
    ctx: *mut c_void,
    ssl_new: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    ssl_free: unsafe extern "C" fn(*mut c_void),
    ssl_set_fd: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    ssl_ctrl: unsafe extern "C" fn(*mut c_void, c_int, c_long, *mut c_void) -> c_long,
    ssl_set1_host: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    ssl_connect: unsafe extern "C" fn(*mut c_void) -> c_int,
    ssl_read: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int,
    ssl_write: unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int,
    ssl_shutdown: unsafe extern "C" fn(*mut c_void) -> c_int,
    ssl_get_error: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
}

// SAFETY: OpenSSL 3.x+ SSL_CTX is thread-safe once configured; function pointers are immutable.
unsafe impl Send for OpenSsl {}
unsafe impl Sync for OpenSsl {}

static OPENSSL: OnceLock<Result<OpenSsl, String>> = OnceLock::new();

fn openssl() -> Result<&'static OpenSsl, String> {
    OPENSSL
        .get_or_init(load_openssl)
        .as_ref()
        .map_err(Clone::clone)
}

fn load_openssl() -> Result<OpenSsl, String> {
    let mut handle = std::ptr::null_mut();
    for candidate in [b"libssl.so.3\0".as_slice(), b"libssl.so.4\0", b"libssl.so\0"] {
        // SAFETY: candidate is NUL-terminated.
        handle = unsafe { libc::dlopen(candidate.as_ptr().cast(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if !handle.is_null() {
            break;
        }
    }
    if handle.is_null() {
        return Err("libssl.so.3 is not available on this system".into());
    }
    macro_rules! sym {
        ($name:literal, $ty:ty) => {{
            let ptr = unsafe { libc::dlsym(handle, concat!($name, "\0").as_ptr().cast()) };
            if ptr.is_null() {
                return Err(format!("missing OpenSSL symbol {}", $name));
            }
            unsafe { std::mem::transmute::<*mut c_void, $ty>(ptr) }
        }};
    }
    let tls_client_method = sym!("TLS_client_method", unsafe extern "C" fn() -> *const c_void);
    let ssl_ctx_new = sym!("SSL_CTX_new", unsafe extern "C" fn(*const c_void) -> *mut c_void);
    let ssl_ctx_default_verify = sym!("SSL_CTX_set_default_verify_paths", unsafe extern "C" fn(*mut c_void) -> c_int);
    let ssl_ctx_set_verify = sym!("SSL_CTX_set_verify", unsafe extern "C" fn(*mut c_void, c_int, *const c_void));

    let ctx = unsafe { ssl_ctx_new(tls_client_method()) };
    if ctx.is_null() {
        return Err("SSL_CTX_new failed".into());
    }
    unsafe {
        let _ = ssl_ctx_default_verify(ctx);
        ssl_ctx_set_verify(ctx, SSL_VERIFY_PEER, std::ptr::null());
    }

    Ok(OpenSsl {
        ctx,
        ssl_new: sym!("SSL_new", unsafe extern "C" fn(*mut c_void) -> *mut c_void),
        ssl_free: sym!("SSL_free", unsafe extern "C" fn(*mut c_void)),
        ssl_set_fd: sym!("SSL_set_fd", unsafe extern "C" fn(*mut c_void, c_int) -> c_int),
        ssl_ctrl: sym!("SSL_ctrl", unsafe extern "C" fn(*mut c_void, c_int, c_long, *mut c_void) -> c_long),
        ssl_set1_host: sym!("SSL_set1_host", unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int),
        ssl_connect: sym!("SSL_connect", unsafe extern "C" fn(*mut c_void) -> c_int),
        ssl_read: sym!("SSL_read", unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int),
        ssl_write: sym!("SSL_write", unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int),
        ssl_shutdown: sym!("SSL_shutdown", unsafe extern "C" fn(*mut c_void) -> c_int),
        ssl_get_error: sym!("SSL_get_error", unsafe extern "C" fn(*const c_void, c_int) -> c_int),
    })
}

struct TlsStream {
    ssl: *mut c_void,
    _tcp: TcpStream,
    api: &'static OpenSsl,
}

// SAFETY: `TlsStream` owns both `*mut SSL` and the underlying `TcpStream` exclusively.
unsafe impl Send for TlsStream {}

impl TlsStream {
    fn connect(tcp: TcpStream, host: &str) -> Result<Self, String> {
        let api = openssl()?;
        let ssl = unsafe { (api.ssl_new)(api.ctx) };
        if ssl.is_null() {
            return Err("SSL_new failed".into());
        }
        let guard = Self { ssl, _tcp: tcp, api };
        let c_host = CString::new(host).map_err(|_| "invalid hostname".to_string())?;
        unsafe {
            if (api.ssl_set_fd)(guard.ssl, guard._tcp.as_raw_fd()) != 1 {
                return Err("SSL_set_fd failed".into());
            }
            // Set SNI (ignored for IP literals) and enable hostname verification.
            let _ = (api.ssl_ctrl)(
                guard.ssl,
                SSL_CTRL_SET_TLSEXT_HOSTNAME,
                0,
                c_host.as_ptr().cast_mut().cast(),
            );
            if (api.ssl_set1_host)(guard.ssl, c_host.as_ptr()) != 1 {
                return Err("SSL_set1_host failed".into());
            }
            if (api.ssl_connect)(guard.ssl) != 1 {
                return Err("TLS handshake failed".into());
            }
        }
        Ok(guard)
    }
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(c_int::MAX as usize) as c_int;
        let rc = unsafe { (self.api.ssl_read)(self.ssl, buf.as_mut_ptr().cast(), len) };
        if rc > 0 {
            return Ok(rc as usize);
        }
        let err = unsafe { (self.api.ssl_get_error)(self.ssl, rc) };
        if rc == 0 || err == SSL_ERROR_ZERO_RETURN {
            Ok(0)
        } else {
            Err(io::Error::other(format!("TLS read error ({err})")))
        }
    }
}

impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(c_int::MAX as usize) as c_int;
        let rc = unsafe { (self.api.ssl_write)(self.ssl, buf.as_ptr().cast(), len) };
        if rc > 0 {
            Ok(rc as usize)
        } else {
            let err = unsafe { (self.api.ssl_get_error)(self.ssl, rc) };
            Err(io::Error::other(format!("TLS write error ({err})")))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self._tcp.flush()
    }
}

impl Drop for TlsStream {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.ssl_shutdown)(self.ssl);
            (self.api.ssl_free)(self.ssl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn parses_http_https_and_ipv6_urls() {
        let a = parse_url("https://files.example.com/api/v1/list?x=1").unwrap();
        assert!(a.https);
        assert_eq!(a.host, "files.example.com");
        assert_eq!(a.port, 443);
        assert_eq!(a.target, "/api/v1/list?x=1");

        let b = parse_url("http://[::1]:8080/health").unwrap();
        assert!(!b.https);
        assert_eq!(b.host, "::1");
        assert_eq!(b.port, 8080);
        assert_eq!(b.target, "/health");
    }

    #[test]
    fn decodes_chunked_and_gzip_loopback_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = stream.read(&mut req);
            let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            encoder.write_all(b"{\"ok\":true}").unwrap();
            let gz = encoder.finish().unwrap();
            let header = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Content-Encoding: gzip\r\n",
                "Connection: close\r\n\r\n"
            );
            stream.write_all(header.as_bytes()).unwrap();
            let mid = gz.len() / 2;
            write!(stream, "{:x}\r\n", mid).unwrap();
            stream.write_all(&gz[..mid]).unwrap();
            stream.write_all(b"\r\n").unwrap();
            write!(stream, "{:x}\r\n", gz.len() - mid).unwrap();
            stream.write_all(&gz[mid..]).unwrap();
            stream.write_all(b"\r\n0\r\n\r\n").unwrap();
        });

        let client = Agent::with_timeout(Duration::from_secs(5));
        let url = format!("http://{addr}/api/test");
        let resp = match client.send("GET", &url, &[], None) {
            Ok(resp) => resp,
            Err(HttpError::Status(code, _)) => panic!("unexpected HTTP {code}"),
            Err(HttpError::Transport(err)) => panic!("unexpected transport error: {err}"),
        };
        let mut body = String::new();
        resp.into_reader().read_to_string(&mut body).unwrap();
        assert_eq!(body, "{\"ok\":true}");
        server.join().unwrap();
    }

    #[test]
    fn loads_system_openssl_for_tls() {
        assert!(openssl().is_ok(), "expected system libssl.so to load via dlopen");
    }
}
