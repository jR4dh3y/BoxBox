//! Google Drive accounts signed in on this computer. Nothing passes through
//! a BoxBox server: the refresh token and the client secret stay in the
//! keyring, the access token in memory, and every request goes to Google.
//! Signing in and connecting block (a browser, HTTP, a keyring unlock
//! prompt), so they run off the UI thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result};
use gpui::Context;
use serde::{Deserialize, Serialize};

use crate::api::drive::MY_DRIVE;
use crate::api::{Api, DriveStats, ProviderId};
use crate::google::oauth;
use crate::google::session::{Credentials, Session};
use crate::google::{Client, Endpoints, Refused};
use crate::rclone::detect::Remote;
use crate::secrets::Owner;
use crate::settings_state::{DriveConnection, GoogleSignIn, SettingsDialog, SignInCancel};
use crate::workspace::pending_open::PendingOpen;
use crate::workspace::transfers::Asked;
use crate::workspace::{PaneTarget, SettingsSection, Workspace};

/// The tooltip and detail line of a direct connection.
pub(crate) const DIRECT_ROUTE: &str = "This computer connects to Google. Your home server can be offline.";
pub(crate) const DIRECT_LABEL: &str = "Google Drive · Direct";

pub(crate) enum DriveState {
    Connecting(Attempt),
    /// `drive` is My Drive's space, once Google has reported it.
    Ready { api: Arc<Api>, drive: Option<DriveStats> },
    /// No sign-in is saved here, or Google refused it; signing in again fixes both.
    SignedOut(String),
    Offline(String),
}

/// One connect from the keyring, or one sign-in through the browser. A
/// connect's answer counts only while the account is still connecting with
/// it: a sign-in or Disconnect since replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Attempt(u64);

/// A sign-in through the browser, from Google's consent page until the
/// keyring holds it, as the window and the thread that runs it share it.
#[derive(Default)]
struct SigningIn {
    /// The accounts disconnected since it began, by address. A sign-in for
    /// one of them is not kept.
    disconnected: Mutex<HashSet<String>>,
}

impl SigningIn {
    fn voided_for(&self, email: &str) -> bool {
        self.disconnected.lock().unwrap_or_else(PoisonError::into_inner).contains(email)
    }
}

/// What a sign-in's thread tells the window.
enum Signing {
    /// Google granted it for `email`. The thread keeps it in the keyring
    /// once `go` names the account's connection.
    Granted { email: String, go: async_channel::Sender<String> },
    Ended(Result<Option<SignedIn>>),
}

/// A granted sign-in in line for the keyring.
struct Turn {
    attempt: Attempt,
    email: String,
    go: async_channel::Sender<String>,
}

/// Where each account's sign-in is kept: the system keyring, or a test's stand-in.
pub(crate) trait Keyring: Send + Sync {
    fn store(&self, connection: &DriveConnection, secret: &str) -> Result<()>;
    fn lookup(&self, id: &str) -> Result<Option<String>>;
    fn delete(&self, id: &str) -> Result<()>;
}

struct SystemKeyring;

impl Keyring for SystemKeyring {
    fn store(&self, connection: &DriveConnection, secret: &str) -> Result<()> {
        crate::secrets::store(Owner::GoogleDrive(&connection.id), &format!("BoxBox Google Drive “{}”", connection.account_email), secret)
    }

    fn lookup(&self, id: &str) -> Result<Option<String>> {
        crate::secrets::lookup(Owner::GoogleDrive(id))
    }

    fn delete(&self, id: &str) -> Result<()> {
        crate::secrets::delete(Owner::GoogleDrive(id))
    }
}

/// How sign-in reaches Google, BoxBox's own OAuth client when this build was
/// given one, and where sign-ins are kept. Tests inject all three.
#[derive(Clone)]
pub(crate) struct OAuthConfig {
    pub endpoints: Endpoints,
    pub built_in: Option<Client>,
    pub keyring: Arc<dyn Keyring>,
}

impl Default for OAuthConfig {
    fn default() -> Self {
        Self { endpoints: Endpoints::google(), built_in: built_in_client(), keyring: Arc::new(SystemKeyring) }
    }
}

/// BoxBox's own "Desktop app" client, compiled in by release builds.
fn built_in_client() -> Option<Client> {
    match (option_env!("BOXBOX_GOOGLE_CLIENT_ID"), option_env!("BOXBOX_GOOGLE_CLIENT_SECRET")) {
        (Some(id), Some(secret)) if !id.is_empty() && !secret.is_empty() => Some(Client { id: id.into(), secret: secret.into() }),
        _ => None,
    }
}

pub(crate) struct GoogleDrives {
    states: HashMap<String, DriveState>,
    /// Each account's one sign-in, which every `Api` made for it shares.
    sessions: HashMap<String, Arc<Session>>,
    /// Sessions currently checking a saved sign-in from the keyring, so
    /// Disconnect can end one before its next request.
    connecting: HashMap<String, Arc<Session>>,
    /// The accounts Google stopped accepting, by id, from whichever thread heard it.
    refused: (async_channel::Sender<String>, async_channel::Receiver<String>),
    pub(crate) config: OAuthConfig,
    /// Accounts whose space Refresh asked for and has not arrived. One at a
    /// time per account, so an older answer cannot land after a newer one.
    refreshing: HashSet<String>,
    /// Sign-ins through the browser that have not finished.
    signing_in: HashMap<Attempt, Arc<SigningIn>>,
    /// Granted sign-ins by the connection they are kept under, oldest first.
    /// The first is going into the keyring, and each of the others goes when
    /// the one before it is done, so the keyring ends with the newest.
    keeping: HashMap<String, VecDeque<Turn>>,
    attempts: u64,
}

impl Default for GoogleDrives {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
            sessions: HashMap::new(),
            connecting: HashMap::new(),
            refused: async_channel::unbounded(),
            config: OAuthConfig::default(),
            refreshing: HashSet::new(),
            signing_in: HashMap::new(),
            keeping: HashMap::new(),
            attempts: 0,
        }
    }
}

impl GoogleDrives {
    pub fn state(&self, id: &str) -> Option<&DriveState> {
        self.states.get(id)
    }

    /// Whether any account is connecting or reporting its space again.
    pub fn busy(&self) -> bool {
        !self.refreshing.is_empty() || self.states.values().any(|state| matches!(state, DriveState::Connecting(_)))
    }

    /// Whether Connect Google Drive is offered outside Settings: a person can
    /// finish it with clicks alone, because this build has BoxBox's own
    /// client or rclone on this computer has `remotes` not in BoxBox yet.
    pub fn connect_offered(&self, remotes: &[Remote]) -> bool {
        self.config.built_in.is_some() || !remotes.is_empty()
    }
    /// The OAuth client an account is signed in with, while it is.
    pub(super) fn client(&self, id: &str) -> Option<Client> {
        self.sessions.get(id).and_then(|session| session.client())
    }
    /// An account's sign-in, made on first use. It tells the window when
    /// Google stops accepting it.
    pub(super) fn session(&mut self, id: &str) -> Arc<Session> {
        let (endpoints, refused) = (self.config.endpoints.clone(), self.refused.0.clone());
        let session = self.sessions.entry(id.to_string()).or_insert_with(|| {
            let id = id.to_string();
            Arc::new(Session::new(endpoints, move || {
                let _ = refused.try_send(id.clone());
            }))
        });
        session.clone()
    }

    /// Forgets an account here. Every `Api` made for it refuses from now on
    /// without a request, wherever it is still held. Returns the refresh
    /// token the session held, for Google to revoke.
    fn end(&mut self, id: &str) -> Option<String> {
        self.states.remove(id);
        self.refreshing.remove(id);
        // Sign-ins still in line for its keyring entry end without it.
        self.keeping.remove(id);
        let pending = self.connecting.remove(id).and_then(|session| session.end()).map(|credentials| credentials.refresh_token);
        let active = self.sessions.remove(id).and_then(|session| session.end()).map(|credentials| credentials.refresh_token);
        active.or(pending)
    }

    pub(super) fn attempt(&mut self) -> Attempt {
        self.attempts += 1;
        Attempt(self.attempts)
    }

    /// No sign-in still running keeps `email`: it was disconnected.
    fn void_sign_ins(&mut self, email: &str) {
        for signing_in in self.signing_in.values() {
            signing_in.disconnected.lock().unwrap_or_else(PoisonError::into_inner).insert(email.to_string());
        }
    }

    /// Puts a sign-in Google granted for `email` in line for the keyring,
    /// under the account's connection: the saved one, or the one an earlier
    /// sign-in for it is being kept under. So one account is saved once.
    pub(super) fn queue_keep(&mut self, attempt: Attempt, email: String, go: async_channel::Sender<String>, saved: &[DriveConnection]) {
        let known = saved.iter().find(|saved| saved.account_email == email).map(|saved| saved.id.clone());
        let keeping = || self.keeping.iter().find(|(_, turns)| turns.iter().any(|turn| turn.email == email)).map(|(id, _)| id.clone());
        let id = known.or_else(keeping).unwrap_or_else(crate::settings_state::new_connection_id);
        let turns = self.keeping.entry(id.clone()).or_default();
        turns.push_back(Turn { attempt, email, go });
        if turns.len() == 1 {
            // A thread that has ended needs no turn.
            let _ = turns[0].go.try_send(id);
        }
    }

    /// A sign-in's turn at the keyring is over: the next for its account goes.
    pub(super) fn end_turn(&mut self, attempt: Attempt) {
        let Some(id) = self.keeping.iter().find(|(_, turns)| turns.front().is_some_and(|turn| turn.attempt == attempt)).map(|(id, _)| id.clone()) else { return };
        let Some(turns) = self.keeping.get_mut(&id) else { return };
        turns.pop_front();
        if turns.is_empty() {
            self.keeping.remove(&id);
        } else {
            let _ = turns[0].go.try_send(id);
        }
    }

    /// Granted sign-ins in line for the keyring.
    #[cfg(test)]
    pub fn keeping(&self) -> usize {
        self.keeping.values().map(VecDeque::len).sum()
    }

    #[cfg(test)]
    pub fn set(&mut self, id: &str, state: DriveState) {
        self.states.insert(id.to_string(), state);
    }

    /// What a finished sign-in leaves, with an access token the fakes accept,
    /// so a test can start on My Drive.
    #[cfg(test)]
    pub fn test_sign_in(&mut self, account: &DriveConnection) -> Arc<Api> {
        self.test_sign_in_as(account, crate::google::Scope::Read)
    }

    /// As `test_sign_in`, with `scope`.
    #[cfg(test)]
    pub fn test_sign_in_as(&mut self, account: &DriveConnection, scope: crate::google::Scope) -> Arc<Api> {
        let access = oauth::AccessToken::test("token", scope);
        let session = self.session(&account.id);
        session.sign_in(Credentials { client: Client { id: account.client_id.clone(), secret: "secret".into() }, refresh_token: "refresh".into(), access: Some(access) });
        Arc::new(drive_api(account, session))
    }
}

/// What the keyring holds for one connection.
#[derive(Serialize, Deserialize)]
pub(super) struct Saved {
    pub(super) refresh_token: String,
    pub(super) client_secret: String,
}

enum Connected {
    /// The sign-in the keyring holds works; the account's session has not taken it yet.
    Ready(Box<Credentials>, DriveStats),
    SignedOut(String),
}

/// The provider for a signed-in account, on Drive's own API.
pub(crate) fn drive_api(connection: &DriveConnection, session: Arc<Session>) -> Api {
    Api::google_drive(connection.id.clone(), connection.account_email.clone(), Box::new(crate::google::drive::DriveV3::new(session)))
}

/// My Drive's size and use, which also proves the sign-in works.
fn my_drive(api: &Api) -> Result<DriveStats> {
    api.drives()?.into_iter().next().context("Google Drive listed no drive")
}

/// Reads the sign-in the keyring holds and asks for My Drive with it, on a
/// session of its own: the account's session takes it only if nothing
/// newer came while this waited on the keyring and Google.
fn connect(connection: &DriveConnection, trying: Arc<Session>, keyring: &dyn Keyring) -> Result<Connected> {
    let Some(saved) = keyring.lookup(&connection.id)? else {
        return Ok(Connected::SignedOut(format!("This computer is not signed in to {} any more.", connection.account_email)));
    };
    let saved: Saved = serde_json::from_str(&saved).context("the keyring holds a Google sign-in BoxBox cannot read")?;
    trying.sign_in(Credentials { client: Client { id: connection.client_id.clone(), secret: saved.client_secret }, refresh_token: saved.refresh_token, access: None });
    match my_drive(&drive_api(connection, trying.clone())) {
        Ok(drive) => Ok(Connected::Ready(Box::new(trying.end().context("Google accepted a sign-in BoxBox then lost")?), drive)),
        Err(error) => match error.downcast_ref::<Refused>() {
            Some(Refused(message)) => Ok(Connected::SignedOut(message.clone())),
            None => Err(error),
        },
    }
}

/// A sign-in the keyring now holds, and the account it is for.
struct SignedIn {
    connection: DriveConnection,
    credentials: Credentials,
}

/// Finishes a sign-in the browser is showing and keeps it in the keyring,
/// under the connection id `connection` gives for the account once the
/// window has kept its earlier sign-ins. Every request to Google comes
/// before that, so nothing can fail between keeping the secret and saving
/// the account. An account signed in before keeps its connection, now with
/// this client. `None` when it was cancelled while Google traded the code,
/// or its account was disconnected before the keyring took it, or the
/// window has gone: Google is asked to revoke it and the keyring is not touched.
fn sign_in(
    pending: oauth::Pending,
    config: &OAuthConfig,
    client: Client,
    cancel: &AtomicBool,
    signing_in: &SigningIn,
    connection: impl FnOnce(&str) -> Option<String>,
) -> Result<Option<SignedIn>> {
    let grant = pending.finish(&config.endpoints, &client, cancel, oauth::SIGN_IN_TIMEOUT)?;
    let still_wanted = || !cancel.load(Ordering::Relaxed) && !signing_in.voided_for(&grant.email);
    let id = if still_wanted() { connection(&grant.email) } else { None };
    // Cancelled or disconnected while it waited its turn, too.
    let Some(id) = id.filter(|_| still_wanted()) else {
        if let Err(revoked) = oauth::revoke(&config.endpoints, &grant.refresh_token) {
            log::info!("Google did not revoke the sign-in nobody wanted any more: {revoked:#}");
        }
        return Ok(None);
    };
    let connection = DriveConnection { id, account_email: grant.email, client_id: client.id.clone() };
    let secret = serde_json::to_string(&Saved { refresh_token: grant.refresh_token.clone(), client_secret: client.secret.clone() })?;
    if let Err(error) = config.keyring.store(&connection, &secret) {
        // A sign-in BoxBox cannot keep must not stay valid at Google.
        if let Err(revoked) = oauth::revoke(&config.endpoints, &grant.refresh_token) {
            log::info!("Google did not revoke the sign-in BoxBox could not keep: {revoked:#}");
        }
        return Err(error);
    }
    Ok(Some(SignedIn { connection, credentials: Credentials { client, refresh_token: grant.refresh_token, access: Some(grant.access) } }))
}

/// Asks Google to forget this computer's sign-in, then drops it from the
/// keyring. Google may be unreachable, so only the keyring has to succeed.
/// `held` is the refresh token the session had, if it had one.
pub(super) fn forget(connection: &DriveConnection, endpoints: &Endpoints, keyring: &dyn Keyring, held: Option<String>) -> Result<()> {
    let refresh_token = match held {
        Some(token) => Some(token),
        None => match keyring.lookup(&connection.id)?.map(|saved| serde_json::from_str::<Saved>(&saved)) {
            Some(Ok(saved)) => Some(saved.refresh_token),
            Some(Err(error)) => {
                log::info!("the keyring's Google sign-in is unreadable: {error}");
                None
            }
            None => None,
        },
    };
    if let Some(token) = refresh_token {
        if let Err(error) = oauth::revoke(endpoints, &token) {
            log::info!("Google did not revoke {}: {error:#}", connection.account_email);
        }
    }
    keyring.delete(&connection.id)
}

impl Workspace {
    /// Connects every saved Google account in the background, and listens
    /// for Google to stop accepting one while it is in use.
    pub(crate) fn connect_google_drives(&mut self, cx: &mut Context<Self>) {
        let refused = self.google_drives.refused.1.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(id) = refused.recv().await {
                if this.update(cx, |this, cx| this.google_sign_in_refused(&id, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        for connection in self.desktop_settings.google_drives.clone() {
            self.connect_google_drive(connection, cx);
        }
    }

    /// Google refused a listing, a lookup or the space of an account that
    /// was signed in: the sidebar says it is signed out, and opening it
    /// offers to sign in again.
    fn google_sign_in_refused(&mut self, id: &str, cx: &mut Context<Self>) {
        // Signed in again, or disconnected, since.
        let Some(reason) = self.google_drives.sessions.get(id).and_then(|session| session.refusal()) else { return };
        if matches!(self.google_drives.states.get(id), Some(DriveState::Ready { .. } | DriveState::Offline(_))) {
            self.google_drives.states.insert(id.to_string(), DriveState::SignedOut(reason));
            cx.notify();
        }
    }

    fn connect_google_drive(&mut self, connection: DriveConnection, cx: &mut Context<Self>) {
        if let Some(DriveState::Connecting(_)) = self.google_drives.states.get(&connection.id) {
            return;
        }
        let attempt = self.google_drives.attempt();
        let (endpoints, keyring) = (self.google_drives.config.endpoints.clone(), self.google_drives.config.keyring.clone());
        let trying = Arc::new(Session::new(endpoints, || {}));
        if let Some(previous) = self.google_drives.connecting.insert(connection.id.clone(), trying.clone()) {
            previous.end();
        }
        self.google_drives.states.insert(connection.id.clone(), DriveState::Connecting(attempt));
        cx.notify();
        // Its own thread: a keyring unlock prompt waits as long as the person
        // takes, which must not hold one of the executor's few threads.
        let (sender, answer) = async_channel::bounded(1);
        let connecting = connection.clone();
        let started = std::thread::Builder::new().name("google connect".into()).spawn(move || {
            let _ = sender.send_blocking(connect(&connecting, trying, keyring.as_ref()));
        });
        if let Err(error) = started {
            self.google_drive_connected(connection, attempt, Err(error.into()), cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.recv().await else { return };
            this.update(cx, |this, cx| this.google_drive_connected(connection, attempt, result, cx)).ok();
        })
        .detach();
    }

    fn google_drive_connected(&mut self, connection: DriveConnection, attempt: Attempt, result: Result<Connected>, cx: &mut Context<Self>) {
        // Disconnected or signed in since: what it read from the keyring may
        // be an earlier sign-in, with an earlier client, so none of it is used.
        if !matches!(self.google_drives.states.get(&connection.id), Some(DriveState::Connecting(current)) if *current == attempt) {
            return;
        }
        self.google_drives.connecting.remove(&connection.id);
        let waiting = self.pending_opens.take_google_drive(&connection.id);
        let state = match result {
            Ok(Connected::Ready(credentials, drive)) => {
                if let Some(previous) = self.google_drives.connecting.remove(&connection.id) {
                    previous.end();
                }
                // Every `Api` made for the account before sends with this sign-in too.
                let session = self.google_drives.session(&connection.id);
                session.sign_in(*credentials);
                let api = Arc::new(drive_api(&connection, session));
                for pane in waiting {
                    self.navigate_to(pane, api.clone(), MY_DRIVE.to_string(), cx);
                }
                DriveState::Ready { api, drive: Some(drive) }
            }
            Ok(Connected::SignedOut(reason)) => {
                if !waiting.is_empty() {
                    self.open_google_sign_in(Some(reason.clone()), cx);
                }
                DriveState::SignedOut(reason)
            }
            Err(error) => {
                let message = format!("{error:#}");
                if !waiting.is_empty() {
                    self.report(Err(format!("Could not open Google Drive for {}: {message}", connection.account_email)), cx);
                }
                DriveState::Offline(message)
            }
        };
        self.google_drives.states.insert(connection.id, state);
        cx.notify();
    }

    /// Opens My Drive in the active pane: now when Google has answered, else
    /// once it does, unless the pane goes elsewhere first. A sign-in Google
    /// refused asks to sign in again.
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
                // Signing in opens My Drive here, so nothing the pane waited for does.
                self.pending_opens.forget(self.active_pane);
                self.open_google_sign_in(Some(reason), cx);
            }
            Some(DriveState::Connecting(_)) => self.pending_opens.wait(self.active_pane, PendingOpen::GoogleDrive { connection: connection.id }),
            Some(DriveState::Offline(_)) | None => {
                self.pending_opens.wait(self.active_pane, PendingOpen::GoogleDrive { connection: connection.id.clone() });
                self.google_drives.states.remove(&connection.id);
                self.connect_google_drive(connection, cx);
            }
        }
    }

    /// Settings → Connections, at the Google Drive sign-in, which also lists
    /// the Google Drives rclone on this computer has.
    pub(crate) fn open_google_sign_in(&mut self, reason: Option<String>, cx: &mut Context<Self>) {
        self.look_for_rclone(cx);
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
        let pending = match oauth::begin(&config.endpoints, &client.id, oauth::Consent::Read) {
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
        let attempt = self.google_drives.attempt();
        let signing_in = Arc::new(SigningIn::default());
        self.google_drives.signing_in.insert(attempt, signing_in.clone());
        // Its own thread: the browser and a keyring unlock prompt wait as long
        // as the person takes, which must not hold one of the executor's few threads.
        let (sender, finished) = async_channel::unbounded();
        let waiting = cancel.clone();
        let started = std::thread::Builder::new().name("google sign-in".into()).spawn(move || {
            // The window names the account's connection when its turn at the keyring comes.
            let connection = |email: &str| {
                let (go, turn) = async_channel::bounded(1);
                sender.send_blocking(Signing::Granted { email: email.to_string(), go }).ok()?;
                turn.recv_blocking().ok()
            };
            let ended = sign_in(pending, &config, client, &waiting, &signing_in, connection);
            let _ = sender.send_blocking(Signing::Ended(ended));
        });
        if let Err(error) = started {
            self.google_drives.signing_in.remove(&attempt);
            self.settings_panel.error = Some(format!("Could not start signing in: {error}"));
            self.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced }));
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(signing) = finished.recv().await {
                let cancel = cancel.clone();
                let applied = this.update(cx, |this, cx| match signing {
                    Signing::Granted { email, go } => this.google_drives.queue_keep(attempt, email, go, &this.desktop_settings.google_drives),
                    Signing::Ended(result) => this.signed_in(attempt, cancel, advanced, result, cx),
                });
                if applied.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn signed_in(&mut self, attempt: Attempt, cancel: Arc<AtomicBool>, advanced: bool, result: Result<Option<SignedIn>>, cx: &mut Context<Self>) {
        let signing_in = self.google_drives.signing_in.remove(&attempt);
        // Kept, or not: the account's next sign-in goes into the keyring now.
        self.google_drives.end_turn(attempt);
        let waiting = matches!(&self.settings_panel.dialog, Some(SettingsDialog::GoogleDrive(GoogleSignIn::Waiting(SignInCancel(shown)))) if Arc::ptr_eq(shown, &cancel));
        let result = match result {
            // Disconnected while the keyring took it: dropped again, at Google too.
            Ok(Some(SignedIn { connection, credentials })) if signing_in.as_deref().is_some_and(|signing_in| signing_in.voided_for(&connection.account_email)) => {
                let (endpoints, keyring) = (self.google_drives.config.endpoints.clone(), self.google_drives.config.keyring.clone());
                cx.background_executor()
                    .spawn(async move {
                        if let Err(error) = forget(&connection, &endpoints, keyring.as_ref(), Some(credentials.refresh_token)) {
                            log::info!("could not drop the sign-in of disconnected {}: {error:#}", connection.account_email);
                        }
                    })
                    .detach();
                Ok(None)
            }
            result => result,
        };
        match result {
            // Cancelled, or its account disconnected, so not kept.
            Ok(None) => {
                if waiting {
                    self.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced }));
                }
            }
            // The keyring holds it, so the account is saved now, whatever Google says next.
            Ok(Some(SignedIn { connection, credentials })) => {
                match self.desktop_settings.google_drives.iter_mut().find(|saved| saved.id == connection.id) {
                    Some(saved) => *saved = connection.clone(),
                    None => self.desktop_settings.google_drives.push(connection.clone()),
                }
                self.save_desktop_settings(cx);
                if let Some(previous) = self.google_drives.connecting.remove(&connection.id) {
                    previous.end();
                }
                // Every `Api` made for the account before sends with this sign-in too.
                let session = self.google_drives.session(&connection.id);
                session.sign_in(credentials);
                let api = Arc::new(drive_api(&connection, session));
                self.google_drives.states.insert(connection.id.clone(), DriveState::Ready { api: api.clone(), drive: None });
                // Signed in after all, but the user has moved on: it waits in the sidebar.
                if waiting {
                    self.settings_open = false;
                    self.settings_panel.dialog = None;
                    self.navigate_to(self.active_pane, api, MY_DRIVE.to_string(), cx);
                }
                self.refresh_google_space(connection.id, cx);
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

    /// Refresh on the Overview: each signed-in account reports its space
    /// again, and one Google could not be reached for is tried from scratch.
    /// Signing in again is left to the person.
    pub(crate) fn refresh_google_drives(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.google_drives.clone() {
            match self.google_drives.states.get(&connection.id) {
                Some(DriveState::Ready { .. }) => self.refresh_google_space(connection.id, cx),
                Some(DriveState::Offline(_)) | None => self.connect_google_drive(connection, cx),
                Some(DriveState::Connecting(_) | DriveState::SignedOut(_)) => {}
            }
        }
    }

    /// Asks Google for a signed-in account's space, off the UI thread. A
    /// failure keeps the space last shown, which is only for display; a
    /// refused sign-in signs the account out.
    fn refresh_google_space(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(DriveState::Ready { api, .. }) = self.google_drives.states.get(&id) else { return };
        let api = api.clone();
        if !self.google_drives.refreshing.insert(id.clone()) {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asking = api.clone();
            let result = cx.background_executor().spawn(async move { my_drive(&asking) }).await;
            this.update(cx, |this, cx| {
                this.google_drives.refreshing.remove(&id);
                cx.notify();
                // Disconnected, signed out, or signed in again meanwhile.
                let current = matches!(this.google_drives.states.get(&id), Some(DriveState::Ready { api: now, .. }) if Arc::ptr_eq(now, &api));
                if !current {
                    return;
                }
                let state = match result {
                    Ok(space) => DriveState::Ready { api, drive: Some(space) },
                    Err(error) => match error.downcast_ref::<Refused>() {
                        Some(Refused(reason)) => DriveState::SignedOut(reason.clone()),
                        None => {
                            log::info!("Google Drive did not report its space: {error:#}");
                            return;
                        }
                    },
                };
                this.google_drives.states.insert(id, state);
            })
            .ok();
        })
        .detach();
    }

    /// Forgets an account on this computer. Every `Api` made for it stops at
    /// once, even if Google cannot be reached to revoke the sign-in, and the
    /// account leaves every pane; then Google revokes it and the keyring drops it.
    pub(crate) fn disconnect_google_drive(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.desktop_settings.google_drives.iter().position(|saved| saved.id == id) else { return };
        let connection = self.desktop_settings.google_drives.remove(index);
        self.save_desktop_settings(cx);
        self.google_drives.void_sign_ins(&connection.account_email);
        let held = self.google_drives.end(id);
        self.pending_opens.take_google_drive(id);
        self.questions.retain(|asked| !matches!(asked, Asked::AddFiles(adding) if adding.account.id == id));
        self.leave_provider(&ProviderId::GoogleDrive { connection: connection.id.clone() }, cx);
        let (endpoints, keyring) = (self.google_drives.config.endpoints.clone(), self.google_drives.config.keyring.clone());
        cx.spawn(async move |this, cx| {
            let account = connection.account_email.clone();
            let result = cx.background_executor().spawn(async move { forget(&connection, &endpoints, keyring.as_ref(), held) }).await;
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

    /// Takes a provider out of the window: its panes go to the Overview, its
    /// places leave every pane's Back and Forward, and what shows its items closes.
    pub(super) fn leave_provider(&mut self, provider: &ProviderId, cx: &mut Context<Self>) {
        let on = |api: &Api| api.identity() == *provider;
        let inside: Vec<PaneTarget> = self.tabs.iter().chain(self.split_panes.values()).filter(|pane| on(&pane.api)).map(|pane| PaneTarget(pane.id)).collect();
        for target in &inside {
            self.navigate_in(*target, String::new(), cx);
        }
        for pane in self.tabs.iter_mut().chain(self.split_panes.values_mut()) {
            pane.forget_places(|place| on(&place.api));
        }
        if self.quick_look.as_ref().is_some_and(|look| look.read(cx).provider() == *provider) {
            self.drop_quick_look(cx);
        }
        if self.properties.as_ref().is_some_and(|properties| properties.provider == *provider) {
            self.properties = None;
        }
        if self.context_menu.as_ref().is_some_and(|menu| inside.contains(&PaneTarget(menu.target_id))) {
            self.context_menu = None;
        }
        if self.history_menu.as_ref().is_some_and(|menu| inside.contains(&menu.target) || menu.places.iter().any(|place| on(&place.api))) {
            self.history_menu = None;
        }
        cx.notify();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read as _, Write as _};
    use std::sync::{mpsc, Mutex};

    use super::*;
    use crate::google::fake::{FakeServer, Reply};

    /// An ID token naming ann@example.com.
    pub(crate) const ID_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJlbWFpbCI6ImFubkBleGFtcGxlLmNvbSJ9.sig";

    /// A store the faked keyring holds: its connection, and what lets it finish.
    pub(crate) type HeldStore = (String, mpsc::Sender<()>);

    /// The keyring, faked: what it holds, and each store and delete.
    #[derive(Default)]
    pub(crate) struct FakeKeyring {
        pub items: Mutex<HashMap<String, String>>,
        /// `store <id>` and `delete <id>`, oldest first.
        pub log: Mutex<Vec<String>>,
        /// Refuses to store, as with no keyring service running.
        pub locked: bool,
        /// The next lookup of this id sends here what lets it finish, then
        /// waits for it, as an unlock prompt might.
        pub stall: Mutex<Option<(String, mpsc::Sender<mpsc::Sender<()>>)>>,
        /// Each store sends its connection here, then waits until the test
        /// lets it finish, as an unlock prompt might.
        pub held: Mutex<Option<mpsc::Sender<HeldStore>>>,
    }

    /// Waits until the test lets a held lookup or store finish.
    fn hold(send: impl FnOnce(mpsc::Sender<()>)) {
        let (release, released) = mpsc::channel();
        send(release);
        released.recv_timeout(std::time::Duration::from_secs(10)).expect("the test let the keyring finish");
    }

    impl Keyring for FakeKeyring {
        fn store(&self, connection: &DriveConnection, secret: &str) -> Result<()> {
            anyhow::ensure!(!self.locked, "no keyring service is running");
            let held = self.held.lock().unwrap().clone();
            if let Some(test) = held {
                hold(|release| test.send((connection.id.clone(), release)).unwrap());
            }
            self.log.lock().unwrap().push(format!("store {}", connection.id));
            self.items.lock().unwrap().insert(connection.id.clone(), secret.into());
            Ok(())
        }

        fn lookup(&self, id: &str) -> Result<Option<String>> {
            let found = self.items.lock().unwrap().get(id).cloned();
            let stalled = self.stall.lock().unwrap().take_if(|(stalled, _)| stalled == id);
            if let Some((_, test)) = stalled {
                hold(|release| test.send(release).unwrap());
            }
            Ok(found)
        }

        fn delete(&self, id: &str) -> Result<()> {
            self.log.lock().unwrap().push(format!("delete {id}"));
            self.items.lock().unwrap().remove(id);
            Ok(())
        }
    }

    impl FakeKeyring {
        /// The refresh token and client secret kept for a connection.
        pub(crate) fn kept(&self, id: &str) -> Option<(String, String)> {
            let saved: Saved = serde_json::from_str(self.items.lock().unwrap().get(id)?).unwrap();
            Some((saved.refresh_token, saved.client_secret))
        }
    }

    /// Google, faked: a code trades for tokens naming ann@example.com, and
    /// nothing else is answered.
    pub(crate) fn google() -> FakeServer {
        FakeServer::start(|request| match request.path() {
            "/token" if request.form("code").as_deref() == Some("the-code") => Reply::json(format!(
                r#"{{"access_token":"access-1","expires_in":3600,"refresh_token":"refresh-1","scope":"openid https://www.googleapis.com/auth/drive.readonly","id_token":"{ID_TOKEN}"}}"#
            )),
            "/revoke" => Reply::json("{}"),
            _ => Reply::status(400, r#"{"error":"invalid_request"}"#),
        })
    }

    pub(crate) fn endpoints(server: &FakeServer) -> Endpoints {
        Endpoints::fake(&server.url)
    }

    /// The browser: Google sends it back to the redirect with a code.
    pub(crate) fn consent(url: &str) -> std::thread::JoinHandle<()> {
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
    fn a_sign_in_is_kept_before_drive_is_asked_anything() {
        let server = google();
        let client = Client { id: "boxbox.apps.googleusercontent.com".into(), secret: "boxbox-secret".into() };
        let keyring = Arc::new(FakeKeyring::default());
        let config = OAuthConfig { endpoints: endpoints(&server), built_in: Some(client.clone()), keyring: keyring.clone() };
        let pending = oauth::begin(&config.endpoints, &client.id, oauth::Consent::Read).unwrap();
        assert!(pending.url.contains("client_id=boxbox.apps.googleusercontent.com"));
        let browser = consent(&pending.url);
        // The window names the account's connection.
        let connection = |email: &str| {
            assert_eq!(email, "ann@example.com");
            Some("drive-1".to_string())
        };
        let SignedIn { connection, credentials } = sign_in(pending, &config, client, &AtomicBool::new(false), &SigningIn::default(), connection).unwrap().expect("kept");
        browser.join().unwrap();
        assert_eq!(connection, DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "boxbox.apps.googleusercontent.com".into() });
        assert_eq!(*keyring.log.lock().unwrap(), ["store drive-1"]);
        assert_eq!(keyring.kept("drive-1"), Some(("refresh-1".into(), "boxbox-secret".into())));
        assert_eq!((credentials.refresh_token.as_str(), credentials.access.map(|access| access.value).as_deref()), ("refresh-1", Some("access-1")));
        assert_eq!(server.lines(), ["POST /token"], "the code is traded, and nothing waits between the keyring and the settings");
    }

    #[test]
    fn a_sign_in_the_keyring_cannot_keep_is_revoked() {
        let server = google();
        let client = Client { id: "own".into(), secret: "own-secret".into() };
        let config = OAuthConfig { endpoints: endpoints(&server), built_in: None, keyring: Arc::new(FakeKeyring { locked: true, ..FakeKeyring::default() }) };
        let pending = oauth::begin(&config.endpoints, &client.id, oauth::Consent::Read).unwrap();
        let browser = consent(&pending.url);
        let error = sign_in(pending, &config, client, &AtomicBool::new(false), &SigningIn::default(), |_| Some("drive-1".into())).err().unwrap();
        browser.join().unwrap();
        assert_eq!(error.to_string(), "no keyring service is running");
        server.with_requests(|requests| {
            assert_eq!(requests.iter().map(|request| request.path()).collect::<Vec<_>>(), ["/token", "/revoke"]);
            assert_eq!(requests[1].form("token").as_deref(), Some("refresh-1"));
        });
    }

    #[test]
    fn a_sign_in_for_an_account_disconnected_meanwhile_is_revoked_and_not_kept() {
        let server = google();
        let client = Client { id: "own".into(), secret: "own-secret".into() };
        let keyring = Arc::new(FakeKeyring::default());
        let config = OAuthConfig { endpoints: endpoints(&server), built_in: None, keyring: keyring.clone() };
        let pending = oauth::begin(&config.endpoints, &client.id, oauth::Consent::Read).unwrap();
        let signing_in = SigningIn::default();
        signing_in.disconnected.lock().unwrap().insert("ann@example.com".into());
        let browser = consent(&pending.url);
        let connection = |_: &str| -> Option<String> { panic!("a disconnected account is not given a connection") };
        assert!(sign_in(pending, &config, client, &AtomicBool::new(false), &signing_in, connection).unwrap().is_none());
        browser.join().unwrap();
        assert!(keyring.log.lock().unwrap().is_empty(), "the keyring was not touched");
        server.with_requests(|requests| {
            assert_eq!(requests.iter().map(|request| request.path()).collect::<Vec<_>>(), ["/token", "/revoke"]);
            assert_eq!(requests[1].form("token").as_deref(), Some("refresh-1"), "the new grant is revoked");
        });
    }

    #[test]
    fn a_sign_in_whose_account_is_disconnected_while_it_waits_its_turn_is_revoked_and_not_kept() {
        let server = google();
        let client = Client { id: "own".into(), secret: "own-secret".into() };
        let keyring = Arc::new(FakeKeyring::default());
        let config = OAuthConfig { endpoints: endpoints(&server), built_in: None, keyring: keyring.clone() };
        let pending = oauth::begin(&config.endpoints, &client.id, oauth::Consent::Read).unwrap();
        let signing_in = SigningIn::default();
        let browser = consent(&pending.url);
        // An earlier sign-in for the account is in the keyring when Disconnect comes.
        let connection = |email: &str| {
            signing_in.disconnected.lock().unwrap().insert(email.into());
            Some("drive-1".to_string())
        };
        assert!(sign_in(pending, &config, client, &AtomicBool::new(false), &signing_in, connection).unwrap().is_none());
        browser.join().unwrap();
        assert!(keyring.log.lock().unwrap().is_empty(), "the keyring was not touched");
        assert_eq!(server.lines(), ["POST /token", "POST /revoke"]);
    }

    #[test]
    fn ending_a_pending_connect_stops_it_before_drive_about() {
        let (entered, waiting) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let released = std::sync::Mutex::new(released);
        let server = FakeServer::start(move |request| match request.path() {
            "/token" => {
                let _ = entered.send(());
                let _ = released.lock().unwrap().recv();
                Reply::json(r#"{"access_token":"access-new","expires_in":3600}"#)
            }
            "/drive/v3/about" => Reply::json(r#"{"storageQuota":{"limit":"1000","usage":"100"}}"#),
            _ => Reply::status(404, "{}"),
        });
        let connection = DriveConnection { id: "drive-1".into(), account_email: "ann@example.com".into(), client_id: "own".into() };
        let keyring = Arc::new(FakeKeyring::default());
        let saved = serde_json::to_string(&Saved { refresh_token: "refresh-1".into(), client_secret: "own-secret".into() }).unwrap();
        keyring.store(&connection, &saved).unwrap();
        let trying = Arc::new(Session::new(endpoints(&server), || {}));
        let mut drives = GoogleDrives::default();
        drives.connecting.insert(connection.id.clone(), trying.clone());
        let handle = {
            let connection = connection.clone();
            let keyring = keyring.clone();
            std::thread::spawn(move || connect(&connection, trying, keyring.as_ref()))
        };
        waiting.recv().unwrap();
        // Disconnect while `/token` is renewing: `trying` ends before `/drive/v3/about` can send.
        assert_eq!(drives.end(&connection.id).as_deref(), Some("refresh-1"));
        release.send(()).unwrap();
        assert!(handle.join().unwrap().is_err());
        assert_eq!(server.lines(), ["POST /token"], "no /drive/v3/about after Disconnect");
    }
}
