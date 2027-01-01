//! A loopback HTTP server for tests that stands in for Google: it records
//! every request and answers each with the handler's reply.

use std::io::{BufRead as _, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

pub(crate) struct Request {
    pub method: String,
    /// The path with its query, as sent.
    pub target: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The server stopped reading the body here and hung up without answering.
    pub cut: bool,
}

impl Request {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or_default()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    /// A query parameter, decoded.
    pub fn query(&self, name: &str) -> Option<String> {
        let query = self.target.split_once('?')?.1;
        url::form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
    }

    /// A field of a form body, decoded.
    pub fn form(&self, name: &str) -> Option<String> {
        url::form_urlencoded::parse(&self.body).find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
    }
}

pub(crate) struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    pub delivery: Delivery,
}

/// How the body goes out.
#[derive(Clone, Copy)]
pub(crate) enum Delivery {
    Whole,
    /// Promises the whole body, sends this many bytes, then hangs up.
    Cut(usize),
    /// 64 KB at a time with a pause between, as a slow network sends it.
    Trickle,
    /// Hangs up without a word, as a server that died or a dropped network does.
    Nothing,
}

impl Reply {
    pub fn json(body: impl Into<String>) -> Self {
        Self::status(200, body)
    }

    pub fn status(status: u16, body: impl Into<String>) -> Self {
        Self { status, content_type: "application/json", headers: Vec::new(), body: body.into().into_bytes(), delivery: Delivery::Whole }
    }

    pub fn bytes(content_type: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self { status: 200, content_type, headers: Vec::new(), body: body.into(), delivery: Delivery::Whole }
    }

    pub fn delivered(self, delivery: Delivery) -> Self {
        Self { delivery, ..self }
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn nothing() -> Self {
        Self::status(500, "").delivered(Delivery::Nothing)
    }
}

/// Stops reading a request's body after this many bytes, then hangs up.
type Cutter = dyn Fn(&Request) -> Option<usize> + Send;

pub(crate) struct FakeServer {
    pub url: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl FakeServer {
    pub fn start(handler: impl Fn(&Request) -> Reply + Send + 'static) -> Self {
        Self::start_cutting(|_| None, handler)
    }

    /// As `start`, but `cut` sees each request before its body and may stop
    /// reading it part way, as a dropped network does. The handler then sees
    /// what arrived, with `cut` set, and the connection closes unanswered.
    pub fn start_cutting(cut: impl Fn(&Request) -> Option<usize> + Send + 'static, handler: impl Fn(&Request) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let cut: Box<Cutter> = Box::new(cut);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                answer(stream, &*cut, &handler, &log);
            }
        });
        Self { url, requests }
    }

    /// The same on a Unix socket at `socket`, answering each connection on
    /// a thread of its own, as a server that takes calls at once does.
    #[cfg(unix)]
    pub fn start_unix(socket: &std::path::Path, handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        let (handler, requests) = (Arc::new(handler), Arc::new(Mutex::new(Vec::new())));
        let log = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let (handler, log) = (handler.clone(), log.clone());
                std::thread::spawn(move || answer(stream, &|_| None, &*handler, &log));
            }
        });
        Self { url: format!("unix://{}", socket.display()), requests }
    }

    /// Every request so far, oldest first, as `METHOD target`.
    pub fn lines(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|request| format!("{} {}", request.method, request.target)).collect()
    }

    /// Runs `check` on the requests so far.
    pub fn with_requests<T>(&self, check: impl FnOnce(&[Request]) -> T) -> T {
        check(&self.requests.lock().unwrap())
    }
}

/// Reads one request from `stream` and sends the handler's reply.
fn answer(mut stream: impl Read + Write, cut: &Cutter, handler: &dyn Fn(&Request) -> Reply, log: &Mutex<Vec<Request>>) {
    let Some(request) = read(&mut stream, cut) else { return };
    let reply = handler(&request);
    let hang_up = request.cut || matches!(reply.delivery, Delivery::Nothing);
    log.lock().unwrap().push(request);
    if hang_up {
        // Unread bytes make the close a reset, as a dropped network does.
        drop(stream);
        return;
    }
    let extra: String = reply.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let head = format!(
        "HTTP/1.1 {} Fake\r\nContent-Type: {}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        reply.status,
        reply.content_type,
        reply.body.len()
    );
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let _ = match reply.delivery {
        Delivery::Whole => stream.write_all(&reply.body),
        Delivery::Cut(sent) => stream.write_all(&reply.body[..sent.min(reply.body.len())]),
        Delivery::Trickle => reply.body.chunks(64 << 10).try_for_each(|chunk| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            stream.write_all(chunk)
        }),
        Delivery::Nothing => Ok(()),
    };
}

fn read(stream: impl Read, cut: &Cutter) -> Option<Request> {
    let mut reader = BufReader::new(stream);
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
    let length: usize = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
    let mut request = Request { method, target, headers, body: Vec::new(), cut: false };
    let wanted = match cut(&request) {
        Some(stop) if stop < length => {
            request.cut = true;
            stop
        }
        _ => length,
    };
    let mut body = vec![0; wanted];
    reader.read_exact(&mut body).ok()?;
    request.body = body;
    Some(request)
}
