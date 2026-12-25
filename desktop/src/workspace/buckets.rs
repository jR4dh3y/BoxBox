//! S3-compatible buckets added on this computer. The secret access key stays
//! in the keyring, and every request goes from this computer to the storage
//! provider: nothing passes through a BoxBox server. Reading the keyring and
//! asking the bucket block, so they run off the UI thread.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use gpui::Context;

use crate::api::bucket::{root_prefix, ROOT};
use crate::api::{Api, ProviderId};
use crate::s3::service::{endpoint_url, Kind};
use crate::s3::{Client, Keys, Service};
use crate::secrets::Owner;
use crate::settings_state::{valid_access_key_id, validate_bucket_folder, BucketConnection, BucketDialog, BucketTest, SettingsDialog};
use crate::ui::SettingsField;
use crate::workspace::{PaneTarget, SettingsSection, Workspace};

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
    pub(crate) keyring: Arc<dyn BucketKeyring>,
    /// A bucket opened while it was being checked, and the pane it opens in.
    wanted: Option<(String, PaneTarget)>,
    attempts: u64,
}

impl Default for Buckets {
    fn default() -> Self {
        Self { states: HashMap::new(), keyring: Arc::new(SystemKeyring), wanted: None, attempts: 0 }
    }
}

impl Buckets {
    pub(crate) fn state(&self, id: &str) -> Option<&BucketState> {
        self.states.get(id)
    }

    /// Whether any bucket is being checked.
    pub(crate) fn busy(&self) -> bool {
        self.states.values().any(|state| matches!(state, BucketState::Checking(_)))
    }

    /// Drops a waiting open: the user went elsewhere.
    pub(crate) fn forget_wanted(&mut self) {
        self.wanted = None;
    }

    fn attempt(&mut self) -> Attempt {
        self.attempts += 1;
        Attempt(self.attempts)
    }
}

/// The provider for a saved bucket and its secret.
pub(crate) fn bucket_api(connection: &BucketConnection, secret: String) -> Result<(Client, Api), String> {
    let client = Client::new(connection.service.bucket(&connection.bucket)?, Keys { id: connection.access_key_id.clone(), secret });
    Ok((client.clone(), Api::bucket(connection.id.clone(), client, &connection.folder)))
}

/// What a check found.
enum Checked {
    Connected(Api),
    Unreachable(Api, String),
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
        Ok(()) => Checked::Connected(api),
        Err(error) => Checked::Unreachable(api, format!("{error:#}")),
    }
}

impl Workspace {
    /// Checks every saved bucket in the background.
    pub(crate) fn connect_buckets(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.buckets.clone() {
            self.check_bucket(connection, cx);
        }
    }

    /// Refresh on the Overview asks every bucket again.
    pub(crate) fn refresh_buckets(&mut self, cx: &mut Context<Self>) {
        for connection in self.desktop_settings.buckets.clone() {
            if !matches!(self.buckets.states.get(&connection.id), Some(BucketState::Checking(_))) {
                self.check_bucket(connection, cx);
            }
        }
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
        let wanted = self.buckets.wanted.take_if(|(id, _)| *id == connection.id).map(|(_, pane)| pane);
        let state = match checked {
            Checked::Connected(api) => BucketState::Connected(Arc::new(api)),
            Checked::Unreachable(api, reason) => BucketState::Unreachable { api: Arc::new(api), reason },
            Checked::NoKey(reason) => {
                if wanted.is_some() {
                    self.open_bucket_dialog(Some(&connection), Some(reason.clone()), cx);
                }
                BucketState::NoKey(reason)
            }
        };
        if let (Some(pane), BucketState::Connected(api) | BucketState::Unreachable { api, .. }) = (wanted, &state) {
            self.navigate_to(pane, api.clone(), ROOT.to_string(), cx);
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
            Some(BucketState::Checking(_)) => self.buckets.wanted = Some((connection.id, self.active_pane)),
            Some(BucketState::NoKey(reason)) => {
                let reason = reason.clone();
                self.open_bucket_dialog(Some(&connection), Some(reason), cx);
            }
            None => {
                self.buckets.wanted = Some((connection.id.clone(), self.active_pane));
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

    /// The provider picked in the dialog; a test from before no longer holds.
    pub(crate) fn choose_bucket_service(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if let Some(SettingsDialog::Bucket(dialog)) = &mut self.settings_panel.dialog {
            dialog.service = kind;
            dialog.test = BucketTest::Idle;
            self.pending_field_focus = Some(first_field(kind));
        }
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

    /// Tests the dialog's bucket off the UI thread; with `saving`, a bucket
    /// that passes is kept and opens.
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
            dialog.test = BucketTest::Running { attempt: attempt.0 };
        }
        self.settings_panel.error = None;
        cx.notify();
        let keyring = self.buckets.keyring.clone();
        cx.spawn(async move |this, cx| {
            let testing = connection.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (client, api) = bucket_api(&testing, secret.clone())?;
                    client.check(&root_prefix(&testing.folder)).map_err(|error| format!("{error:#}"))?;
                    if saving {
                        keyring.store(&testing, &secret).map_err(|error| format!("BoxBox could not keep the secret access key in the keyring: {error:#}"))?;
                    }
                    Ok::<_, String>(api)
                })
                .await;
            this.update(cx, |this, cx| this.bucket_tested(connection, attempt, saving, result, cx)).ok();
        })
        .detach();
    }

    fn bucket_tested(&mut self, connection: BucketConnection, attempt: Attempt, saving: bool, result: Result<Api, String>, cx: &mut Context<Self>) {
        let shown = matches!(&self.settings_panel.dialog, Some(SettingsDialog::Bucket(dialog)) if matches!(dialog.test, BucketTest::Running { attempt: running } if running == attempt.0));
        let passed = result.is_ok();
        match result {
            // The keyring holds the secret, so the bucket is kept even if the dialog has gone.
            Ok(api) if saving => {
                match self.desktop_settings.buckets.iter_mut().find(|saved| saved.id == connection.id) {
                    Some(saved) => *saved = connection.clone(),
                    None => self.desktop_settings.buckets.push(connection.clone()),
                }
                self.save_desktop_settings(cx);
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

    /// Forgets a bucket on this computer: its panes leave, its places leave
    /// every pane's history, and the keyring drops its secret. The files stay
    /// in the bucket.
    pub(crate) fn remove_bucket(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.desktop_settings.buckets.iter().position(|saved| saved.id == id) else { return };
        let connection = self.desktop_settings.buckets.remove(index);
        self.save_desktop_settings(cx);
        self.buckets.states.remove(id);
        self.buckets.wanted.take_if(|(wanted, _)| wanted == id);
        self.leave_provider(&ProviderId::Bucket { connection: connection.id.clone() }, cx);
        let keyring = self.buckets.keyring.clone();
        cx.spawn(async move |this, cx| {
            let (id, label) = (connection.id.clone(), connection.label());
            let result = cx.background_executor().spawn(async move { keyring.delete(&id) }).await;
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
