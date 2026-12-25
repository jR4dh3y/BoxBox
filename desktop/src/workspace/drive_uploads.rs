//! The first copy into a Google Drive that BoxBox may only view asks first:
//! "Allow BoxBox to add files to your Google Drive?". Continue in browser
//! signs the same account in again, asking Google for write access too.
//! The new sign-in replaces the old one in the keyring, under the same
//! connection, and in the session every `Api` for the account shares; then
//! the copy goes on. Cancel, or a refusal in the browser, cancels the copy
//! and leaves the account as it was. The sign-in runs on its own thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;
use gpui::Context;

use super::google_drive::{forget, OAuthConfig, Saved};
use super::operations::{FileClipboard, PaneTarget};
use super::Workspace;
use crate::api::{Api, ProviderId};
use crate::components::ToastKind;
use crate::google::oauth::{self, Consent, Declined};
use crate::google::session::Credentials;
use crate::google::{Client, SIGN_IN_AGAIN};
use crate::settings_state::{DriveConnection, SignInCancel};

/// What the person reads when they do not allow it.
pub(crate) const NOT_ALLOWED: &str = "Nothing was copied to Google Drive. BoxBox was not allowed to add files.";

/// A copy into Google Drive, held while the person is asked to allow adding files.
pub(crate) struct AddFiles {
    pub(crate) account: DriveConnection,
    pub(crate) stage: Stage,
    copy: HeldCopy,
}

pub(crate) enum Stage {
    /// The question, before the browser opens.
    Asking,
    /// Google's page is open in the browser. Dropping this stops the wait.
    Browser(SignInCancel),
}

/// The copy as it was started, to run once adding files is allowed.
struct HeldCopy {
    target: PaneTarget,
    clipboard: FileClipboard,
    destination: Arc<Api>,
    parent: String,
}

impl Workspace {
    /// Holds a copy into `destination`, a Google Drive this computer may only
    /// view, and asks to add files.
    pub(crate) fn ask_to_add_files(&mut self, target: PaneTarget, clipboard: FileClipboard, destination: Arc<Api>, parent: String, cx: &mut Context<Self>) {
        let ProviderId::GoogleDrive { connection } = destination.identity() else { return };
        let Some(account) = self.desktop_settings.google_drives.iter().find(|saved| saved.id == connection).cloned() else {
            self.report(Err("This Google account is no longer connected on this computer.".into()), cx);
            return;
        };
        self.google_drives.adding = Some(AddFiles { account, stage: Stage::Asking, copy: HeldCopy { target, clipboard, destination, parent } });
        cx.notify();
    }

    /// Continue in browser: Google's page for the same account, asking to add files too.
    pub(crate) fn allow_adding_files(&mut self, cx: &mut Context<Self>) {
        let Some(AddFiles { account, stage: Stage::Asking, .. }) = &self.google_drives.adding else { return };
        let account = account.clone();
        // Signed out since the copy began: the account needs signing in first.
        let Some(client) = self.google_drives.client(&account.id) else {
            self.google_drives.adding = None;
            self.report(Err(format!("Nothing was copied to Google Drive. {SIGN_IN_AGAIN}")), cx);
            return;
        };
        let config = self.google_drives.config.clone();
        let pending = match oauth::begin(&config.endpoints, &client.id, Consent::Write { account: &account.account_email }) {
            Ok(pending) => pending,
            Err(error) => {
                self.google_drives.adding = None;
                self.report(Err(format!("Nothing was copied to Google Drive: {error:#}")), cx);
                return;
            }
        };
        cx.open_url(&pending.url);
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(adding) = self.google_drives.adding.as_mut() {
            adding.stage = Stage::Browser(SignInCancel(cancel.clone()));
        }
        cx.notify();
        let known = self.desktop_settings.google_drives.clone();
        let (sender, finished) = async_channel::bounded(1);
        let (waiting, asked) = (cancel.clone(), account.clone());
        // Its own thread: the browser may take minutes.
        let started = std::thread::Builder::new().name("google consent".into()).spawn(move || {
            let _ = sender.send_blocking(allow(pending, &config, client, &asked, &known, &waiting));
        });
        if let Err(error) = started {
            self.google_drives.adding = None;
            self.report(Err(format!("Nothing was copied to Google Drive: {error}")), cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(result) = finished.recv().await else { return };
            this.update(cx, |this, cx| this.adding_files_answered(account, cancel, result, cx)).ok();
        })
        .detach();
    }

    /// Cancel, the ✕ or Escape: the copy does not happen and the account stays as it was.
    pub(crate) fn decline_adding_files(&mut self, cx: &mut Context<Self>) {
        if self.google_drives.adding.take().is_some() {
            self.notify(ToastKind::Info, NOT_ALLOWED, cx);
        }
    }

    fn adding_files_answered(&mut self, account: DriveConnection, cancel: Arc<AtomicBool>, result: Result<Credentials>, cx: &mut Context<Self>) {
        // Read first: taking the question below sets it.
        let cancelled = cancel.load(Ordering::Relaxed);
        let current = matches!(&self.google_drives.adding, Some(AddFiles { stage: Stage::Browser(SignInCancel(shown)), .. }) if Arc::ptr_eq(shown, &cancel));
        let held = current.then(|| self.google_drives.adding.take()).flatten().map(|adding| adding.copy);
        match result {
            Ok(credentials) => {
                // Disconnected while the browser was open: the keyring must not keep it.
                if !self.desktop_settings.google_drives.iter().any(|saved| saved.id == account.id) {
                    let (endpoints, keyring) = (self.google_drives.config.endpoints.clone(), self.google_drives.config.keyring.clone());
                    cx.background_executor()
                        .spawn(async move {
                            if let Err(error) = forget(&account, &endpoints, keyring.as_ref(), Some(credentials.refresh_token)) {
                                log::info!("could not forget a sign-in made while its account was disconnected: {error:#}");
                            }
                        })
                        .detach();
                    return;
                }
                // The keyring holds it now, so the account sends with it, copy or not.
                self.google_drives.session(&account.id).sign_in(credentials);
                cx.notify();
                if let Some(copy) = held {
                    self.run_paste(copy.target, copy.clipboard, copy.destination, copy.parent, cx);
                }
            }
            // Cancelled here, which already said so.
            Err(_) if cancelled => {}
            Err(_) if held.is_none() => {}
            Err(error) if error.downcast_ref::<Declined>().is_some() => self.notify(ToastKind::Info, NOT_ALLOWED, cx),
            Err(error) => self.report(Err(format!("Nothing was copied to Google Drive: {error:#}")), cx),
        }
    }
}

/// Finishes the browser's answer and keeps the new sign-in in the keyring
/// in place of the old one, for the same connection. Every request to
/// Google comes first, as for a sign-in. Another account's answer is not
/// kept, and Google forgets it unless that account is connected here too.
fn allow(pending: oauth::Pending, config: &OAuthConfig, client: Client, account: &DriveConnection, known: &[DriveConnection], cancel: &AtomicBool) -> Result<Credentials> {
    let grant = pending.finish(&config.endpoints, &client, cancel, oauth::SIGN_IN_TIMEOUT)?;
    if grant.email != account.account_email {
        if !known.iter().any(|saved| saved.account_email == grant.email) {
            revoke(config, &grant.refresh_token);
        }
        anyhow::bail!("Google signed in {} in the browser. Choose {} to add files to its Google Drive.", grant.email, account.account_email);
    }
    let secret = serde_json::to_string(&Saved { refresh_token: grant.refresh_token.clone(), client_secret: client.secret.clone() })?;
    if let Err(error) = config.keyring.store(account, &secret) {
        // A sign-in BoxBox cannot keep must not stay valid at Google.
        revoke(config, &grant.refresh_token);
        return Err(error);
    }
    Ok(Credentials { client, refresh_token: grant.refresh_token, access: Some(grant.access) })
}

fn revoke(config: &OAuthConfig, refresh_token: &str) {
    if let Err(error) = oauth::revoke(&config.endpoints, refresh_token) {
        log::info!("Google did not revoke a sign-in BoxBox could not keep: {error:#}");
    }
}
