//! Paired BoxBox servers, whose drives sit beside this computer's in the
//! Overview and the sidebar. A server pairs with this computer once, by the
//! code its Settings → Account show; the credential it returns lives in the
//! keyring, under the saved connection's id. Connecting blocks (HTTP, D-Bus,
//! perhaps a keyring unlock prompt), so it runs off the UI thread.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use gpui::Context;

use crate::api::{Api, DriveStats, ProviderId, RemoteIdentity, Unauthorized};
use crate::secrets::Owner;
use crate::settings_state::{ServerConnection, SettingsDialog};
use crate::ui::SettingsField;
use crate::workspace::pending_open::PendingOpen;
use crate::workspace::{PaneTarget, SettingsSection, Workspace};

pub(crate) enum ServerState {
    Connecting { since: Instant },
    Ready { api: Arc<Api>, drives: Vec<DriveStats> },
    /// No credential, or the server refused it; a new pairing code fixes both.
    NeedsPairing(String),
    /// The server could not be reached or failed.
    Offline(String),
}

/// A server's drive as it was last seen: what the Overview and the sidebar
/// show of it while the server connects again, so they keep their places.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct RememberedDrive {
    pub name: String,
    pub label: Option<String>,
    pub device: Option<String>,
    pub fs_type: Option<String>,
}

impl RememberedDrive {
    fn of(drive: &DriveStats) -> Self {
        Self { name: drive.name.clone(), label: drive.label.clone(), device: drive.device.clone(), fs_type: drive.fs_type.clone() }
    }

    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

/// Each saved connection's drives as last seen, by its id.
pub(crate) type Remembered = HashMap<String, Vec<RememberedDrive>>;

/// Reads the drives remembered from the last run. Call off the UI thread; a
/// missing or unreadable file remembers nothing.
pub(crate) fn load_remembered() -> Remembered {
    let _span = crate::profile::span("load remembered drives");
    std::fs::read(crate::persist::SERVER_DRIVES.path()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Each saved connection's state, by its id.
#[derive(Default)]
pub(crate) struct Servers {
    states: HashMap<String, ServerState>,
    remembered: Remembered,
    /// Servers whose drive list Refresh asked for and has not arrived. One at a
    /// time per server, so an older answer cannot land after a newer one.
    refreshing: HashSet<String>,
    /// Signed-in remote account identity per server connection id (v0.7+).
    identities: HashMap<String, RemoteIdentity>,
    /// Effective access and direct share counts per server connection id (v0.7+).
    access_counts: HashMap<String, (usize, usize)>,
}

impl Servers {
    pub fn state(&self, id: &str) -> Option<&ServerState> {
        self.states.get(id)
    }

    pub fn identity(&self, id: &str) -> Option<&RemoteIdentity> {
        self.identities.get(id)
    }

    pub fn access_counts(&self, id: &str) -> Option<(usize, usize)> {
        self.access_counts.get(id).copied()
    }

    /// The drives a server had when last seen; empty when none are known.
    pub fn remembered(&self, id: &str) -> &[RememberedDrive] {
        self.remembered.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn set_remembered(&mut self, remembered: Remembered) {
        self.remembered = remembered;
    }

    /// Whether any server is connecting or listing its drives again.
    pub fn busy(&self) -> bool {
        !self.refreshing.is_empty() || self.states.values().any(|state| matches!(state, ServerState::Connecting { .. }))
    }

    #[cfg(test)]
    pub fn set(&mut self, id: &str, state: ServerState) {
        self.states.insert(id.to_string(), state);
    }
}

pub(crate) enum Connected {
    Ready(Arc<Api>, Vec<DriveStats>),
    NeedsPairing(String),
}

/// What the server lists among its paired clients.
fn client_name() -> String {
    #[cfg(windows)]
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    #[cfg(target_os = "linux")]
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").map(|name| name.trim().to_string()).unwrap_or_default();
    if host.is_empty() { format!("BoxBox for {}", if cfg!(windows) { "Windows" } else { "Linux" }) } else { format!("BoxBox on {host}") }
}

/// The saved connection with its keyring credential, and its drives once the server accepts it.
pub(crate) fn connect(connection: &ServerConnection) -> Result<Connected> {
    let Some(credential) = crate::secrets::lookup(Owner::Server(&connection.id))? else {
        return Ok(Connected::NeedsPairing("This computer is not paired with the server yet.".into()));
    };
    let api = Api::new(&connection.url, Some(credential));
    let drives = api.drives();
    listed(Arc::new(api), drives)
}

/// What a server's drive listing means: its drives, or a refused credential
/// that a new pairing fixes, or a failure.
fn listed(api: Arc<Api>, drives: Result<Vec<DriveStats>>) -> Result<Connected> {
    match drives {
        Ok(drives) => Ok(Connected::Ready(api, drives)),
        Err(error) => match error.downcast_ref::<Unauthorized>() {
            Some(Unauthorized(message)) => Ok(Connected::NeedsPairing(format!("The server no longer accepts this computer ({message}). Pair it again."))),
            None => Err(error),
        },
    }
}

/// Redeems a pairing code and keeps the credential in the keyring.
pub(crate) fn pair(connection: &ServerConnection, code: &str) -> Result<()> {
    let credential = Api::redeem(&connection.url, code.trim(), &client_name())?;
    crate::secrets::store(Owner::Server(&connection.id), &format!("BoxBox server “{}”", connection.name), &credential)
}

/// Asks the server to forget this computer, then drops the credential. The
/// server may be gone, so only the keyring has to succeed.
fn forget(connection: &ServerConnection) -> Result<()> {
    if let Some(credential) = crate::secrets::lookup(Owner::Server(&connection.id))? {
        if let Err(error) = Api::new(&connection.url, Some(credential)).revoke_self() {
            log::info!("{} did not revoke this computer: {error:#}", connection.url);
        }
    }
    crate::secrets::delete(Owner::Server(&connection.id))
}

impl Workspace {
    /// Connects every saved server in the background, so their drives appear
    /// once each answers.
    pub(crate) fn connect_servers(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.connections.clone() {
            self.connect_server(connection, false, cx);
        }
    }

    /// Opens a server's drive in the active pane: now when the server has
    /// answered, else as soon as it does. A server that failed is tried again.
    pub(crate) fn open_server_drive_when_ready(&mut self, connection: ServerConnection, drive: Option<String>, cx: &mut Context<Self>) {
        if let Some(ServerState::Ready { api, drives }) = self.servers.states.get(&connection.id) {
            let drive = drive.or_else(|| drives.first().map(|drive| drive.name.clone())).unwrap_or_default();
            self.open_server_drive(self.active_pane, api.clone(), drive, cx);
            return;
        }
        self.pending_opens.wait(self.active_pane, PendingOpen::ServerDrive { server: connection.id.clone(), drive });
        cx.notify();
        self.connect_server(connection, false, cx);
    }

    /// Connects a saved server. When `open`, the user asked for it: its first
    /// drive opens, or Settings asks for a pairing code, or the failure shows.
    pub(crate) fn connect_server(&mut self, connection: ServerConnection, open: bool, cx: &mut Context<Self>) {
        if open {
            self.open_server_drive_when_ready(connection, None, cx);
            return;
        }
        if let Some(ServerState::Connecting { .. }) = self.servers.states.get(&connection.id) {
            return;
        }
        self.servers.states.insert(connection.id.clone(), ServerState::Connecting { since: Instant::now() });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let connecting = connection.clone();
            let result = cx.background_executor().spawn(async move { connect(&connecting) }).await;
            this.update(cx, |this, cx| this.connected(connection, result, cx)).ok();
        })
        .detach();
    }

    /// A server answered, or failed to. A drive a pane still waits for opens
    /// now; a failure one was waiting on is shown.
    fn connected(&mut self, connection: ServerConnection, result: Result<Connected>, cx: &mut Context<Self>) {
        // Removed while it connected.
        if !self.desktop_settings.connections.iter().any(|saved| saved.id == connection.id) {
            self.servers.states.remove(&connection.id);
            return;
        }
        let waiting = self.pending_opens.take_server_drives(&connection.id);
        let state = match result {
            Ok(Connected::Ready(api, drives)) => {
                self.remember(&connection.id, &drives, cx);
                for (pane, drive) in waiting {
                    // A remembered drive the server no longer has opens its first.
                    let drive = drive.filter(|path| drives.iter().any(|drive| path.split('/').next() == Some(drive.name.as_str())));
                    let drive = drive.or_else(|| drives.first().map(|drive| drive.name.clone())).unwrap_or_default();
                    self.open_server_drive(pane, api.clone(), drive, cx);
                }
                ServerState::Ready { api, drives }
            }
            Ok(Connected::NeedsPairing(reason)) => {
                // Immediately drop any open panes and shelved items for this revoked server
                // while leaving local OS and independent cloud connections intact.
                self.servers.identities.remove(&connection.id);
                self.servers.access_counts.remove(&connection.id);
                self.leave_server(&connection, cx);
                if !waiting.is_empty() {
                    self.ask_to_pair(connection.clone(), reason.clone(), cx);
                }
                ServerState::NeedsPairing(reason)
            }
            Err(error) => {
                let message = format!("{error:#}");
                if !waiting.is_empty() {
                    let shown = format!("Could not open {}: {message}", connection.name);
                    match self.settings_open {
                        true => self.settings_panel.error = Some(shown),
                        false => self.report(Err(shown), cx),
                    }
                }
                ServerState::Offline(message)
            }
        };
        self.servers.states.insert(connection.id, state);
        cx.notify();
    }

    /// Lists every server's drives again, as Refresh on the Overview asks: a
    /// connected server keeps its `Api`, which open panes compare by identity;
    /// one that failed or needs pairing is tried from scratch.
    pub(crate) fn refresh_servers(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.connections.clone() {
            let api = match self.servers.states.get(&connection.id) {
                Some(ServerState::Connecting { .. }) => continue,
                Some(ServerState::Ready { .. }) if self.servers.refreshing.contains(&connection.id) => continue,
                Some(ServerState::Ready { api, .. }) => api.clone(),
                _ => {
                    self.servers.states.remove(&connection.id);
                    self.connect_server(connection, false, cx);
                    continue;
                }
            };
            self.servers.refreshing.insert(connection.id.clone());
            cx.spawn(async move |this, cx| {
                let listing = api.clone();
                let result = cx.background_executor().spawn(async move { listing.drives() }).await;
                this.update(cx, |this, cx| {
                    this.servers.refreshing.remove(&connection.id);
                    cx.notify();
                    // Removed, or reconnected with another credential, meanwhile.
                    let current = matches!(this.servers.states.get(&connection.id), Some(ServerState::Ready { api: now, .. }) if Arc::ptr_eq(now, &api));
                    if !current {
                        return;
                    }
                    this.connected(connection, listed(api, result), cx);
                })
                .ok();
            })
            .detach();
        }
    }

    /// What `connect` gives when the server lists `drives`, without the network.
    #[cfg(test)]
    pub(crate) fn server_answered(&mut self, connection: ServerConnection, api: Arc<Api>, drives: Vec<DriveStats>, cx: &mut Context<Self>) {
        self.connected(connection, Ok(Connected::Ready(api, drives)), cx);
    }

    /// Keeps the drives a server just listed for the next start-up, when they
    /// changed. Only a server that answered is remembered, never a failure.
    pub(crate) fn remember(&mut self, id: &str, drives: &[DriveStats], cx: &mut Context<Self>) {
        let drives: Vec<_> = drives.iter().map(RememberedDrive::of).collect();
        if self.servers.remembered.get(id) == Some(&drives) {
            return;
        }
        self.servers.remembered.insert(id.to_string(), drives);
        self.save_remembered(cx);
    }

    fn save_remembered(&self, cx: &mut Context<Self>) {
        let Ok(bytes) = serde_json::to_vec(&self.servers.remembered) else { return };
        self.persist(&crate::persist::SERVER_DRIVES, bytes, cx, |_, result, _| {
            if let Err(error) = result {
                log::debug!("{error}");
            }
        });
    }

    /// Connects again from scratch, as after pairing gave a new credential.
    pub(crate) fn reconnect_server(&mut self, connection: ServerConnection, open: bool, cx: &mut Context<Self>) {
        self.servers.states.remove(&connection.id);
        self.connect_server(connection, open, cx);
    }

    /// Opens a server's drive in a pane, closing Settings if it was the way there.
    pub(crate) fn open_server_drive(&mut self, target: PaneTarget, api: Arc<Api>, drive: String, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.settings_panel.dialog = None;
        self.navigate_to(target, api, drive, cx);
    }

    /// Settings, at the pairing dialog, which is where codes are entered.
    pub(crate) fn ask_to_pair(&mut self, connection: ServerConnection, reason: String, cx: &mut Context<Self>) {
        self.starting_point = None;
        self.settings_open = true;
        self.settings_section = SettingsSection::Connections;
        self.open_settings_dialog(SettingsDialog::Pair { connection, reason }, &[(SettingsField::Code, String::new())], cx);
    }

    /// Sends every pane on this server back to the Overview and clears its shelved items.
    /// By address, not by `Api`: after a failed refresh or a new pairing, open panes hold an `Api`
    /// the server's state no longer has. Local OS and independent cloud credentials stay untouched.
    pub(crate) fn leave_server(&mut self, connection: &ServerConnection, cx: &mut Context<Self>) {
        let server = Api::new(&connection.url, None).identity();
        if server == (ProviderId::Server { url: String::new() }) {
            return;
        }
        self.shelf.clear_provider(&server);
        if self.trash_provider.as_ref().is_some_and(|api| api.identity() == server) {
            self.trash_open = false;
            self.trash_provider = None;
            self.trash = super::Load::Loading;
        }
        let inside: Vec<_> = self.tabs.iter().chain(self.split_panes.values()).filter(|pane| pane.api.identity() == server).map(|pane| super::PaneTarget(pane.id)).collect();
        for target in inside {
            self.navigate_in(target, String::new(), cx);
        }
    }

    /// Loads signed-in identity and access counts for one explicitly chosen ready server.
    pub(crate) fn check_server_identity(&mut self, connection: ServerConnection, cx: &mut Context<Self>) {
        let Some(ServerState::Ready { api, .. }) = self.servers.states.get(&connection.id) else {
            return;
        };
        let api = api.clone();
        self.load_server_identity(connection.id, api, cx);
    }

    /// Opportunistically loads the signed-in identity, effective access count, and
    /// Shared-with-me count from a connected v0.7+ BoxBox server off the UI thread.
    fn load_server_identity(&mut self, connection_id: String, api: Arc<Api>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    let identity = api.remote_identity().ok().flatten();
                    let access_len = api.my_access().map(|v| v.len()).unwrap_or(0);
                    let shared_len = api.shared_with_me().map(|v| v.len()).unwrap_or(0);
                    (identity, (access_len, shared_len))
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(identity) = fetched.0 {
                    this.servers.identities.insert(connection_id.clone(), identity);
                    this.servers.access_counts.insert(connection_id, fetched.1);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Triggers an atomic storage rescan on a connected BoxBox server (owner only) and refreshes its drives.
    pub(crate) fn rescan_server(&mut self, connection: ServerConnection, cx: &mut Context<Self>) {
        let Some(ServerState::Ready { api, .. }) = self.servers.states.get(&connection.id) else {
            return;
        };
        let api = api.clone();
        let name = connection.name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api.rescan_storage() }).await;
            this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.notify(crate::components::ToastKind::Success, format!("Rescanned storage on {name}"), cx);
                    this.refresh_servers(cx);
                }
                Err(error) => {
                    this.report(Err(format!("Could not rescan {name}: {error:#}")), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn forget_server(&mut self, connection: ServerConnection, cx: &mut Context<Self>) {
        if self.servers.remembered.remove(&connection.id).is_some() {
            self.save_remembered(cx);
        }
        self.servers.states.remove(&connection.id);
        self.servers.identities.remove(&connection.id);
        self.servers.access_counts.remove(&connection.id);
        self.pending_opens.take_server_drives(&connection.id);
        self.leave_server(&connection, cx);
        cx.spawn(async move |this, cx| {
            let name = connection.name.clone();
            let result = cx.background_executor().spawn(async move { forget(&connection) }).await;
            if let Err(error) = result {
                this.update(cx, |this, cx| {
                    this.settings_panel.error = Some(format!("Removed {name}, but its credential is still in the keyring: {error:#}"));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}
