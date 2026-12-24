//! One Google sign-in's access token, kept in memory only. It is renewed
//! from the refresh token when it expires, and once more when Google
//! refuses it.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use anyhow::Result;

use super::oauth::{self, AccessToken};
use super::{failure, Client, Endpoints, Refused};

pub(crate) struct Session {
    endpoints: Endpoints,
    client: Client,
    refresh_token: String,
    access: Mutex<Option<AccessToken>>,
}

impl Session {
    /// `access` is the token a sign-in just gave, if any.
    pub(crate) fn new(endpoints: Endpoints, client: Client, refresh_token: String, access: Option<AccessToken>) -> Self {
        Self { endpoints, client, refresh_token, access: Mutex::new(access) }
    }

    pub(crate) fn endpoints(&self) -> &Endpoints {
        &self.endpoints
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
            Err(ureq::Error::Status(401, _)) => Err(Refused("Google refused this computer's sign-in. Sign in again.".into()).into()),
            result => result.map_err(failure),
        }
    }

    /// A token to send: the one held, unless it expired or is `stale`, the
    /// one Google just refused. Requests on other threads wait for a refresh
    /// rather than start their own.
    fn token(&self, stale: Option<&str>) -> Result<String> {
        let mut access = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = access.as_ref().filter(|held| held.expires > Instant::now() && Some(held.value.as_str()) != stale) {
            return Ok(held.value.clone());
        }
        let fresh = oauth::refresh(&self.endpoints, &self.client, &self.refresh_token)?;
        let value = fresh.value.clone();
        *access = Some(fresh);
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::google::fake::{FakeServer, Reply};

    /// A token endpoint that numbers the tokens it gives, and an API that
    /// accepts only `token-<accepted>`.
    fn google(accepted: usize) -> (FakeServer, Session) {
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
        let session = Session::new(endpoints, Client { id: "id".into(), secret: "secret".into() }, "refresh".into(), None);
        (server, session)
    }

    fn get(server: &FakeServer, session: &Session) -> Result<ureq::Response> {
        let agent = crate::google::agent();
        session.send(|| agent.get(&format!("{}/files", server.url)))
    }

    #[test]
    fn a_missing_or_expired_token_is_renewed_first() {
        let (server, session) = google(1);
        get(&server, &session).unwrap();
        get(&server, &session).unwrap();
        assert_eq!(server.lines(), ["POST /token", "GET /files", "GET /files"], "renewed once, then kept");
        *session.access.lock().unwrap() = Some(AccessToken { value: "token-1".into(), expires: Instant::now() - Duration::from_secs(1) });
        assert!(get(&server, &session).is_err(), "token-2 is not accepted here");
        assert_eq!(server.lines()[3], "POST /token", "an expired token is renewed before it is sent");
    }

    #[test]
    fn a_refused_token_is_renewed_once_and_sent_again() {
        let (server, session) = google(2);
        *session.access.lock().unwrap() = Some(AccessToken { value: "old".into(), expires: Instant::now() + Duration::from_secs(600) });
        // Refused as `old` and as token-1, accepted only as token-2.
        let error = get(&server, &session).unwrap_err();
        assert!(error.downcast_ref::<Refused>().is_some(), "{error}");
        assert_eq!(server.lines(), ["GET /files", "POST /token", "GET /files"], "one renewal, not a loop");
        get(&server, &session).unwrap();
        assert_eq!(server.lines()[3..], ["GET /files", "POST /token", "GET /files"]);
        server.with_requests(|requests| assert_eq!(requests.last().unwrap().header("authorization"), Some("Bearer token-2")));
    }

    #[test]
    fn a_revoked_refresh_token_asks_to_connect_again() {
        let (server, mut session) = google(1);
        session.refresh_token = "revoked".into();
        let error = get(&server, &session).unwrap_err();
        assert!(error.downcast_ref::<Refused>().is_some(), "{error}");
        assert_eq!(server.lines(), ["POST /token"], "nothing is sent without a token");
    }
}
