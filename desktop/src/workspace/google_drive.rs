//! Google Drive accounts signed in on this computer. Nothing passes through
//! a BoxBox server: the refresh token and the client secret stay in the
//! keyring, the access token in memory, and every request goes to Google.
//! Signing in and connecting block (a browser, HTTP, a keyring unlock
//! prompt), so they run off the UI thread.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui::Context;
use serde::{Deserialize, Serialize};

use crate::api::drive::MY_DRIVE;
use crate::api::{Api, DriveStats, ProviderId};
use crate::google::oauth;
use crate::google::session::Session;
use crate::google::{Client, Endpoints, Refused};
use crate::secrets::Owner;
use crate::settings_state::{DriveConnection, GoogleSignIn, SavedConnection, SettingsDialog, SignInCancel};
use crate::workspace::{PaneTarget, SettingsSection, Workspace};

/// The tooltip and detail line of a direct connection.
pub(crate) const DIRECT_ROUTE: &str = "This computer connects to Google. Your home server can be offline.";
pub(crate) const DIRECT_LABEL: &str = "Google Drive · Direct";

pub(crate) enum DriveState {
    Connecting,
    Ready { api: Arc<Api>, drive: DriveStats },
    /// No sign-in is saved here, or Google refused it; signing in again fixes both.
    SignedOut(String),
    Offline(String),
}

/// How sign-in reaches Google: its endpoints, and BoxBox's own OAuth client
/// when this build was given one. Tests inject both.
#[derive(Clone)]
pub(crate) struct OAuthConfig {
    pub endpoints: Endpoints,
    pub built_in: Option<Client>,
}

impl Default for OAuthConfig {
    fn default() -> Self {
        Self { endpoints: Endpoints::google(), built_in: built_in_client() }
    }
}

/// BoxBox's own "Desktop app" client, compiled in by release builds.
fn built_in_client() -> Option<Client> {
    match (option_env!("BOXBOX_GOOGLE_CLIENT_ID"), option_env!("BOXBOX_GOOGLE_CLIENT_SECRET")) {
        (Some(id), Some(secret)) if !id.is_empty() && !secret.is_empty() => Some(Client { id: id.into(), secret: secret.into() }),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct GoogleDrives {
    states: HashMap<String, DriveState>,
    pub(crate) config: OAuthConfig,
    /// A Drive opened before Google answered, and the pane it opens in.
    wanted: Option<(String, PaneTarget)>,
}

impl GoogleDrives {
    pub fn state(&self, id: &str) -> Option<&DriveState> {
        self.states.get(id)
    }

    /// Drops a waiting open: the user went elsewhere.
    pub fn forget_wanted(&mut self) {
        self.wanted = None;
    }

    #[cfg(test)]
    pub fn set(&mut self, id: &str, state: DriveState) {
        self.states.insert(id.to_string(), state);
    }
}

/// What the keyring holds for one connection.
#[derive(Serialize, Deserialize)]
struct Saved {
    refresh_token: String,
    client_secret: String,
}

enum Connected {
    Ready(Arc<Api>, DriveStats),
    SignedOut(String),
}

/// The provider for a signed-in account, on Drive's own API.
pub(crate) fn drive_api(connection: &DriveConnection, session: Session) -> Api {
    Api::google_drive(connection.id.clone(), connection.account_email.clone(), Box::new(crate::google::drive::DriveV3::new(session)))
}

/// My Drive's size and use, which also proves the sign-in works.
fn my_drive(api: &Api) -> Result<DriveStats> {
    api.drives()?.into_iter().next().context("Google Drive listed no drive")
}

/// The saved sign-in, and My Drive once Google accepts it.
fn connect(connection: &DriveConnection, endpoints: &Endpoints) -> Result<Connected> {
    let Some(saved) = crate::secrets::lookup(Owner::GoogleDrive(&connection.id))? else {
        return Ok(Connected::SignedOut(format!("This computer is not signed in to {} any more.", connection.account_email)));
    };
    let saved: Saved = serde_json::from_str(&saved).context("the keyring holds a Google sign-in BoxBox cannot read")?;
    let client = Client { id: connection.client_id.clone(), secret: saved.client_secret };
    let api = Arc::new(drive_api(connection, Session::new(endpoints.clone(), client, saved.refresh_token, None)));
    match my_drive(&api) {
        Ok(drive) => Ok(Connected::Ready(api, drive)),
        Err(error) => match error.downcast_ref::<Refused>() {
            Some(Refused(message)) => Ok(Connected::SignedOut(message.clone())),
            None => Err(error),
        },
    }
}

/// Keeps a connection's secret: the keyring, or a test's stand-in.
type Keep<'a> = &'a dyn Fn(&DriveConnection, &str) -> Result<()>;

fn keep_in_keyring(connection: &DriveConnection, secret: &str) -> Result<()> {
    crate::secrets::store(Owner::GoogleDrive(&connection.id), &format!("BoxBox Google Drive “{}”", connection.account_email), secret)
}

/// Finishes a sign-in the browser is showing and keeps it with `keep`. An
/// account signed in before keeps its connection.
fn sign_in(pending: oauth::Pending, config: &OAuthConfig, client: Client, saved: &[DriveConnection], cancel: &AtomicBool, keep: Keep<'_>) -> Result<(DriveConnection, Arc<Api>, DriveStats)> {
    let grant = pending.finish(&config.endpoints, &client, cancel, oauth::SIGN_IN_TIMEOUT)?;
    let id = saved.iter().find(|known| known.account_email == grant.email).map_or_else(crate::settings_state::new_connection_id, |known| known.id.clone());
    let connection = DriveConnection { id, account_email: grant.email.clone(), client_id: client.id.clone() };
    let secret = serde_json::to_string(&Saved { refresh_token: grant.refresh_token.clone(), client_secret: client.secret.clone() })?;
    if let Err(error) = keep(&connection, &secret) {
        // A sign-in BoxBox cannot keep must not stay valid at Google.
        if let Err(revoked) = oauth::revoke(&config.endpoints, &grant.refresh_token) {
            log::info!("Google did not revoke the sign-in BoxBox could not keep: {revoked:#}");
        }
        return Err(error);
    }
    let session = Session::new(config.endpoints.clone(), client, grant.refresh_token, Some(grant.access));
    let api = Arc::new(drive_api(&connection, session));
    let drive = my_drive(&api)?;
    Ok((connection, api, drive))
}

/// Asks Google to forget this computer's sign-in, then drops it from the
/// keyring. Google may be unreachable, so only the keyring has to succeed.
fn forget(connection: &DriveConnection, endpoints: &Endpoints) -> Result<()> {
    if let Some(saved) = crate::secrets::lookup(Owner::GoogleDrive(&connection.id))? {
        match serde_json::from_str::<Saved>(&saved) {
            Ok(saved) => {
                if let Err(error) = oauth::revoke(endpoints, &saved.refresh_token) {
                    log::info!("Google did not revoke {}: {error:#}", connection.account_email);
                }
            }
            Err(error) => log::info!("the keyring's Google sign-in is unreadable: {error}"),
        }
    }
    crate::secrets::delete(Owner::GoogleDrive(&connection.id))
}

impl Workspace {
    /// Connects every saved Google account in the background.
    pub(crate) fn connect_google_drives(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.google_drives().cloned().collect::<Vec<_>>() {
            self.connect_google_drive(connection, cx);
        }
    }

    fn connect_google_drive(&mut self, connection: DriveConnection, cx: &mut Context<Self>) {
        if let Some(DriveState::Connecting) = self.google_drives.states.get(&connection.id) {
            return;
        }
        self.google_drives.states.insert(connection.id.clone(), DriveState::Connecting);
        cx.notify();
        let endpoints = self.google_drives.config.endpoints.clone();
        cx.spawn(async move |this, cx| {
            let connecting = connection.clone();
            let result = cx.background_executor().spawn(async move { connect(&connecting, &endpoints) }).await;
            this.update(cx, |this, cx| this.google_drive_connected(connection, result, cx)).ok();
        })
        .detach();
    }

    fn google_drive_connected(&mut self, connection: DriveConnection, result: Result<Connected>, cx: &mut Context<Self>) {
        // Disconnected while it connected.
        if !self.desktop_settings.google_drives().any(|saved| saved.id == connection.id) {
            self.google_drives.states.remove(&connection.id);
            return;
        }
        let wanted = self.google_drives.wanted.take_if(|(id, _)| *id == connection.id).map(|(_, pane)| pane);
        let state = match result {
            Ok(Connected::Ready(api, drive)) => {
                if let Some(pane) = wanted {
                    self.navigate_to(pane, api.clone(), MY_DRIVE.to_string(), cx);
                }
                DriveState::Ready { api, drive }
            }
            Ok(Connected::SignedOut(reason)) => {
                if wanted.is_some() {
                    self.open_google_sign_in(Some(reason.clone()), cx);
                }
                DriveState::SignedOut(reason)
            }
            Err(error) => {
                let message = format!("{error:#}");
                if wanted.is_some() {
                    self.report(Err(format!("Could not open Google Drive for {}: {message}", connection.account_email)), cx);
                }
                DriveState::Offline(message)
            }
        };
        self.google_drives.states.insert(connection.id, state);
        cx.notify();
    }

    /// Opens My Drive in the active pane: now when Google has answered, else
    /// once it does. A sign-in Google refused asks to sign in again.
    pub(crate) fn open_google_drive(&mut self, connection: DriveConnection, cx: &mut Context<Self>) {
        match self.google_drives.states.get(&connection.id) {
            Some(DriveState::Ready { api, .. }) => {
                let api = api.clone();
                self.settings_open = false;
                self.settings_panel.dialog = None;
                self.navigate_to(self.active_pane, api, MY_DRIVE.to_string(), cx);
            }
            Some(DriveState::SignedOut(reason)) => {
                let reason = reason.clone();
                self.open_google_sign_in(Some(reason), cx);
            }
            Some(DriveState::Connecting) => self.google_drives.wanted = Some((connection.id, self.active_pane)),
            Some(DriveState::Offline(_)) | None => {
                self.google_drives.wanted = Some((connection.id.clone(), self.active_pane));
                self.google_drives.states.remove(&connection.id);
                self.connect_google_drive(connection, cx);
            }
        }
    }

    /// Settings → Connections, at the Google Drive sign-in.
    pub(crate) fn open_google_sign_in(&mut self, reason: Option<String>, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_section = SettingsSection::Connections;
        self.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced: false }));
        self.settings_panel.error = reason;
        cx.notify();
    }

    /// Opens Google's consent page in the browser and waits for its answer;
    /// once it comes, My Drive opens in the active pane. Closing the dialog
    /// cancels the wait.
    pub(crate) fn sign_in_to_google(&mut self, client: Client, cx: &mut Context<Self>) {
        let advanced = self.google_drives.config.built_in.as_ref() != Some(&client);
        let config = self.google_drives.config.clone();
        let pending = match oauth::begin(&config.endpoints, &client.id) {
            Ok(pending) => pending,
            Err(error) => {
                self.settings_panel.error = Some(format!("Could not start signing in: {error:#}"));
                cx.notify();
                return;
            }
        };
        cx.open_url(&pending.url);
        let cancel = Arc::new(AtomicBool::new(false));
        self.settings_panel.error = None;
        self.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Waiting(SignInCancel(cancel.clone()))));
        cx.notify();
        let saved: Vec<DriveConnection> = self.desktop_settings.google_drives().cloned().collect();
        // Its own thread: the wait lasts as long as the browser takes, which
        // must not hold one of the executor's few threads.
        let (sender, finished) = async_channel::bounded(1);
        let waiting = cancel.clone();
        let started = std::thread::Builder::new().name("google sign-in".into()).spawn(move || {
            let _ = sender.send_blocking(sign_in(pending, &config, client, &saved, &waiting, &keep_in_keyring));
        });
        if let Err(error) = started {
            self.settings_panel.error = Some(format!("Could not start signing in: {error}"));
            self.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced }));
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(result) = finished.recv().await else { return };
            this.update(cx, |this, cx| this.signed_in(cancel, advanced, result, cx)).ok();
        })
        .detach();
    }

    fn signed_in(&mut self, cancel: Arc<AtomicBool>, advanced: bool, result: Result<(DriveConnection, Arc<Api>, DriveStats)>, cx: &mut Context<Self>) {
        let waiting = matches!(&self.settings_panel.dialog, Some(SettingsDialog::GoogleDrive(GoogleSignIn::Waiting(SignInCancel(shown)))) if Arc::ptr_eq(shown, &cancel));
        match result {
            Ok((connection, api, drive)) => {
                let id = connection.id.clone();
                match self.desktop_settings.connections.iter_mut().find(|saved| saved.id() == id) {
                    Some(saved) => *saved = SavedConnection::GoogleDrive(connection),
                    None => self.desktop_settings.connections.push(SavedConnection::GoogleDrive(connection)),
                }
                self.save_desktop_settings(cx);
                self.google_drives.states.insert(id, DriveState::Ready { api: api.clone(), drive });
                // Signed in after all, but the user has moved on: it waits in the sidebar.
                if waiting {
                    self.settings_open = false;
                    self.settings_panel.dialog = None;
                    self.navigate_to(self.active_pane, api, MY_DRIVE.to_string(), cx);
                }
            }
            // Cancelled, or the dialog was closed.
            Err(_) if cancel.load(Ordering::Relaxed) => {}
            Err(error) => {
                if waiting {
                    self.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced }));
                }
                self.settings_panel.error = Some(format!("{error:#}"));
            }
        }
        cx.notify();
    }

    /// Forgets an account on this computer: its panes go back to the
    /// Overview, Google revokes the sign-in and the keyring drops it.
    pub(crate) fn disconnect_google_drive(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.desktop_settings.connections.iter().position(|saved| matches!(saved, SavedConnection::GoogleDrive(drive) if drive.id == id)) else { return };
        let SavedConnection::GoogleDrive(connection) = self.desktop_settings.connections.remove(index) else { return };
        self.save_desktop_settings(cx);
        self.google_drives.states.remove(id);
        let provider = ProviderId::GoogleDrive { connection: connection.id.clone() };
        let inside: Vec<_> = self.tabs.iter().chain(self.split_panes.values()).filter(|pane| pane.api.identity() == provider).map(|pane| PaneTarget(pane.id)).collect();
        for target in inside {
            self.navigate_in(target, String::new(), cx);
        }
        let endpoints = self.google_drives.config.endpoints.clone();
        cx.spawn(async move |this, cx| {
            let account = connection.account_email.clone();
            let result = cx.background_executor().spawn(async move { forget(&connection, &endpoints) }).await;
            if let Err(error) = result {
                this.update(cx, |this, cx| {
                    this.settings_panel.error = Some(format!("Disconnected {account}, but its sign-in is still in the keyring: {error:#}"));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}

/// An access token a test hands a session, so no refresh is needed first.
#[cfg(test)]
pub(crate) fn test_session(endpoints: Endpoints) -> Session {
    let access = oauth::AccessToken { value: "token".into(), expires: std::time::Instant::now() + std::time::Duration::from_secs(3600) };
    Session::new(endpoints, Client { id: "id".into(), secret: "secret".into() }, "refresh".into(), Some(access))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read as _, Write as _};
    use std::sync::Mutex;

    use super::*;
    use crate::google::fake::{FakeServer, Reply};

    /// An ID token naming ann@example.com.
    const ID_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJlbWFpbCI6ImFubkBleGFtcGxlLmNvbSJ9.sig";

    /// Google, faked: a code trades for tokens naming ann@example.com, and My Drive holds 1000 bytes.
    pub(crate) fn google() -> FakeServer {
        FakeServer::start(|request| match request.path() {
            "/token" if request.form("code").as_deref() == Some("the-code") => Reply::json(format!(
                r#"{{"access_token":"access-1","expires_in":3600,"refresh_token":"refresh-1","scope":"openid https://www.googleapis.com/auth/drive.readonly","id_token":"{ID_TOKEN}"}}"#
            )),
            "/revoke" => Reply::json("{}"),
            "/drive/v3/about" if request.header("authorization") == Some("Bearer access-1") => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"10"}}"#),
            _ => Reply::status(400, r#"{"error":"invalid_request"}"#),
        })
    }

    pub(crate) fn endpoints(server: &FakeServer) -> Endpoints {
        Endpoints { authorize: format!("{}/auth", server.url), token: format!("{}/token", server.url), revoke: format!("{}/revoke", server.url), drive: format!("{}/drive/v3", server.url) }
    }

    /// The browser: Google sends it back to the redirect with a code.
    fn consent(url: &str) -> std::thread::JoinHandle<()> {
        let url = url::Url::parse(url).unwrap();
        let value = |name: &str| url.query_pairs().find(|(key, _)| key == name).unwrap().1.into_owned();
        let (redirect, state) = (value("redirect_uri"), value("state"));
        std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(redirect.trim_start_matches("http://")).unwrap();
            write!(stream, "GET /?state={state}&code=the-code HTTP/1.1\r\n\r\n").unwrap();
            stream.read_to_string(&mut String::new()).unwrap();
        })
    }

    #[test]
    fn signing_in_with_the_built_in_client_keeps_the_grant_and_opens_my_drive() {
        let server = google();
        let client = Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "boxbox-secret".into() };
        let config = OAuthConfig { endpoints: endpoints(&server), built_in: Some(client.clone()) };
        let pending = oauth::begin(&config.endpoints, &client.id).unwrap();
        assert!(pending.url.contains("client_id=boxbox.apps.googleusercontent.com"));
        let browser = consent(&pending.url);
        let kept = Mutex::new(Vec::new());
        let keep = |connection: &DriveConnection, secret: &str| {
            kept.lock().unwrap().push((connection.id.clone(), secret.to_string()));
            Ok(())
        };
        // Signed in before with another client: the same account keeps its connection.
        let saved = [DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "own-client".into() }];
        let (connection, api, drive) = sign_in(pending, &config, client, &saved, &AtomicBool::new(false), &keep).unwrap();
        browser.join().unwrap();
        assert_eq!(connection, DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "boxbox.apps.googleusercontent.com".into() });
        let kept = kept.into_inner().unwrap();
        let [(id, secret)] = kept.as_slice() else { panic!("kept once: {kept:?}") };
        assert_eq!(id, "drive-1");
        let secret: Saved = serde_json::from_str(secret).unwrap();
        assert_eq!((secret.refresh_token.as_str(), secret.client_secret.as_str()), ("refresh-1", "boxbox-secret"));
        assert_eq!((drive.name.as_str(), drive.free_bytes), (MY_DRIVE, 990));
        assert_eq!(api.identity(), ProviderId::GoogleDrive { connection: "drive-1".into() });
        assert_eq!(server.lines().iter().map(|line| line.split('?').next().unwrap().to_string()).collect::<Vec<_>>(), ["POST /token", "GET /drive/v3/about"], "the first access token is used, not refreshed");
    }

    #[test]
    fn a_sign_in_the_keyring_cannot_keep_is_revoked() {
        let server = google();
        let client = Client { id: "own".into(), secret: "own-secret".into() };
        let config = OAuthConfig { endpoints: endpoints(&server), built_in: None };
        let pending = oauth::begin(&config.endpoints, &client.id).unwrap();
        let browser = consent(&pending.url);
        let error = sign_in(pending, &config, client, &[], &AtomicBool::new(false), &|_, _| anyhow::bail!("no keyring service is running")).err().unwrap();
        browser.join().unwrap();
        assert_eq!(error.to_string(), "no keyring service is running");
        server.with_requests(|requests| {
            assert_eq!(requests.iter().map(|request| request.path()).collect::<Vec<_>>(), ["/token", "/revoke"]);
            assert_eq!(requests[1].form("token").as_deref(), Some("refresh-1"));
        });
    }
}
