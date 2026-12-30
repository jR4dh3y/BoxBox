//! OAuth 2.0 for a desktop app (RFC 8252). The system browser signs in and
//! Google sends its answer to a one-off listener on 127.0.0.1; PKCE (RFC
//! 7636, S256) binds the answer to this run, and a random single-use `state`
//! refuses an answer meant for another sign-in.

use std::io::{BufRead as _, BufReader, ErrorKind, Read, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context as _, Result};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::{agent, read_json, Client, Endpoints, Failure, Refused, Scope, SCOPES, SIGN_IN_AGAIN, UPLOAD_SCOPES};

/// How long the browser has to finish signing in.
pub(crate) const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// A token is refreshed this long before Google says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(50);
/// The most of a browser's request, its line and headers, that is read.
const MAX_REQUEST: u64 = 16 * 1024;
/// The longest one connection to the listener is read.
const CONNECTION_TIME: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub(crate) struct AccessToken {
    pub value: String,
    /// When it is no longer sent.
    pub expires: Instant,
    /// What it lets BoxBox do in Drive.
    pub scope: Scope,
}

impl AccessToken {
    fn new(value: String, expires_in: u64, scope: Scope) -> Self {
        let lifetime = Duration::from_secs(expires_in).saturating_sub(EXPIRY_MARGIN);
        Self { value, expires: Instant::now() + lifetime, scope }
    }

    /// A token the fakes accept for an hour.
    #[cfg(test)]
    pub(crate) fn test(value: &str, scope: Scope) -> Self {
        Self { value: value.into(), expires: Instant::now() + Duration::from_secs(3600), scope }
    }
}

/// What a sign-in asks Google for.
#[derive(Clone, Copy)]
pub(crate) enum Consent<'a> {
    /// To view and download, as when an account is added.
    Read,
    /// To add files too, for `account`, which is signed in already: Google
    /// offers that account and keeps what it granted before.
    Write { account: &'a str },
}

impl Consent<'_> {
    fn wants(self) -> Scope {
        match self {
            Self::Read => Scope::Read,
            Self::Write { .. } => Scope::Write,
        }
    }
}

/// The person did not allow what BoxBox asked for: they refused in the
/// browser, or left Drive's access unticked.
#[derive(Debug)]
pub(crate) struct Declined;

impl std::fmt::Display for Declined {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Access to Google Drive was not allowed in the browser.")
    }
}

impl std::error::Error for Declined {}

/// A finished sign-in: the refresh token for the keyring, a first access
/// token, and the account that signed in.
pub(crate) struct Grant {
    pub refresh_token: String,
    pub access: AccessToken,
    pub email: String,
}

/// A sign-in waiting for the browser.
pub(crate) struct Pending {
    listener: TcpListener,
    redirect_uri: String,
    state: String,
    verifier: String,
    /// What the grant must allow.
    wants: Scope,
    /// Google's consent page, for the system browser.
    pub url: String,
}

/// Listens on an ephemeral port and makes the consent page's address.
pub(crate) fn begin(endpoints: &Endpoints, client_id: &str, consent: Consent<'_>) -> Result<Pending> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("cannot listen on 127.0.0.1 for Google's answer")?;
    listener.set_nonblocking(true)?;
    let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let verifier = random_text(32)?;
    let state = random_text(16)?;
    let challenge = base64url(&Sha256::digest(verifier.as_bytes())[..]);
    let scopes = match consent {
        Consent::Read => SCOPES,
        Consent::Write { .. } => UPLOAD_SCOPES,
    };
    let mut url = url::Url::parse_with_params(
        &endpoints.authorize,
        [
            ("client_id", client_id),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", scopes),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
            // A refresh token, given again on every consent.
            ("access_type", "offline"),
            ("prompt", "consent"),
        ],
    )
    .context("the authorization endpoint is not a URL")?;
    if let Consent::Write { account } = consent {
        url.query_pairs_mut().append_pair("login_hint", account).append_pair("include_granted_scopes", "true");
    }
    Ok(Pending { listener, redirect_uri, state, verifier, wants: consent.wants(), url: url.into() })
}

impl Pending {
    /// Waits for the browser's answer, then trades its code for tokens.
    /// `cancel` and `timeout` end the wait; the listener closes either way.
    pub(crate) fn finish(self, endpoints: &Endpoints, client: &Client, cancel: &AtomicBool, timeout: Duration) -> Result<Grant> {
        let code = self.wait(cancel, timeout)?;
        drop(self.listener);
        exchange(endpoints, client, &code, &self.redirect_uri, &self.verifier, self.wants)
    }

    /// Any web page or local process can reach the listener, so only the
    /// answer carrying this sign-in's `state`, cancel or the timeout end the
    /// wait. Connections are taken one at a time and none outlasts the
    /// deadline, so a flood of them cannot either.
    fn wait(&self, cancel: &AtomicBool, timeout: Duration) -> Result<String> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Relaxed) {
                bail!("Cancelled");
            }
            if Instant::now() >= deadline {
                bail!("Signing in to Google was not finished in the browser within {} minutes.", timeout.as_secs().div_ceil(60));
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(code) = self.answer(stream, deadline)? {
                        return Ok(code);
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => std::thread::sleep(POLL),
                // A peer that gave up before it was accepted (Windows reports a reset).
                Err(error) if matches!(error.kind(), ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset) => {}
                Err(error) => return Err(error).context("cannot receive Google's answer"),
            }
        }
    }

    /// Reads one request from the browser and answers it with a page. `None`
    /// for anything that is not this sign-in's redirect: a favicon, a
    /// connection a browser opened ahead and never used, or a forged answer.
    fn answer(&self, mut stream: TcpStream, deadline: Instant) -> Result<Option<String>> {
        if stream.set_nonblocking(false).is_err() {
            return Ok(None);
        }
        let until = (Instant::now() + CONNECTION_TIME).min(deadline);
        let mut reader = BufReader::new(Until { stream: &stream, until }.take(MAX_REQUEST));
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return Ok(None);
        }
        // The headers are read too: closing with them unread resets the
        // connection, and the browser would show that instead of the page.
        let mut header = String::new();
        while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
            header.clear();
        }
        let Some(redirect) = Redirect::parse(&line) else {
            respond(&mut stream, 404, "Not found.");
            return Ok(None);
        };
        if redirect.state.as_deref() != Some(self.state.as_str()) {
            respond(&mut stream, 400, "This page belongs to another sign-in. Use the newest Google page BoxBox opened.");
            return Ok(None);
        }
        match redirect.outcome {
            Outcome::Code(code) => {
                respond(&mut stream, 200, "BoxBox is signed in to Google Drive. You can close this tab.");
                Ok(Some(code))
            }
            Outcome::Error(error) => {
                respond(&mut stream, 200, "Google Drive was not connected. You can close this tab.");
                match error.as_str() {
                    "access_denied" => Err(Declined.into()),
                    _ => bail!("Google refused the sign-in: {error}"),
                }
            }
        }
    }
}

/// A connection read until a fixed time, however slowly its peer sends:
/// a read timeout alone restarts with every byte.
struct Until<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl Read for Until<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buffer)
    }
}

/// What the browser brought back to the listener.
struct Redirect {
    state: Option<String>,
    outcome: Outcome,
}

enum Outcome {
    Code(String),
    Error(String),
}

impl Redirect {
    /// A request line such as `GET /?code=…&state=… HTTP/1.1`; `None` for
    /// anything else.
    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.split_whitespace();
        let target = parts.next().filter(|method| *method == "GET").and(parts.next())?;
        let (path, query) = target.split_once('?')?;
        if path != "/" {
            return None;
        }
        let (mut state, mut code, mut error) = (None, None, None);
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "state" => state = Some(value.into_owned()),
                "code" => code = Some(value.into_owned()),
                // From the address bar: only what an error code can hold is kept.
                "error" => error = Some(value.chars().filter(|letter| letter.is_ascii_alphanumeric() || *letter == '_').take(64).collect()),
                _ => {}
            }
        }
        let outcome = match (code, error) {
            (Some(code), None) if !code.is_empty() => Outcome::Code(code),
            (_, Some(error)) => Outcome::Error(error),
            _ => return None,
        };
        Some(Self { state, outcome })
    }
}

fn respond(stream: &mut TcpStream, status: u16, message: &str) {
    let page = format!("<!doctype html><meta charset=\"utf-8\"><title>BoxBox</title><p style=\"font-family:sans-serif\">{message}</p>");
    let _ = write!(stream, "HTTP/1.1 {status} BoxBox\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    id_token: Option<String>,
}

fn exchange(endpoints: &Endpoints, client: &Client, code: &str, redirect_uri: &str, verifier: &str, wants: Scope) -> Result<Grant> {
    let response = agent()
        .post(&endpoints.token)
        .send_form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", &client.id),
            ("client_secret", &client.secret),
            ("code_verifier", verifier),
        ])
        .map_err(token_failure)?;
    let tokens: Tokens = read_json(response)?;
    // The consent page lets the user leave Drive, or adding files, unticked.
    let scope = match Scope::granted(&tokens.scope) {
        Some(scope) if scope >= wants => scope,
        Some(_) => return Err(Declined.into()),
        None => anyhow::bail!("Google did not grant access to Drive. Sign in again and allow BoxBox to see your Google Drive files."),
    };
    let refresh_token = tokens.refresh_token.filter(|token| !token.is_empty()).context("Google sent no refresh token, so BoxBox cannot stay signed in.")?;
    let email = account_email(tokens.id_token.as_deref().context("Google did not say which account signed in")?)?;
    Ok(Grant { refresh_token, access: AccessToken::new(tokens.access_token, tokens.expires_in, scope), email })
}

/// A new access token from the refresh token.
pub(crate) fn refresh(endpoints: &Endpoints, client: &Client, refresh_token: &str) -> Result<AccessToken> {
    #[derive(Deserialize)]
    struct Refreshed {
        access_token: String,
        expires_in: u64,
        #[serde(default)]
        scope: String,
    }
    let response = agent()
        .post(&endpoints.token)
        .send_form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &client.id),
            ("client_secret", &client.secret),
        ])
        .map_err(token_failure)?;
    let refreshed: Refreshed = read_json(response)?;
    // Google names the token's scopes; without them it is taken as read-only.
    let scope = Scope::granted(&refreshed.scope).unwrap_or(Scope::Read);
    Ok(AccessToken::new(refreshed.access_token, refreshed.expires_in, scope))
}

/// Asks Google to forget the sign-in: the refresh token, and every access
/// token it gave, stop working.
pub(crate) fn revoke(endpoints: &Endpoints, token: &str) -> Result<()> {
    match agent().post(&endpoints.revoke).send_form(&[("token", token)]) {
        Ok(_) => Ok(()),
        // Already expired or revoked: there is nothing left to forget.
        Err(ureq::Error::Status(400, _)) => Ok(()),
        Err(error) => Err(super::failure(error)),
    }
}

/// The token endpoint's refusal. A grant or client it no longer accepts
/// means connecting again.
fn token_failure(error: ureq::Error) -> anyhow::Error {
    let ureq::Error::Status(status, response) = error else { return super::failure(error) };
    let failure = Failure::of(status, response);
    match failure.code.as_deref() {
        Some("invalid_grant") => {
            log::info!("Google refused the refresh token: {}", failure.message);
            Refused(SIGN_IN_AGAIN.into()).into()
        }
        Some("invalid_client" | "unauthorized_client") => {
            Refused(format!("Google does not accept the OAuth client ({}). Check its ID and secret, then sign in again.", failure.message)).into()
        }
        _ => anyhow!("Google refused the sign-in: {}", failure.message),
    }
}

/// The address in the ID token. It came straight from the token endpoint
/// over TLS, so its signature need not be checked (OpenID Connect Core
/// §3.1.3.7).
fn account_email(id_token: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Claims {
        email: String,
    }
    let payload = id_token.split('.').nth(1).context("Google sent an ID token BoxBox cannot read")?;
    let bytes = base64url_decode(payload).context("Google sent an ID token BoxBox cannot read")?;
    let claims: Claims = serde_json::from_slice(&bytes).context("Google's ID token names no account")?;
    let email = claims.email.trim();
    anyhow::ensure!(super::valid_email(email), "Google named the account by an address BoxBox cannot use");
    Ok(email.to_string())
}

/// `bytes` random bytes as URL-safe text: a PKCE verifier of 32 bytes is 43
/// characters, the least RFC 7636 allows.
fn random_text(bytes: usize) -> Result<String> {
    let mut random = vec![0; bytes];
    getrandom::fill(&mut random).map_err(|error| anyhow!("the system has no randomness to offer: {error}"))?;
    Ok(base64url(&random))
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with the URL-safe alphabet and no padding (RFC 4648 §5).
fn base64url(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits = chunk.iter().enumerate().fold(0u32, |bits, (index, &byte)| bits | u32::from(byte) << (16 - 8 * index));
        for index in 0..=chunk.len() {
            text.push(char::from(ALPHABET[(bits >> (18 - 6 * index) & 63) as usize]));
        }
    }
    text
}

fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut count) = (0u32, 0);
    for letter in text.trim_end_matches('=').bytes() {
        let value = ALPHABET.iter().position(|&known| known == letter)? as u32;
        bits = (bits << 6 | value) & 0xffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::google::fake::{FakeServer, Reply};

    const DRIVE_READONLY: &str = "https://www.googleapis.com/auth/drive.readonly";

    fn endpoints(server: &FakeServer) -> Endpoints {
        Endpoints::fake(&server.url)
    }

    fn client() -> Client {
        Client { id: "client.apps.googleusercontent.com".into(), secret: "not-so-secret".into() }
    }

    fn id_token(claims: &str) -> String {
        format!("{}.{}.signature", base64url(br#"{"alg":"RS256"}"#), base64url(claims.as_bytes()))
    }

    /// Google's token endpoint: a code trades for tokens naming ann@example.com.
    fn token_server(scope: &'static str) -> FakeServer {
        FakeServer::start(move |request| match request.form("grant_type").as_deref() {
            Some("authorization_code") if request.form("code").as_deref() == Some("the-code") => Reply::json(format!(
                r#"{{"access_token":"access-1","expires_in":3599,"refresh_token":"refresh-1","scope":"{scope}","token_type":"Bearer","id_token":"{}"}}"#,
                id_token(r#"{"email":"ann@example.com","email_verified":true}"#)
            )),
            Some("refresh_token") if request.form("refresh_token").as_deref() == Some("refresh-1") => Reply::json(r#"{"access_token":"access-2","expires_in":3599}"#),
            _ => Reply::status(400, r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#),
        })
    }

    fn query(url: &str, name: &str) -> String {
        let url = url::Url::parse(url).unwrap();
        url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned()).unwrap_or_else(|| panic!("{name} is not in {url}"))
    }

    /// What a browser does with the redirect: one request, then the page's status line.
    fn browse(redirect: &str, target: &str) -> String {
        let address = redirect.trim_start_matches("http://");
        let mut stream = TcpStream::connect(address).unwrap();
        write!(stream, "GET {target} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
        let mut page = String::new();
        stream.read_to_string(&mut page).unwrap();
        page.lines().next().unwrap_or_default().to_string()
    }

    fn sign_in(endpoints: Endpoints, cancel: Arc<AtomicBool>, timeout: Duration) -> (String, std::thread::JoinHandle<Result<Grant>>) {
        ask(endpoints, Consent::Read, cancel, timeout)
    }

    fn ask(endpoints: Endpoints, consent: Consent<'_>, cancel: Arc<AtomicBool>, timeout: Duration) -> (String, std::thread::JoinHandle<Result<Grant>>) {
        let pending = begin(&endpoints, &client().id, consent).unwrap();
        let url = pending.url.clone();
        let finished = std::thread::spawn(move || pending.finish(&endpoints, &client(), &cancel, timeout));
        (url, finished)
    }

    #[test]
    fn pkce_challenges_match_rfc_7636() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(base64url(&Sha256::digest(verifier.as_bytes())[..]), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        for (plain, encoded) in [("", ""), ("f", "Zg"), ("fo", "Zm8"), ("foo", "Zm9v"), ("foob", "Zm9vYg"), ("fooba", "Zm9vYmE"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64url(plain.as_bytes()), encoded);
            assert_eq!(base64url_decode(encoded).unwrap(), plain.as_bytes());
        }
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        assert!(base64url_decode("a+b/").is_none(), "only the URL-safe alphabet");
        assert_eq!(random_text(32).unwrap().len(), 43);
    }

    #[test]
    fn the_browsers_code_is_traded_with_its_verifier() {
        let google = token_server("openid https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/drive.readonly");
        let (url, finished) = sign_in(endpoints(&google), Arc::default(), Duration::from_secs(10));
        assert!(url.starts_with(&format!("{}/auth?", google.url)));
        for (name, value) in [("response_type", "code"), ("code_challenge_method", "S256"), ("access_type", "offline"), ("scope", SCOPES), ("client_id", client().id.as_str())] {
            assert_eq!(query(&url, name), value);
        }
        let redirect = query(&url, "redirect_uri");
        assert!(redirect.starts_with("http://127.0.0.1:"), "a loopback IPv4 listener: {redirect}");
        let state = query(&url, "state");
        // A connection opened ahead and left unused, and a favicon, are not the answer; the wait goes on.
        drop(TcpStream::connect(redirect.trim_start_matches("http://")).unwrap());
        assert!(browse(&redirect, "/favicon.ico").contains("404"));
        assert!(browse(&redirect, &format!("/?state={state}&code=the-code&scope=x")).contains("200"));
        let grant = finished.join().unwrap().unwrap();
        assert_eq!((grant.email.as_str(), grant.refresh_token.as_str(), grant.access.value.as_str()), ("ann@example.com", "refresh-1", "access-1"));
        assert!(grant.access.expires > Instant::now());
        google.with_requests(|requests| {
            let [exchange] = requests else { panic!("one exchange, got {}", requests.len()) };
            assert_eq!(exchange.form("redirect_uri"), Some(redirect.clone()));
            assert_eq!(exchange.form("client_secret").as_deref(), Some("not-so-secret"));
            let verifier = exchange.form("code_verifier").unwrap();
            assert_eq!(base64url(&Sha256::digest(verifier.as_bytes())[..]), query(&url, "code_challenge"), "the verifier answers the challenge");
        });
        // The listener is gone once the sign-in is done.
        assert!(TcpStream::connect(redirect.trim_start_matches("http://")).is_err());
    }

    /// A connection that sends `GET /` one byte at a time and never finishes
    /// its request, until the listener hangs up.
    fn trickle(redirect: &str) -> std::thread::JoinHandle<()> {
        let mut stream = TcpStream::connect(redirect.trim_start_matches("http://")).unwrap();
        std::thread::spawn(move || {
            for byte in b"GET /".iter().cycle() {
                if stream.write_all(&[*byte]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    }

    #[test]
    fn forged_answers_are_refused_and_the_real_one_still_signs_in() {
        let google = token_server(DRIVE_READONLY);
        let (url, finished) = sign_in(endpoints(&google), Arc::default(), Duration::from_secs(30));
        let (redirect, state) = (query(&url, "redirect_uri"), query(&url, "state"));
        assert!(browse(&redirect, "/?state=forged&code=the-code").contains("400"));
        assert!(browse(&redirect, "/?code=the-code").contains("400"), "no state at all");
        assert!(browse(&redirect, "/?state=forged&error=access_denied").contains("400"), "a forged refusal");
        // A peer that keeps sending holds the listener for one connection's time, no longer.
        let trickling = trickle(&redirect);
        let started = Instant::now();
        assert!(browse(&redirect, &format!("/?state={state}&code=the-code")).contains("200"));
        assert!(started.elapsed() < CONNECTION_TIME + Duration::from_secs(3), "{:?}", started.elapsed());
        let grant = finished.join().unwrap().unwrap();
        assert_eq!(grant.email, "ann@example.com");
        assert_eq!(google.lines(), ["POST /token"], "only the real code was traded");
        trickling.join().unwrap();
    }

    #[test]
    fn a_flood_of_forged_answers_cannot_outlast_the_timeout() {
        let google = token_server(DRIVE_READONLY);
        let timeout = Duration::from_millis(500);
        let (url, finished) = sign_in(endpoints(&google), Arc::default(), timeout);
        let address = query(&url, "redirect_uri").trim_start_matches("http://").to_string();
        let started = Instant::now();
        // Requests that stall and forged ones, faster than one connection's
        // time, so the listener always has another waiting.
        let stop = Arc::new(AtomicBool::new(false));
        let flood = std::thread::spawn({
            let stop = stop.clone();
            move || {
                let mut open = Vec::new();
                while !stop.load(Ordering::Relaxed) && open.len() < 100 {
                    let Ok(mut stalled) = TcpStream::connect(&address) else { return };
                    let _ = stalled.write_all(b"GET /?state=forged");
                    open.push(stalled);
                    let Ok(mut forged) = TcpStream::connect(&address) else { return };
                    let _ = write!(forged, "GET /?state=forged&code=the-code HTTP/1.1\r\n\r\n");
                    open.push(forged);
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        let error = finished.join().unwrap().err().expect("timed out");
        let elapsed = started.elapsed();
        stop.store(true, Ordering::Relaxed);
        flood.join().unwrap();
        assert!(error.to_string().contains("not finished"), "{error}");
        assert!(elapsed < timeout + CONNECTION_TIME / 2, "the wait ended {elapsed:?} after it began");
        assert!(google.lines().is_empty(), "no code was traded");
    }

    #[test]
    fn a_refusal_in_the_browser_ends_the_sign_in() {
        let google = token_server(DRIVE_READONLY);
        let (url, finished) = sign_in(endpoints(&google), Arc::default(), Duration::from_secs(10));
        let (redirect, state) = (query(&url, "redirect_uri"), query(&url, "state"));
        browse(&redirect, &format!("/?error=access_denied&state={state}"));
        let error = finished.join().unwrap().err().expect("denied");
        assert!(error.to_string().contains("not allowed"), "{error}");
        assert!(error.downcast_ref::<Declined>().is_some());
    }

    #[test]
    fn adding_files_asks_for_drive_for_the_account_signed_in() {
        let google = token_server("openid https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive");
        let (url, finished) = ask(endpoints(&google), Consent::Write { account: "ann@example.com" }, Arc::default(), Duration::from_secs(10));
        for (name, value) in [("scope", UPLOAD_SCOPES), ("login_hint", "ann@example.com"), ("include_granted_scopes", "true"), ("access_type", "offline")] {
            assert_eq!(query(&url, name), value);
        }
        browse(&query(&url, "redirect_uri"), &format!("/?state={}&code=the-code", query(&url, "state")));
        let grant = finished.join().unwrap().unwrap();
        assert_eq!((grant.access.scope, grant.email.as_str()), (Scope::Write, "ann@example.com"));
        // Read access alone asks for no write scope and names no account.
        let pending = begin(&endpoints(&google), &client().id, Consent::Read).unwrap();
        assert_eq!(query(&pending.url, "scope"), SCOPES);
        assert!(!pending.url.contains("login_hint") && !pending.url.contains("include_granted_scopes"));
    }

    #[test]
    fn a_grant_without_adding_files_is_a_refusal_and_read_access_is_still_a_grant() {
        // Google's page let the person untick adding files.
        let google = token_server("openid https://www.googleapis.com/auth/drive.readonly");
        let (url, finished) = ask(endpoints(&google), Consent::Write { account: "ann@example.com" }, Arc::default(), Duration::from_secs(10));
        browse(&query(&url, "redirect_uri"), &format!("/?state={}&code=the-code", query(&url, "state")));
        let error = finished.join().unwrap().err().expect("not allowed to add files");
        assert!(error.downcast_ref::<Declined>().is_some(), "{error}");
        // The same grant is what a sign-in to view files needs.
        let (url, finished) = sign_in(endpoints(&google), Arc::default(), Duration::from_secs(10));
        browse(&query(&url, "redirect_uri"), &format!("/?state={}&code=the-code", query(&url, "state")));
        assert_eq!(finished.join().unwrap().unwrap().access.scope, Scope::Read);
    }

    #[test]
    fn cancelling_or_waiting_too_long_ends_the_sign_in() {
        let google = token_server(DRIVE_READONLY);
        let cancel = Arc::new(AtomicBool::new(false));
        let (url, finished) = sign_in(endpoints(&google), cancel.clone(), Duration::from_secs(60));
        cancel.store(true, Ordering::Relaxed);
        let error = finished.join().unwrap().err().expect("cancelled");
        assert_eq!(error.to_string(), "Cancelled");
        assert!(TcpStream::connect(query(&url, "redirect_uri").trim_start_matches("http://")).is_err(), "the listener closed");

        let (_, finished) = sign_in(endpoints(&google), Arc::default(), Duration::from_millis(200));
        let error = finished.join().unwrap().err().expect("timed out");
        assert!(error.to_string().contains("not finished"), "{error}");
        assert!(google.lines().is_empty());
    }

    #[test]
    fn a_grant_without_drive_is_refused() {
        let google = token_server("openid https://www.googleapis.com/auth/userinfo.email");
        let (url, finished) = sign_in(endpoints(&google), Arc::default(), Duration::from_secs(10));
        browse(&query(&url, "redirect_uri"), &format!("/?state={}&code=the-code", query(&url, "state")));
        let error = finished.join().unwrap().err().expect("no Drive scope");
        assert!(error.to_string().contains("did not grant access to Drive"), "{error}");
        // drive.file reaches only BoxBox's own files, which is no way to browse Drive.
        let google = token_server("openid https://www.googleapis.com/auth/drive.file");
        let (url, finished) = ask(endpoints(&google), Consent::Write { account: "ann@example.com" }, Arc::default(), Duration::from_secs(10));
        browse(&query(&url, "redirect_uri"), &format!("/?state={}&code=the-code", query(&url, "state")));
        assert!(finished.join().unwrap().err().expect("no Drive scope").to_string().contains("did not grant access to Drive"));
    }

    #[test]
    fn refresh_renews_and_a_revoked_grant_asks_to_connect_again() {
        let google = token_server(DRIVE_READONLY);
        let access = refresh(&endpoints(&google), &client(), "refresh-1").unwrap();
        assert_eq!((access.value.as_str(), access.scope), ("access-2", Scope::Read), "a renewal that names no scope is read-only");
        let writes = FakeServer::start(|_| Reply::json(r#"{"access_token":"access-3","expires_in":3599,"scope":"https://www.googleapis.com/auth/drive openid"}"#));
        assert_eq!(refresh(&endpoints(&writes), &client(), "refresh-1").unwrap().scope, Scope::Write);
        let error = refresh(&endpoints(&google), &client(), "revoked").unwrap_err();
        assert_eq!(error.downcast_ref::<Refused>().map(|refused| refused.0.as_str()), Some(SIGN_IN_AGAIN), "{error}");
    }

    #[test]
    fn revoking_sends_the_token_to_google() {
        let google = FakeServer::start(|request| match request.form("token").as_deref() {
            Some("refresh-1") => Reply::json("{}"),
            _ => Reply::status(400, r#"{"error":"invalid_token"}"#),
        });
        revoke(&endpoints(&google), "refresh-1").unwrap();
        revoke(&endpoints(&google), "already-gone").unwrap();
        assert_eq!(google.lines(), ["POST /revoke", "POST /revoke"]);
    }

    #[test]
    fn the_account_comes_from_the_id_token() {
        assert_eq!(account_email(&id_token(r#"{"email":" bo@example.org "}"#)).unwrap(), "bo@example.org");
        assert!(account_email(&id_token(r#"{"email":"bo@\nexample.org"}"#)).is_err());
        assert!(account_email(&id_token(r#"{"sub":"1"}"#)).is_err());
        assert!(account_email("not-a-token").is_err());
    }
}
