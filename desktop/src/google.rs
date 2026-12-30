//! Google Drive reached from this device: the sign-in with an OAuth client
//! (`oauth`), the access token kept in memory (`session`), and Drive's own
//! API as the engine behind the Drive provider (`drive`). No request goes
//! through a BoxBox server.

pub(crate) mod drive;
pub(crate) mod oauth;
pub(crate) mod query;
pub(crate) mod session;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod fake_drive;

use std::io::Read as _;
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;

/// Read access to every file, and the account's address to name it by.
pub(crate) const SCOPES: &str = "openid email https://www.googleapis.com/auth/drive.readonly";
/// What the first copy into Drive asks for: the read scopes and `drive`.
/// `drive.file` reaches only files BoxBox made or the person picked in
/// Google's web Picker, so it cannot add to a folder they browse to here.
pub(crate) const UPLOAD_SCOPES: &str = "openid email https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive";
const DRIVE_READONLY: &str = "https://www.googleapis.com/auth/drive.readonly";
const DRIVE: &str = "https://www.googleapis.com/auth/drive";

/// What a sign-in lets BoxBox do in Drive, from the scopes Google granted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Scope {
    /// View and download.
    Read,
    /// Add files and folders too.
    Write,
}

impl Scope {
    /// What a token response's space-separated `scope` allows; `None` without Drive.
    pub(crate) fn granted(scopes: &str) -> Option<Self> {
        let mut granted = None;
        for scope in scopes.split_whitespace() {
            match scope {
                DRIVE => return Some(Self::Write),
                DRIVE_READONLY => granted = Some(Self::Read),
                _ => {}
            }
        }
        granted
    }
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_JSON_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ERROR_BYTES: u64 = 64 * 1024;

/// Where Google answers. The app uses `Endpoints::google()`; tests point each
/// one at a fake. Nothing reads them from the environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub revoke: String,
    /// Drive API v3, without a trailing slash.
    pub drive: String,
    /// Drive API v3's uploads, without a trailing slash.
    pub upload: String,
}

impl Endpoints {
    pub(crate) fn google() -> Self {
        Self {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            drive: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3".into(),
        }
    }

    /// Every endpoint on one fake server.
    #[cfg(test)]
    pub(crate) fn fake(url: &str) -> Self {
        Self {
            authorize: format!("{url}/auth"),
            token: format!("{url}/token"),
            revoke: format!("{url}/revoke"),
            drive: format!("{url}/drive/v3"),
            upload: format!("{url}/upload/drive/v3"),
        }
    }
}

/// The user's own Google Cloud "Desktop app" OAuth client. An installed app
/// cannot keep its secret confidential (RFC 8252 §8.5); it is kept in the
/// keyring beside the refresh token all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Client {
    pub id: String,
    pub secret: String,
}

/// What a person reads when Google stops accepting the sign-in.
pub(crate) const SIGN_IN_AGAIN: &str = "Google needs you to sign in again.";

/// Google no longer accepts this device's sign-in: it was revoked, it
/// expired (after seven days while the OAuth client is in Testing), or the
/// client changed. Signing in again fixes it.
#[derive(Debug)]
pub(crate) struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// The account was disconnected on this computer, so its session sends nothing.
#[derive(Debug)]
pub(crate) struct Disconnected;

impl std::fmt::Display for Disconnected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This Google account was disconnected on this computer.")
    }
}

impl std::error::Error for Disconnected {}

pub(crate) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(CONNECT_TIMEOUT).timeout_read(READ_TIMEOUT).build()
}

/// A JSON answer of at most 8 MB, parsed into `T`.
pub(crate) fn read_json<T: DeserializeOwned>(response: ureq::Response) -> Result<T> {
    let mut bytes = Vec::new();
    response.into_reader().take(MAX_JSON_BYTES + 1).read_to_end(&mut bytes).context("cannot read Google's answer")?;
    anyhow::ensure!(bytes.len() as u64 <= MAX_JSON_BYTES, "Google's answer is larger than 8 MB");
    serde_json::from_slice(&bytes).context("Google sent an answer BoxBox does not understand")
}

/// An account's address as Google gives it: one line, no spaces, with an `@`.
pub(crate) fn valid_email(email: &str) -> bool {
    (3..=254).contains(&email.len()) && email.contains('@') && !email.chars().any(|letter| letter.is_control() || letter.is_whitespace())
}

/// What Google said went wrong. Drive (`{"error": {"message", "errors":
/// [{"reason"}]}}`) and OAuth (`{"error", "error_description"}`) word it differently.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    /// OAuth's error code, such as `invalid_grant`, or Drive's first reason,
    /// such as `exportSizeLimitExceeded`.
    pub code: Option<String>,
    pub message: String,
}

impl Failure {
    fn of(status: u16, response: ureq::Response) -> Self {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Body {
            Drive { error: DriveError },
            OAuth { error: String, #[serde(default)] error_description: Option<String> },
        }
        #[derive(Deserialize)]
        struct DriveError {
            message: String,
            #[serde(default)]
            errors: Vec<DriveReason>,
        }
        #[derive(Deserialize)]
        struct DriveReason {
            #[serde(default)]
            reason: Option<String>,
        }
        let mut bytes = Vec::new();
        let _ = response.into_reader().take(MAX_ERROR_BYTES).read_to_end(&mut bytes);
        let (code, message) = match serde_json::from_slice::<Body>(&bytes) {
            Ok(Body::Drive { error }) => (error.errors.into_iter().find_map(|reason| reason.reason), error.message),
            Ok(Body::OAuth { error, error_description }) => (Some(error.clone()), error_description.unwrap_or(error)),
            Err(_) => (None, format!("HTTP {status}")),
        };
        let message = message.chars().filter(|letter| !letter.is_control()).take(300).collect();
        Self { code, message }
    }
}

/// No answer came: the network dropped, or Google could not be reached.
#[derive(Debug)]
pub(crate) struct Unreachable;

impl std::fmt::Display for Unreachable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("cannot reach Google")
    }
}

impl std::error::Error for Unreachable {}

/// A request Google answered with an error status.
#[derive(Debug)]
pub(crate) struct Rejected {
    pub status: u16,
    pub failure: Failure,
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Google refused the request: {}", self.failure.message)
    }
}

impl std::error::Error for Rejected {}

/// A failed request as the user reads it; a refusal stays a `Rejected`.
pub(crate) fn failure(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::Status(status, response) => Rejected { status, failure: Failure::of(status, response) }.into(),
        ureq::Error::Transport(_) => Unreachable.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_endpoints_are_googles_own() {
        let google = Endpoints::google();
        for url in [&google.authorize, &google.token, &google.revoke, &google.drive, &google.upload] {
            assert!(url.starts_with("https://") && url.contains(".google"), "{url}");
            assert!(!url.ends_with('/'), "{url}");
        }
    }

    #[test]
    fn the_granted_scopes_say_what_drive_allows() {
        assert_eq!(Scope::granted("openid https://www.googleapis.com/auth/drive.readonly"), Some(Scope::Read));
        assert_eq!(Scope::granted("https://www.googleapis.com/auth/drive.readonly email https://www.googleapis.com/auth/drive"), Some(Scope::Write));
        assert_eq!(Scope::granted("https://www.googleapis.com/auth/drive"), Some(Scope::Write), "drive includes reading");
        assert_eq!(Scope::granted("https://www.googleapis.com/auth/drive.file openid"), None, "drive.file reaches only BoxBox's own files");
        assert_eq!(Scope::granted(""), None);
        assert!(Scope::Read < Scope::Write);
    }
}
