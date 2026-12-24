//! One Google account's sign-in, kept in memory and shared by every `Api`
//! made for the account. The access token is renewed from the refresh token
//! when it expires, and once more when Google refuses it. Once Google refuses
//! the sign-in, or the account is disconnected, nothing more is sent.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use anyhow::Result;

use super::oauth::{self, AccessToken};
use super::{failure, Client, Disconnected, Endpoints, Refused, SIGN_IN_AGAIN};

/// What a sign-in leaves to send with.
pub(crate) struct Credentials {
    pub client: Client,
    pub refresh_token: String,
    /// The token a sign-in just gave, if any.
    pub access: Option<AccessToken>,
}

enum State {
    SignedIn(Credentials),
    /// None was given yet, or Google refused the last; the reason says which.
    SignedOut(String),
    /// Disconnected on this computer.
    Ended,
}

pub(crate) struct Session {
    endpoints: Endpoints,
    state: Mutex<State>,
    /// Told each time Google stops accepting the sign-in, on the thread that heard it.
    refused: Box<dyn Fn() + Send + Sync>,
}

impl Session {
    /// A session with no sign-in yet: `sign_in` gives it one.
    pub(crate) fn new(endpoints: Endpoints, refused: impl Fn() + Send + Sync + 'static) -> Self {
        Self { endpoints, state: Mutex::new(State::SignedOut(SIGN_IN_AGAIN.into())), refused: Box::new(refused) }
    }

    pub(crate) fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    /// Sends with these credentials from now on, from every `Api` that holds
    /// this session. A disconnected session stays disconnected.
    pub(crate) fn sign_in(&self, credentials: Credentials) {
        let mut state = self.state();
        if !matches!(*state, State::Ended) {
            *state = State::SignedIn(credentials);
        }
    }

    /// Why nothing is sent, once Google has refused the sign-in.
    pub(crate) fn refusal(&self) -> Option<String> {
        match &*self.state() {
            State::SignedOut(reason) => Some(reason.clone()),
            State::SignedIn(_) | State::Ended => None,
        }
    }

    /// Why nothing more can be sent: Google refused the sign-in, or the
    /// account was disconnected. A download in flight checks it between chunks.
    pub(crate) fn stopped(&self) -> Option<Box<dyn std::error::Error + Send + Sync>> {
        match &*self.state() {
            State::SignedIn(_) => None,
            State::SignedOut(reason) => Some(Box::new(Refused(reason.clone()))),
            State::Ended => Some(Box::new(Disconnected)),
        }
    }

    /// Drops the tokens, so every `Api` holding this session refuses without
    /// a request. Returns the refresh token, for Google to revoke.
    pub(crate) fn end(&self) -> Option<String> {
        match std::mem::replace(&mut *self.state(), State::Ended) {
            State::SignedIn(credentials) => Some(credentials.refresh_token),
            State::SignedOut(_) | State::Ended => None,
        }
    }

    /// Sends the request `build` makes with a current access token. A 401
    /// renews the token and sends it once more; a second 401 means the
    /// sign-in no longer works.
    pub(crate) fn send(&self, build: impl Fn() -> ureq::Request) -> Result<ureq::Response> {
        let token = self.token(None)?;
        match build().set("Authorization", &format!("Bearer {token}")).call() {
            Err(ureq::Error::Status(401, _)) => {}
            result => return result.map_err(failure),
        }
        let token = self.token(Some(&token))?;
        match build().set("Authorization", &format!("Bearer {token}")).call() {
            Err(ureq::Error::Status(401, _)) => {
                self.refuse(&mut self.state(), SIGN_IN_AGAIN.into());
                Err(Refused(SIGN_IN_AGAIN.into()).into())
            }
            result => result.map_err(failure),
        }
    }

    /// A token to send: the one held, unless it expired or is `stale`, the
    /// one Google just refused. Requests on other threads wait for a refresh
    /// rather than start their own.
    fn token(&self, stale: Option<&str>) -> Result<String> {
        let mut state = self.state();
        let credentials = match &mut *state {
            State::SignedIn(credentials) => credentials,
            State::SignedOut(reason) => return Err(Refused(reason.clone()).into()),
            State::Ended => return Err(Disconnected.into()),
        };
        if let Some(held) = credentials.access.as_ref().filter(|held| held.expires > Instant::now() && Some(held.value.as_str()) != stale) {
            return Ok(held.value.clone());
        }
        match oauth::refresh(&self.endpoints, &credentials.client, &credentials.refresh_token) {
            Ok(fresh) => {
                let value = fresh.value.clone();
                credentials.access = Some(fresh);
                Ok(value)
            }
            Err(error) => {
                if let Some(Refused(reason)) = error.downcast_ref::<Refused>() {
                    self.refuse(&mut state, reason.clone());
                }
                Err(error)
            }
        }
    }

    /// Google stopped accepting the sign-in: it is dropped, and whoever
    /// watches hears of it once.
    fn refuse(&self, state: &mut State, reason: String) {
        if matches!(state, State::SignedIn(_)) {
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
    use std::sync::Arc;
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
        let endpoints = Endpoints { authorize: String::new(), token: format!("{}/token", server.url), revoke: String::new(), drive: server.url.clone() };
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

    fn hold(session: &Session, value: &str, expires: Instant) {
        let State::SignedIn(credentials) = &mut *session.state() else { panic!("signed in") };
        credentials.access = Some(AccessToken { value: value.into(), expires });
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
        assert_eq!(session.end().as_deref(), Some("refresh"), "the refresh token, for Google to revoke");
        session.sign_in(Credentials { client: Client { id: "id".into(), secret: "secret".into() }, refresh_token: "refresh".into(), access: None });
        assert!(get(&server, &session).is_err());
        assert_eq!(server.lines().len(), 2, "no request after the end");
        assert_eq!((session.end(), session.refusal(), refusals.load(Ordering::SeqCst)), (None, None, 0));
    }
}
