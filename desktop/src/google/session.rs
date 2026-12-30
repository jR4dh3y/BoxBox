//! One Google account's sign-in, kept in memory and shared by every `Api`
//! made for the account. The access token is renewed from the refresh token
//! when it expires, and once more when Google refuses it. Once Google refuses
//! the sign-in, or the account is disconnected, nothing more is sent.
//!
//! Each sign-in has its own generation, so a request begun under an older
//! one cannot refuse a newer one or store a token for it. No wait on Google
//! holds the lock that ends or replaces a sign-in.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use anyhow::Result;

use super::oauth::{self, AccessToken};
use super::{failure, Client, Disconnected, Endpoints, Refused, Scope, SIGN_IN_AGAIN};

/// What a sign-in leaves to send with.
pub(crate) struct Credentials {
    pub client: Client,
    pub refresh_token: String,
    /// The token a sign-in just gave, if any.
    pub access: Option<AccessToken>,
}

/// Which sign-in a token, a renewal or a refusal is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Generation(u64);

enum State {
    SignedIn(Generation, Credentials),
    /// None was given yet, or Google refused the last; the reason says which.
    SignedOut(String),
    /// Disconnected on this computer.
    Ended,
}

/// An access token to send, and the sign-in it belongs to.
#[derive(PartialEq, Eq)]
struct Bearer {
    generation: Generation,
    value: String,
}

/// What a request needs before it is sent.
enum Next {
    Send(Bearer),
    Renew { generation: Generation, client: Client, refresh_token: String },
}

pub(crate) struct Session {
    endpoints: Endpoints,
    /// Locked only briefly, never across a request to Google.
    state: Mutex<State>,
    /// Held by the one thread renewing the access token. Requests that need
    /// a token wait on it, then take the token it got.
    renewing: Mutex<()>,
    sign_ins: AtomicU64,
    /// Told each time Google stops accepting the sign-in, on the thread that heard it.
    refused: Box<dyn Fn() + Send + Sync>,
}

impl Session {
    /// A session with no sign-in yet: `sign_in` gives it one.
    pub(crate) fn new(endpoints: Endpoints, refused: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            endpoints,
            state: Mutex::new(State::SignedOut(SIGN_IN_AGAIN.into())),
            renewing: Mutex::new(()),
            sign_ins: AtomicU64::new(0),
            refused: Box::new(refused),
        }
    }

    pub(crate) fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    /// Sends with these credentials from now on, from every `Api` that holds
    /// this session. A disconnected session stays disconnected.
    pub(crate) fn sign_in(&self, credentials: Credentials) {
        let mut state = self.state();
        if !matches!(*state, State::Ended) {
            let generation = Generation(self.sign_ins.fetch_add(1, Ordering::Relaxed) + 1);
            *state = State::SignedIn(generation, credentials);
        }
    }

    /// Why nothing is sent, once Google has refused the sign-in.
    pub(crate) fn refusal(&self) -> Option<String> {
        match &*self.state() {
            State::SignedOut(reason) => Some(reason.clone()),
            State::SignedIn(..) | State::Ended => None,
        }
    }

    /// What the current sign-in lets BoxBox do, once Google has given it a token.
    pub(crate) fn scope(&self) -> Option<Scope> {
        match &*self.state() {
            State::SignedIn(_, credentials) => credentials.access.as_ref().map(|access| access.scope),
            State::SignedOut(_) | State::Ended => None,
        }
    }

    /// The OAuth client the current sign-in was made with, to ask the same
    /// account for more.
    pub(crate) fn client(&self) -> Option<Client> {
        match &*self.state() {
            State::SignedIn(_, credentials) => Some(credentials.client.clone()),
            State::SignedOut(_) | State::Ended => None,
        }
    }

    /// Why nothing more can be sent: Google refused the sign-in, or the
    /// account was disconnected. A download in flight checks it between
    /// chunks; a sign-in made since it began lets it go on.
    pub(crate) fn stopped(&self) -> Option<Box<dyn std::error::Error + Send + Sync>> {
        match &*self.state() {
            State::SignedIn(..) => None,
            State::SignedOut(reason) => Some(Box::new(Refused(reason.clone()))),
            State::Ended => Some(Box::new(Disconnected)),
        }
    }

    /// Drops the tokens, so every `Api` holding this session refuses without
    /// a request. Returns the sign-in it held: its refresh token is for
    /// Google to revoke.
    pub(crate) fn end(&self) -> Option<Credentials> {
        match std::mem::replace(&mut *self.state(), State::Ended) {
            State::SignedIn(_, credentials) => Some(credentials),
            State::SignedOut(_) | State::Ended => None,
        }
    }

    /// Sends the request `build` makes with a current access token. A 401
    /// renews the token and sends it once more; a second 401 means the
    /// sign-in the request began with no longer works.
    pub(crate) fn send(&self, build: impl Fn() -> ureq::Request) -> Result<ureq::Response> {
        self.send_with(build, None)
    }

    /// As `send`, with `body`.
    pub(crate) fn send_bytes(&self, build: impl Fn() -> ureq::Request, body: &[u8]) -> Result<ureq::Response> {
        self.send_with(build, Some(body))
    }

    fn send_with(&self, build: impl Fn() -> ureq::Request, body: Option<&[u8]>) -> Result<ureq::Response> {
        // `None` when Google refused the token.
        let go = |token: &str| {
            let request = build().set("Authorization", &format!("Bearer {token}"));
            let sent = match body {
                Some(body) => request.send_bytes(body),
                None => request.call(),
            };
            match sent {
                Err(ureq::Error::Status(401, _)) => None,
                result => Some(result.map_err(failure)),
            }
        };
        let held = self.token(None)?;
        if let Some(result) = go(&held.value) {
            return result;
        }
        let renewed = self.token(Some(&held))?;
        go(&renewed.value).unwrap_or_else(|| {
            // A sign-in made since this request began stays.
            self.refuse(&mut self.state(), held.generation, SIGN_IN_AGAIN.into());
            Err(Refused(SIGN_IN_AGAIN.into()).into())
        })
    }

    /// A token to send: the one held, unless it expired or is `stale`, the
    /// one Google just refused. One thread renews it at a time; the others
    /// wait for its token rather than ask Google again.
    fn token(&self, stale: Option<&Bearer>) -> Result<Bearer> {
        loop {
            if let Next::Send(held) = self.next(stale)? {
                return Ok(held);
            }
            let _renewing = self.renewing.lock().unwrap_or_else(PoisonError::into_inner);
            let (generation, client, refresh_token) = match self.next(stale)? {
                // Renewed while this one waited.
                Next::Send(held) => return Ok(held),
                Next::Renew { generation, client, refresh_token } => (generation, client, refresh_token),
            };
            let renewed = oauth::refresh(&self.endpoints, &client, &refresh_token);
            let mut state = self.state();
            // Disconnected, refused or signed in again while Google answered:
            // the answer is for a sign-in that is gone.
            let State::SignedIn(current, credentials) = &mut *state else { continue };
            if *current != generation {
                continue;
            }
            return match renewed {
                Ok(fresh) => {
                    let value = fresh.value.clone();
                    credentials.access = Some(fresh);
                    Ok(Bearer { generation, value })
                }
                Err(error) => {
                    if let Some(Refused(reason)) = error.downcast_ref::<Refused>() {
                        self.refuse(&mut state, generation, reason.clone());
                    }
                    Err(error)
                }
            };
        }
    }

    fn next(&self, stale: Option<&Bearer>) -> Result<Next> {
        match &*self.state() {
            State::SignedIn(generation, credentials) => {
                let held = credentials.access.as_ref().filter(|held| held.expires > Instant::now()).map(|held| Bearer { generation: *generation, value: held.value.clone() });
                Ok(match held.filter(|held| Some(held) != stale) {
                    Some(held) => Next::Send(held),
                    None => Next::Renew { generation: *generation, client: credentials.client.clone(), refresh_token: credentials.refresh_token.clone() },
                })
            }
            State::SignedOut(reason) => Err(Refused(reason.clone()).into()),
            State::Ended => Err(Disconnected.into()),
        }
    }

    /// Google stopped accepting the sign-in `generation` names: unless
    /// another replaced it, it is dropped, and whoever watches hears of it once.
    fn refuse(&self, state: &mut State, generation: Generation, reason: String) {
        if matches!(state, State::SignedIn(current, _) if *current == generation) {
            *state = State::SignedOut(reason);
            (self.refused)();
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A session already signed in with `access`, which tells nobody of a refusal.
#[cfg(test)]
pub(crate) fn signed_in(endpoints: Endpoints, refresh_token: &str, access: Option<AccessToken>) -> Session {
    let session = Session::new(endpoints, || {});
    session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: refresh_token.into(), access });
    session
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use super::*;
    use crate::google::fake::{FakeServer, Reply};

    /// A token endpoint that numbers the tokens it gives for `refresh`, and an
    /// API that accepts only `token-<accepted>`.
    fn google(accepted: usize) -> (FakeServer, Endpoints) {
        let issued = Arc::new(AtomicUsize::new(0));
        let server = FakeServer::start(move |request| match request.path() {
            "/token" if request.form("refresh_token").as_deref() == Some("refresh") => {
                let number = issued.fetch_add(1, Ordering::SeqCst) + 1;
                Reply::json(format!(r#"{{"access_token":"token-{number}","expires_in":3600}}"#))
            }
            "/token" => Reply::status(400, r#"{"error":"invalid_grant","error_description":"Bad Request"}"#),
            _ if request.header("authorization") == Some(&format!("Bearer token-{accepted}")) => Reply::json("{}"),
            _ => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
        });
        let endpoints = Endpoints { authorize: String::new(), token: format!("{}/token", server.url), revoke: String::new(), drive: server.url.clone(), upload: String::new() };
        (server, endpoints)
    }

    /// A session whose refusals are counted.
    fn counted(endpoints: Endpoints, refresh_token: &str) -> (Session, Arc<AtomicUsize>) {
        let refusals = Arc::new(AtomicUsize::new(0));
        let counter = refusals.clone();
        let session = Session::new(endpoints, move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: refresh_token.into(), access: None });
        (session, refusals)
    }

    fn get(server: &FakeServer, session: &Session) -> Result<ureq::Response> {
        let agent = crate::google::agent();
        session.send(|| agent.get(&format!("{}/files", server.url)))
    }

    /// Sends a request to `url` on another thread.
    fn get_on_a_thread(session: &Arc<Session>, url: String) -> JoinHandle<Result<()>> {
        let session = session.clone();
        std::thread::spawn(move || {
            let agent = crate::google::agent();
            session.send(|| agent.get(&url)).map(drop)
        })
    }

    fn hold(session: &Session, value: &str, expires: Instant) {
        let State::SignedIn(_, credentials) = &mut *session.state() else { panic!("signed in") };
        credentials.access = Some(AccessToken { value: value.into(), expires, scope: Scope::Read });
    }

    /// A sign-in that holds `new`, which the fakes accept.
    fn second_sign_in() -> Credentials {
        let access = AccessToken { value: "new".into(), expires: Instant::now() + Duration::from_secs(600), scope: Scope::Read };
        Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: "refresh-2".into(), access: Some(access) }
    }

    /// A token endpoint that says on the first channel when a renewal
    /// arrives, then holds it until the second one sends, or for two seconds,
    /// and gives `late`. The API accepts only `new`.
    fn stalled() -> (FakeServer, Endpoints, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (asked, heard) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let server = FakeServer::start(move |request| match request.path() {
            "/token" => {
                asked.send(()).unwrap();
                let _ = released.recv_timeout(Duration::from_secs(2));
                Reply::json(r#"{"access_token":"late","expires_in":3600}"#)
            }
            _ if request.header("authorization") == Some("Bearer new") => Reply::json("{}"),
            _ => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
        });
        let endpoints = Endpoints { authorize: String::new(), token: format!("{}/token", server.url), revoke: String::new(), drive: server.url.clone(), upload: String::new() };
        (server, endpoints, heard, release)
    }

    #[test]
    fn the_scope_is_the_current_tokens_and_a_new_sign_in_replaces_it() {
        let (_server, endpoints) = google(1);
        let session = signed_in(endpoints, "refresh", None);
        assert_eq!((session.scope(), session.client().map(|client| client.id)), (None, Some("id".into())), "no token yet");
        session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: "r".into(), access: Some(AccessToken::test("a", Scope::Read)) });
        assert_eq!(session.scope(), Some(Scope::Read));
        session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: "r2".into(), access: Some(AccessToken::test("b", Scope::Write)) });
        assert_eq!(session.scope(), Some(Scope::Write), "every Api holding the session sees the new sign-in");
        session.end();
        assert_eq!((session.scope(), session.client()), (None, None));
    }

    #[test]
    fn a_missing_or_expired_token_is_renewed_first() {
        let (server, endpoints) = google(1);
        let session = signed_in(endpoints, "refresh", None);
        get(&server, &session).unwrap();
        get(&server, &session).unwrap();
        assert_eq!(server.lines(), ["POST /token", "GET /files", "GET /files"], "renewed once, then kept");
        hold(&session, "token-1", Instant::now() - Duration::from_secs(1));
        assert!(get(&server, &session).is_err(), "token-2 is not accepted here");
        assert_eq!(server.lines()[3], "POST /token", "an expired token is renewed before it is sent");
    }

    #[test]
    fn a_refused_token_is_renewed_once_then_the_sign_in_is_dropped() {
        let (server, endpoints) = google(2);
        let (session, refusals) = counted(endpoints, "refresh");
        hold(&session, "old", Instant::now() + Duration::from_secs(600));
        // Refused as `old` and as token-1, accepted only as token-2.
        let error = get(&server, &session).unwrap_err();
        assert_eq!(error.downcast_ref::<Refused>().map(|refused| refused.0.as_str()), Some(SIGN_IN_AGAIN));
        assert_eq!(server.lines(), ["GET /files", "POST /token", "GET /files"], "one renewal, not a loop");
        assert_eq!((refusals.load(Ordering::SeqCst), session.refusal().as_deref()), (1, Some(SIGN_IN_AGAIN)));
        // Nothing more is sent until a new sign-in.
        assert!(get(&server, &session).unwrap_err().downcast_ref::<Refused>().is_some());
        assert_eq!((server.lines().len(), refusals.load(Ordering::SeqCst)), (3, 1), "told once");
        session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: "refresh".into(), access: None });
        get(&server, &session).unwrap();
        assert_eq!(server.lines()[3..], ["POST /token", "GET /files"]);
        server.with_requests(|requests| assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer token-2")));
    }

    #[test]
    fn a_revoked_refresh_token_asks_to_sign_in_again() {
        let (server, endpoints) = google(1);
        let (session, refusals) = counted(endpoints, "revoked");
        let error = get(&server, &session).unwrap_err();
        assert!(error.downcast_ref::<Refused>().is_some(), "{error}");
        assert_eq!(server.lines(), ["POST /token"], "nothing is sent without a token");
        assert_eq!((refusals.load(Ordering::SeqCst), session.refusal().as_deref()), (1, Some(SIGN_IN_AGAIN)));
    }

    #[test]
    fn an_ended_session_sends_nothing_and_stays_ended() {
        let (server, endpoints) = google(1);
        let (session, refusals) = counted(endpoints, "refresh");
        get(&server, &session).unwrap();
        assert_eq!(session.end().map(|credentials| credentials.refresh_token).as_deref(), Some("refresh"), "the refresh token, for Google to revoke");
        session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: "refresh".into(), access: None });
        assert!(get(&server, &session).is_err());
        assert_eq!(server.lines().len(), 2, "no request after the end");
        assert_eq!((session.end().is_none(), session.refusal(), refusals.load(Ordering::SeqCst)), (true, None, 0));
    }

    #[test]
    fn disconnecting_does_not_wait_for_a_renewal_and_drops_its_token() {
        let (server, endpoints, asked, release) = stalled();
        let session = Arc::new(signed_in(endpoints, "refresh", None));
        let request = get_on_a_thread(&session, format!("{}/files", server.url));
        asked.recv().unwrap();
        let started = Instant::now();
        let ended = session.end();
        let waited = started.elapsed();
        release.send(()).unwrap();
        assert!(waited < Duration::from_millis(50), "Disconnect waited {waited:?} for Google");
        assert_eq!(ended.map(|credentials| credentials.refresh_token).as_deref(), Some("refresh"));
        let error = request.join().unwrap().unwrap_err();
        assert_eq!(error.to_string(), "This Google account was disconnected on this computer.");
        assert_eq!(server.lines(), ["POST /token"], "the late token was not sent");
        assert!(session.end().is_none(), "nor kept");
    }

    #[test]
    fn a_renewal_google_answers_after_a_new_sign_in_is_dropped() {
        let (server, endpoints, asked, release) = stalled();
        let session = Arc::new(signed_in(endpoints, "refresh", None));
        let request = get_on_a_thread(&session, format!("{}/files", server.url));
        asked.recv().unwrap();
        let started = Instant::now();
        assert_eq!(session.refusal(), None);
        session.sign_in(second_sign_in());
        let waited = started.elapsed();
        release.send(()).unwrap();
        assert!(waited < Duration::from_millis(50), "signing in waited {waited:?} for Google");
        request.join().unwrap().unwrap();
        server.with_requests(|requests| {
            assert_eq!(requests.iter().map(|request| request.path()).collect::<Vec<_>>(), ["/token", "/files"]);
            assert_eq!(requests[1].header("authorization"), Some("Bearer new"), "sent with the new sign-in, not the late token");
        });
        let State::SignedIn(_, credentials) = &*session.state() else { panic!("signed in") };
        assert_eq!((credentials.refresh_token.as_str(), credentials.access.as_ref().map(|access| access.value.as_str())), ("refresh-2", Some("new")));
    }

    #[test]
    fn a_late_refusal_from_an_older_sign_in_leaves_the_new_one() {
        let issued = Arc::new(AtomicUsize::new(0));
        let google = FakeServer::start(move |request| match request.path() {
            "/token" if request.form("refresh_token").as_deref() == Some("refresh") => {
                let number = issued.fetch_add(1, Ordering::SeqCst) + 1;
                Reply::json(format!(r#"{{"access_token":"token-{number}","expires_in":3600}}"#))
            }
            _ if request.header("authorization") == Some("Bearer new") => Reply::json("{}"),
            _ => Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#),
        });
        let endpoints = Endpoints { authorize: String::new(), token: format!("{}/token", google.url), revoke: String::new(), drive: google.url.clone(), upload: String::new() };
        // Refuses request A's first try at once, and its retry once `release` sends.
        let (retried, heard) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let tries = AtomicUsize::new(0);
        let slow = FakeServer::start(move |_| {
            if tries.fetch_add(1, Ordering::SeqCst) == 1 {
                retried.send(()).unwrap();
                let _ = released.recv_timeout(Duration::from_secs(10));
            }
            Reply::status(401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#)
        });
        let (session, refusals) = counted(endpoints, "refresh");
        hold(&session, "old", Instant::now() + Duration::from_secs(600));
        let session = Arc::new(session);

        // A, on the first sign-in, is refused as `old` and waits as token-1.
        let a = get_on_a_thread(&session, format!("{}/files", slow.url));
        heard.recv().unwrap();
        // Another request is refused as token-1 and token-2: signed out.
        assert!(get(&google, &session).unwrap_err().downcast_ref::<Refused>().is_some());
        assert_eq!((refusals.load(Ordering::SeqCst), session.refusal().as_deref()), (1, Some(SIGN_IN_AGAIN)));
        session.sign_in(second_sign_in());
        // A's second 401 arrives after the new sign-in.
        release.send(()).unwrap();
        assert!(a.join().unwrap().unwrap_err().downcast_ref::<Refused>().is_some());
        assert_eq!((refusals.load(Ordering::SeqCst), session.refusal()), (1, None), "the new sign-in stays");
        get(&google, &session).unwrap();
        google.with_requests(|requests| assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer new")));
        assert_eq!(slow.lines().len(), 2);
    }
}
