//! S3-compatible buckets added on this computer. The secret access key stays
//! in the keyring, and every request goes from this computer to the storage
//! provider: nothing passes through a BoxBox server. Reading the keyring and
//! asking the bucket block, so they run off the UI thread. Each bucket has
//! one `Api`, which every pane, place and transfer shares, until Remove
//! stops it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use gpui::Context;

use crate::api::bucket::{root_prefix, ROOT};
use crate::api::{Api, ProviderId};
use crate::s3::service::{endpoint_url, Kind};
use crate::s3::{Client, Keys, Service};
use crate::secrets::Owner;
use crate::settings_state::{valid_access_key_id, validate_bucket_folder, BucketConnection, BucketDialog, BucketTest, SettingsDialog};
use crate::ui::SettingsField;
use crate::workspace::pending_open::PendingOpen;
use crate::workspace::{SettingsSection, Workspace};

/// A bucket's tooltip and route line.
pub(crate) const ROUTE: &str = "This computer connects to your storage provider directly.";
const NO_KEY: &str = "The secret access key is not saved on this computer. Open the bucket to enter it again.";

pub(crate) enum BucketState {
    /// Reading its key and asking the bucket.
    Checking(Attempt),
    Connected(Arc<Api>),
    /// Its key is read, but the bucket refused or did not answer. It still
    /// opens, and says why there; Refresh asks again.
    Unreachable { api: Arc<Api>, reason: String },
    /// No secret is kept for it here; opening it asks for the secret again.
    NoKey(String),
}

/// One check of a bucket, or one test in the dialog. Its answer counts only
/// while nothing newer has started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Attempt(u64);

/// Where each bucket's secret is kept: the system keyring, or a test's stand-in.
pub(crate) trait BucketKeyring: Send + Sync {
    fn store(&self, connection: &BucketConnection, secret: &str) -> Result<()>;
    fn lookup(&self, id: &str) -> Result<Option<String>>;
    fn delete(&self, id: &str) -> Result<()>;
}

struct SystemKeyring;

impl BucketKeyring for SystemKeyring {
    fn store(&self, connection: &BucketConnection, secret: &str) -> Result<()> {
        crate::secrets::store(Owner::Bucket(&connection.id), &format!("BoxBox bucket “{}”", connection.label()), secret)
    }

    fn lookup(&self, id: &str) -> Result<Option<String>> {
        crate::secrets::lookup(Owner::Bucket(id))
    }

    fn delete(&self, id: &str) -> Result<()> {
        crate::secrets::delete(Owner::Bucket(id))
    }
}

pub(crate) struct Buckets {
    states: HashMap<String, BucketState>,
    /// The client of each bucket's one `Api`, which Remove ends.
    clients: HashMap<String, Client>,
    /// Buckets whose Refresh waits on the provider, by the attempt that counts.
    refreshing: HashMap<String, Attempt>,
    pub(crate) keyring: Arc<dyn BucketKeyring>,
    /// The newest Save of each bucket, the only one that may keep its
    /// secret. Remove withdraws it.
    saves: Arc<Mutex<HashMap<String, Attempt>>>,
    /// Held across each keyring write and deletion, so a removal's deletion
    /// comes after a save's write.
    keyring_turn: Arc<Mutex<()>>,
    attempts: u64,
}

impl Default for Buckets {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
            clients: HashMap::new(),
            refreshing: HashMap::new(),
            keyring: Arc::new(SystemKeyring),
            saves: Arc::default(),
            keyring_turn: Arc::default(),
            attempts: 0,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Buckets {
    pub(crate) fn state(&self, id: &str) -> Option<&BucketState> {
        self.states.get(id)
    }

    /// Whether any bucket is being checked.
    pub(crate) fn busy(&self) -> bool {
        !self.refreshing.is_empty() || self.states.values().any(|state| matches!(state, BucketState::Checking(_)))
    }

    fn attempt(&mut self) -> Attempt {
        self.attempts += 1;
        Attempt(self.attempts)
    }

    /// Makes `client` the one the bucket's `Api` sends with. One it replaces stops.
    fn link(&mut self, id: &str, client: Client) {
        if let Some(replaced) = self.clients.insert(id.to_string(), client) {
            replaced.end();
        }
    }

    /// Whether the Save `attempt` of bucket `id` is its newest, which then ends.
    fn finish_save(&self, id: &str, attempt: Attempt) -> bool {
        let mut saves = lock(&self.saves);
        let newest = saves.get(id) == Some(&attempt);
        if newest {
            saves.remove(id);
        }
        newest
    }

    /// Forgets bucket `id` here. Its `Api` refuses from now on without a
    /// request, wherever it is still held, and a Save under way keeps nothing.
    fn end(&mut self, id: &str) {
        self.states.remove(id);
        self.refreshing.remove(id);
        lock(&self.saves).remove(id);
        if let Some(client) = self.clients.remove(id) {
            client.end();
        }
    }
}

/// The provider for a saved bucket and its secret.
pub(crate) fn bucket_api(connection: &BucketConnection, secret: String) -> Result<(Client, Api), String> {
    let client = Client::new(connection.service.bucket(&connection.bucket)?, Keys { id: connection.access_key_id.clone(), secret });
    Ok((client.clone(), Api::bucket(connection.id.clone(), client, &connection.folder)))
}

/// What a check found.
enum Checked {
    Connected(Client, Api),
    Unreachable(Client, Api, String),
    NoKey(String),
}

/// Reads the bucket's secret from the keyring and lists one key with it.
fn check(connection: &BucketConnection, keyring: &dyn BucketKeyring) -> Checked {
    let secret = match keyring.lookup(&connection.id) {
        Ok(Some(secret)) => secret,
        Ok(None) => return Checked::NoKey(NO_KEY.into()),
        Err(error) => return Checked::NoKey(format!("The keyring could not be read: {error:#}")),
    };
    let (client, api) = match bucket_api(connection, secret) {
        Ok(made) => made,
        Err(reason) => return Checked::NoKey(reason),
    };
    match client.check(&root_prefix(&connection.folder)) {
        Ok(()) => Checked::Connected(client, api),
        Err(error) => Checked::Unreachable(client, api, format!("{error:#}")),
    }
}

impl Workspace {
    /// Checks every saved bucket in the background.
    pub(crate) fn connect_buckets(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.buckets.clone() {
            self.check_bucket(connection, cx);
        }
    }

    /// Refresh on the Overview asks every bucket again: one whose key is
    /// read with the `Api` it has, the rest from the keyring. A bucket
    /// being saved waits for its Save.
    pub(crate) fn refresh_buckets(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.buckets.clone() {
            let linked = match (self.buckets.states.get(&connection.id), self.buckets.clients.get(&connection.id)) {
                (Some(BucketState::Connected(api) | BucketState::Unreachable { api, .. }), Some(client)) => Some((api.clone(), client.clone())),
                _ => None,
            };
            match linked {
                Some((api, client)) => self.recheck_bucket(connection, api, client, cx),
                None if matches!(self.buckets.states.get(&connection.id), Some(BucketState::Checking(_))) || lock(&self.buckets.saves).contains_key(&connection.id) => {}
                None => self.check_bucket(connection, cx),
            }
        }
    }

    /// Lists one key with the bucket's own client, and says what it found
    /// on the same `Api`, so the panes showing it stay current.
    fn recheck_bucket(&mut self, connection: BucketConnection, api: Arc<Api>, client: Client, cx: &mut Context<Self>) {
        if self.buckets.refreshing.contains_key(&connection.id) {
            return;
        }
        let attempt = self.buckets.attempt();
        self.buckets.refreshing.insert(connection.id.clone(), attempt);
        cx.notify();
        let (id, prefix) = (connection.id, root_prefix(&connection.folder));
        cx.spawn(async move |this, cx| {
            let checked = cx.background_executor().spawn(async move { client.check(&prefix).map_err(|error| format!("{error:#}")) }).await;
            this.update(cx, |this, cx| {
                if this.buckets.refreshing.get(&id) != Some(&attempt) {
                    return;
                }
                this.buckets.refreshing.remove(&id);
                // Removed, or saved again, since.
                if matches!(this.buckets.states.get(&id), Some(BucketState::Connected(now) | BucketState::Unreachable { api: now, .. }) if Arc::ptr_eq(now, &api)) {
                    let state = match checked {
                        Ok(()) => BucketState::Connected(api),
                        Err(reason) => BucketState::Unreachable { api, reason },
                    };
                    this.buckets.states.insert(id, state);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn check_bucket(&mut self, connection: BucketConnection, cx: &mut Context<Self>) {
        let attempt = self.buckets.attempt();
        self.buckets.states.insert(connection.id.clone(), BucketState::Checking(attempt));
        cx.notify();
        let keyring = self.buckets.keyring.clone();
        cx.spawn(async move |this, cx| {
            let checking = connection.clone();
            let checked = cx.background_executor().spawn(async move { check(&checking, keyring.as_ref()) }).await;
            this.update(cx, |this, cx| this.bucket_checked(connection, attempt, checked, cx)).ok();
        })
        .detach();
    }

    fn bucket_checked(&mut self, connection: BucketConnection, attempt: Attempt, checked: Checked, cx: &mut Context<Self>) {
        // Removed, or added again, since.
        if !matches!(self.buckets.states.get(&connection.id), Some(BucketState::Checking(current)) if *current == attempt) {
            return;
        }
        let waiting = self.pending_opens.take_bucket(&connection.id);
        let state = match checked {
            Checked::Connected(client, api) => {
                self.buckets.link(&connection.id, client);
                BucketState::Connected(Arc::new(api))
            }
            Checked::Unreachable(client, api, reason) => {
                self.buckets.link(&connection.id, client);
                BucketState::Unreachable { api: Arc::new(api), reason }
            }
            Checked::NoKey(reason) => {
                if !waiting.is_empty() {
                    self.open_bucket_dialog(Some(&connection), Some(reason.clone()), cx);
                }
                BucketState::NoKey(reason)
            }
        };
        if let BucketState::Connected(api) | BucketState::Unreachable { api, .. } = &state {
            for pane in waiting {
                self.navigate_to(pane, api.clone(), ROOT.to_string(), cx);
            }
        }
        self.buckets.states.insert(connection.id, state);
        cx.notify();
    }

    /// Opens the bucket in the active pane: now once its key is read, else
    /// when it is. One without a key asks for it.
    pub(crate) fn open_bucket(&mut self, connection: BucketConnection, cx: &mut Context<Self>) {
        match self.buckets.states.get(&connection.id) {
            Some(BucketState::Connected(api) | BucketState::Unreachable { api, .. }) => {
                let api = api.clone();
                self.settings_open = false;
                self.settings_panel.dialog = None;
                self.navigate_to(self.active_pane, api, ROOT.to_string(), cx);
            }
            Some(BucketState::Checking(_)) => {
                self.settings_open = false;
                self.settings_panel.dialog = None;
                self.pending_opens.wait(self.active_pane, PendingOpen::Bucket { id: connection.id });
                cx.notify();
            }
            Some(BucketState::NoKey(reason)) => {
                let reason = reason.clone();
                self.open_bucket_dialog(Some(&connection), Some(reason), cx);
            }
            None => {
                self.settings_open = false;
                self.settings_panel.dialog = None;
                self.pending_opens.wait(self.active_pane, PendingOpen::Bucket { id: connection.id.clone() });
                self.check_bucket(connection, cx);
            }
        }
    }

    /// Settings → Connections, at the bucket dialog: empty, or filled in
    /// from a saved bucket whose secret is entered again.
    pub(crate) fn open_bucket_dialog(&mut self, saved: Option<&BucketConnection>, reason: Option<String>, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_section = SettingsSection::Connections;
        let service = saved.map(|saved| saved.service.clone());
        let (endpoint, account, region) = match &service {
            Some(Service::Aws { region } | Service::Backblaze { region } | Service::Wasabi { region }) => (String::new(), String::new(), region.clone()),
            Some(Service::R2 { account_id }) => (String::new(), account_id.clone(), String::new()),
            Some(Service::Other { endpoint, region }) => (endpoint.clone(), String::new(), region.clone()),
            None => Default::default(),
        };
        let kind = service.as_ref().map_or(Kind::Aws, Service::kind);
        let text = |read: fn(&BucketConnection) -> &String| saved.map(read).cloned().unwrap_or_default();
        let fields = [
            (SettingsField::BucketEndpoint, endpoint),
            (SettingsField::BucketAccount, account),
            (SettingsField::BucketRegion, region),
            (SettingsField::BucketName, text(|saved| &saved.bucket)),
            (SettingsField::BucketKeyId, text(|saved| &saved.access_key_id)),
            (SettingsField::BucketSecret, String::new()),
            (SettingsField::BucketFolder, text(|saved| &saved.folder)),
        ];
        // The first field the provider asks for takes the focus.
        let first = fields.iter().position(|(field, _)| *field == first_field(kind)).unwrap_or(0);
        let mut ordered = fields.to_vec();
        ordered.rotate_left(first);
        let dialog = BucketDialog { service: kind, editing: saved.map(|saved| saved.id.clone()), test: BucketTest::Idle };
        self.open_settings_dialog(SettingsDialog::Bucket(dialog), &ordered, cx);
        self.settings_panel.error = reason;
    }

    /// The provider picked in the dialog; a test from before no longer
    /// holds. A Save under way keeps the provider it tested, so its picker
    /// is disabled, and picking the provider shown changes nothing.
    pub(crate) fn choose_bucket_service(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(SettingsDialog::Bucket(dialog)) = &mut self.settings_panel.dialog else { return };
        if dialog.service == kind || dialog.test.saving() {
            return;
        }
        dialog.service = kind;
        dialog.test = BucketTest::Idle;
        self.pending_field_focus = Some(first_field(kind));
        self.settings_panel.error = None;
        cx.notify();
    }

    /// The dialog's bucket and secret, checked; the error is what it shows.
    fn bucket_draft(&self, kind: Kind, editing: Option<String>, cx: &Context<Self>) -> Result<(BucketConnection, String), String> {
        let text = |field| self.settings_field(field).read(cx).text().trim().to_string();
        let region = text(SettingsField::BucketRegion).to_ascii_lowercase();
        let service = match kind {
            Kind::Aws => Service::Aws { region },
            Kind::R2 => Service::R2 { account_id: text(SettingsField::BucketAccount).to_ascii_lowercase() },
            Kind::Backblaze => Service::Backblaze { region },
            Kind::Wasabi => Service::Wasabi { region },
            Kind::Other => Service::Other { endpoint: endpoint_url(&text(SettingsField::BucketEndpoint))?, region },
        };
        let bucket = text(SettingsField::BucketName);
        service.bucket(&bucket)?;
        let access_key_id = text(SettingsField::BucketKeyId);
        if !valid_access_key_id(&access_key_id) {
            return Err("Enter the access key ID.".into());
        }
        let secret = text(SettingsField::BucketSecret);
        if secret.is_empty() || secret.len() > 256 || secret.chars().any(char::is_control) {
            return Err("Enter the secret access key.".into());
        }
        let folder = text(SettingsField::BucketFolder).trim_matches('/').to_string();
        validate_bucket_folder(&folder)?;
        let id = editing.unwrap_or_else(crate::settings_state::new_connection_id);
        Ok((BucketConnection { id, service, bucket, folder, access_key_id }, secret))
    }

    /// Typing in the dialog: a test of the values before no longer holds. A
    /// Save under way goes on with the values it tested.
    pub(crate) fn bucket_field_changed(&mut self, cx: &mut Context<Self>) {
        let Some(SettingsDialog::Bucket(dialog)) = &mut self.settings_panel.dialog else { return };
        match dialog.test {
            BucketTest::Idle | BucketTest::Running { saving: true, .. } => return,
            BucketTest::Failed => self.settings_panel.error = None,
            BucketTest::Running { saving: false, .. } | BucketTest::Passed => {}
        }
        dialog.test = BucketTest::Idle;
        cx.notify();
    }

    /// Tests the dialog's bucket off the UI thread; with `saving`, a bucket
    /// that passes is kept and opens, unless it was removed or saved again
    /// meanwhile.
    pub(crate) fn test_bucket(&mut self, saving: bool, cx: &mut Context<Self>) {
        let Some(SettingsDialog::Bucket(dialog)) = &self.settings_panel.dialog else { return };
        if matches!(dialog.test, BucketTest::Running { .. }) {
            return;
        }
        let (connection, secret) = match self.bucket_draft(dialog.service, dialog.editing.clone(), cx) {
            Ok(draft) => draft,
            Err(reason) => {
                self.settings_panel.error = Some(reason);
                cx.notify();
                return;
            }
        };
        let attempt = self.buckets.attempt();
        if let Some(SettingsDialog::Bucket(dialog)) = &mut self.settings_panel.dialog {
            dialog.test = BucketTest::Running { attempt: attempt.0, saving };
        }
        if saving {
            lock(&self.buckets.saves).insert(connection.id.clone(), attempt);
        }
        self.settings_panel.error = None;
        cx.notify();
        let (keyring, saves, turn) = (self.buckets.keyring.clone(), self.buckets.saves.clone(), self.buckets.keyring_turn.clone());
        cx.spawn(async move |this, cx| {
            let testing = connection.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (client, api) = bucket_api(&testing, secret.clone())?;
                    client.check(&root_prefix(&testing.folder)).map_err(|error| format!("{error:#}"))?;
                    if saving {
                        let _turn = lock(&turn);
                        if lock(&saves).get(&testing.id) != Some(&attempt) {
                            return Ok(None);
                        }
                        keyring.store(&testing, &secret).map_err(|error| format!("BoxBox could not keep the secret access key in the keyring: {error:#}"))?;
                    }
                    Ok::<_, String>(Some((client, api)))
                })
                .await;
            this.update(cx, |this, cx| this.bucket_tested(connection, attempt, saving, result, cx)).ok();
        })
        .detach();
    }

    /// What a test found: the bucket's client and `Api`, or `None` for a
    /// Save that a removal or a newer Save overtook, which kept nothing.
    fn bucket_tested(&mut self, connection: BucketConnection, attempt: Attempt, saving: bool, result: Result<Option<(Client, Api)>, String>, cx: &mut Context<Self>) {
        // Removed or saved again since: whatever it found is out of date.
        if saving && !self.buckets.finish_save(&connection.id, attempt) {
            return;
        }
        let shown = matches!(&self.settings_panel.dialog, Some(SettingsDialog::Bucket(dialog)) if matches!(dialog.test, BucketTest::Running { attempt: running, .. } if running == attempt.0));
        let passed = result.is_ok();
        match result {
            // The keyring holds the secret, so the bucket is kept even if the dialog has gone.
            Ok(Some((client, api))) if saving => {
                match self.desktop_settings.buckets.iter_mut().find(|saved| saved.id == connection.id) {
                    Some(saved) => *saved = connection.clone(),
                    None => self.desktop_settings.buckets.push(connection.clone()),
                }
                self.save_desktop_settings(cx);
                self.buckets.link(&connection.id, client);
                let api = Arc::new(api);
                self.buckets.states.insert(connection.id.clone(), BucketState::Connected(api.clone()));
                if shown {
                    self.settings_open = false;
                    self.settings_panel.dialog = None;
                    self.navigate_to(self.active_pane, api, ROOT.to_string(), cx);
                }
            }
            Ok(_) => {}
            Err(reason) if shown => self.settings_panel.error = Some(reason),
            Err(_) => {}
        }
        if let Some(SettingsDialog::Bucket(dialog)) = self.settings_panel.dialog.as_mut().filter(|_| shown) {
            dialog.test = if passed { BucketTest::Passed } else { BucketTest::Failed };
        }
        cx.notify();
    }

    /// Forgets a bucket on this computer: its `Api` stops wherever it is
    /// held (a cut waiting to be pasted, Undo, a transfer under way), its
    /// panes leave, its places leave every pane's history, and the keyring
    /// drops its secret, after any Save's write. The files stay in the bucket.
    pub(crate) fn remove_bucket(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.desktop_settings.buckets.iter().position(|saved| saved.id == id) else { return };
        let connection = self.desktop_settings.buckets.remove(index);
        self.save_desktop_settings(cx);
        self.buckets.end(id);
        self.pending_opens.take_bucket(id);
        self.leave_provider(&ProviderId::Bucket { connection: connection.id.clone() }, cx);
        let (keyring, turn) = (self.buckets.keyring.clone(), self.buckets.keyring_turn.clone());
        cx.spawn(async move |this, cx| {
            let (id, label) = (connection.id.clone(), connection.label());
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _turn = lock(&turn);
                    keyring.delete(&id)
                })
                .await;
            if let Err(error) = result {
                this.update(cx, |this, cx| {
                    this.settings_panel.error = Some(format!("Removed {label} from BoxBox, but its secret access key is still in the keyring: {error:#}"));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}

/// The field each provider asks for first.
pub(crate) fn first_field(kind: Kind) -> SettingsField {
    match kind {
        Kind::Aws | Kind::Backblaze | Kind::Wasabi => SettingsField::BucketRegion,
        Kind::R2 => SettingsField::BucketAccount,
        Kind::Other => SettingsField::BucketEndpoint,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;

    /// The keyring, faked: what it holds, and each store and delete.
    #[derive(Default)]
    pub(crate) struct FakeKeyring {
        pub items: Mutex<HashMap<String, String>>,
        pub log: Mutex<Vec<String>>,
    }

    impl BucketKeyring for FakeKeyring {
        fn store(&self, connection: &BucketConnection, secret: &str) -> Result<()> {
            self.log.lock().unwrap().push(format!("store {}", connection.id));
            self.items.lock().unwrap().insert(connection.id.clone(), secret.into());
            Ok(())
        }

        fn lookup(&self, id: &str) -> Result<Option<String>> {
            Ok(self.items.lock().unwrap().get(id).cloned())
        }

        fn delete(&self, id: &str) -> Result<()> {
            self.log.lock().unwrap().push(format!("delete {id}"));
            self.items.lock().unwrap().remove(id);
            Ok(())
        }
    }
}
