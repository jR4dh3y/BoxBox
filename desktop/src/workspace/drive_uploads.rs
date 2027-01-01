//! The first copy into a Google Drive that BoxBox may only view asks first:
//! "Allow BoxBox to add files to your Google Drive?", in the window's queue
//! of questions. Continue in browser signs the same account in again,
//! asking Google for write access too. Once Google says yes and the question
//! is still open, the new sign-in replaces the old one in the keyring, under
//! the same connection, and in the session every `Api` for the account
//! shares; then the copy goes on. Cancel, or a refusal in the browser,
//! cancels the copy and keeps nothing: a yes that comes after Cancel is
//! revoked. The sign-in runs on its own thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{bail, Result};
use gpui::Context;

use super::google_drive::{forget, OAuthConfig, Saved};
use super::operations::{FileClipboard, PaneTarget};
use super::transfers::Asked;
use super::Workspace;
use crate::api::{Api, ProviderId};
use crate::components::ToastKind;
use crate::google::oauth::{self, Consent, Declined, Grant};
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
    /// view, and asks to add files, behind anything already asked.
    pub(crate) fn ask_to_add_files(&mut self, target: PaneTarget, clipboard: FileClipboard, destination: Arc<Api>, parent: String, cx: &mut Context<Self>) {
        let ProviderId::GoogleDrive { connection } = destination.identity() else { return };
        let Some(account) = self.desktop_settings.google_drives.iter().find(|saved| saved.id == connection).cloned() else {
            self.report(Err("This Google account is no longer connected on this computer.".into()), cx);
            return;
        };
        self.questions.push_back(Asked::AddFiles(AddFiles { account, stage: Stage::Asking, copy: HeldCopy { target, clipboard, destination, parent } }));
        cx.notify();
    }

    /// The question about adding files, when it is the one on screen.
    pub(crate) fn adding_files(&self) -> Option<&AddFiles> {
        match self.questions.front() {
            Some(Asked::AddFiles(adding)) => Some(adding),
            _ => None,
        }
    }

    /// Continue in browser: Google's page for the same account, asking to add files too.
    pub(crate) fn allow_adding_files(&mut self, cx: &mut Context<Self>) {
        let Some(AddFiles { account, stage: Stage::Asking, copy }) = self.adding_files() else { return };
        if copy.destination.capabilities().upload == crate::api::Upload::Yes {
            if let Some(Asked::AddFiles(adding)) = self.questions.pop_front() {
                cx.notify();
                self.run_paste(adding.copy.target, adding.copy.clipboard, adding.copy.destination, adding.copy.parent, cx);
            }
            return;
        }
        let account = account.clone();
        // Signed out since the copy began: the account needs signing in first.
        let Some(client) = self.google_drives.client(&account.id) else {
            self.questions.pop_front();
            self.report(Err(format!("Nothing was copied to Google Drive. {SIGN_IN_AGAIN}")), cx);
            return;
        };
        let config = self.google_drives.config.clone();
        let pending = match oauth::begin(&config.endpoints, &client.id, Consent::Write { account: &account.account_email }) {
            Ok(pending) => pending,
            Err(error) => {
                self.questions.pop_front();
                self.report(Err(format!("Nothing was copied to Google Drive: {error:#}")), cx);
                return;
            }
        };
        cx.open_url(&pending.url);
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(Asked::AddFiles(adding)) = self.questions.front_mut() {
            adding.stage = Stage::Browser(SignInCancel(cancel.clone()));
        }
        cx.notify();
        let known = self.desktop_settings.google_drives.clone();
        let (sender, finished) = async_channel::bounded(1);
        let (waiting, asked, signing) = (cancel.clone(), account.clone(), client.clone());
        // Its own thread: the browser may take minutes.
        let started = std::thread::Builder::new().name("google consent".into()).spawn(move || {
            let _ = sender.send_blocking(allow(pending, &config, &signing, &asked, &known, &waiting));
        });
        if let Err(error) = started {
            self.questions.pop_front();
            self.report(Err(format!("Nothing was copied to Google Drive: {error}")), cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(result) = finished.recv().await else { return };
            this.update(cx, |this, cx| this.adding_files_answered(account, client, cancel, result, cx)).ok();
        })
        .detach();
    }

    /// Cancel, the ✕ or Escape: the copy does not happen and the account stays as it was.
    pub(crate) fn decline_adding_files(&mut self, cx: &mut Context<Self>) {
        if self.adding_files().is_some() {
            self.questions.pop_front();
            self.notify(ToastKind::Info, NOT_ALLOWED, cx);
        }
    }

    /// The browser's answer. Only a yes to the question still on screen is
    /// kept: taking the question here is what Cancel races, so nothing is
    /// written before it.
    fn adding_files_answered(&mut self, account: DriveConnection, client: Client, cancel: Arc<AtomicBool>, result: Result<Grant>, cx: &mut Context<Self>) {
        // Read first: taking the question below sets it.
        let cancelled = cancel.load(Ordering::Relaxed);
        let shown = self.questions.iter().position(|asked| matches!(asked, Asked::AddFiles(AddFiles { stage: Stage::Browser(SignInCancel(shown)), .. }) if Arc::ptr_eq(shown, &cancel)));
        let held = match shown.and_then(|index| self.questions.remove(index)) {
            Some(Asked::AddFiles(adding)) => Some(adding.copy),
            _ => None,
        };
        cx.notify();
        match (result, held) {
            (Ok(grant), Some(copy)) => {
                // Serialize keyring writes with ordinary sign-ins for the same account
                // so a consent save cannot overwrite credentials from a newer OAuth client.
                let attempt = self.google_drives.attempt();
                let (go_tx, go_rx) = async_channel::bounded(1);
                self.google_drives.queue_keep(attempt, account.account_email.clone(), go_tx, &self.desktop_settings.google_drives);
                let config = self.google_drives.config.clone();
                cx.spawn(async move |this, cx| {
                    let Ok(id) = go_rx.recv().await else {
                        cx.background_executor().spawn(async move { revoke(&config, &grant.refresh_token) }).detach();
                        return;
                    };
                    let still_matches = this
                        .update(cx, |this, _| {
                            id == account.id
                                && this.desktop_settings.google_drives.iter().any(|saved| saved.id == account.id && saved.client_id == client.id)
                        })
                        .unwrap_or(false);
                    if !still_matches {
                        let _ = this.update(cx, |this, _| this.google_drives.end_turn(attempt));
                        cx.background_executor().spawn(async move { revoke(&config, &grant.refresh_token) }).detach();
                        return;
                    }
                    let keeping = account.clone();
                    let kept = cx.background_executor().spawn(async move { keep(&config, &keeping, client, grant) }).await;
                    this.update(cx, |this, cx| {
                        this.google_drives.end_turn(attempt);
                        this.adding_files_kept(account, copy, kept, cx);
                    })
                    .ok();
                })
                .detach();
            }
            // Cancelled or disconnected after Google said yes.
            (Ok(grant), None) => {
                let config = self.google_drives.config.clone();
                cx.background_executor().spawn(async move { revoke(&config, &grant.refresh_token) }).detach();
            }
            // Cancelled here, which already said so.
            (Err(_), _) if cancelled => {}
            (Err(_), None) => {}
            (Err(error), Some(_)) if error.downcast_ref::<Declined>().is_some() => self.notify(ToastKind::Info, NOT_ALLOWED, cx),
            (Err(error), Some(_)) => self.report(Err(format!("Nothing was copied to Google Drive: {error:#}")), cx),
        }
    }

    fn adding_files_kept(&mut self, account: DriveConnection, copy: HeldCopy, kept: Result<Credentials>, cx: &mut Context<Self>) {
        let credentials = match kept {
            Ok(credentials) => credentials,
            Err(error) => return self.report(Err(format!("Nothing was copied to Google Drive: {error:#}")), cx),
        };
        // Disconnected while the keyring took it: the keyring must not keep it.
        let saved = self.desktop_settings.google_drives.iter().find(|saved| saved.id == account.id);
        match saved {
            None => {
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
            // Replaced with a different OAuth client: revoke the stale grant without touching the newer keyring entry.
            Some(saved) if saved.client_id != credentials.client.id => {
                let config = self.google_drives.config.clone();
                cx.background_executor().spawn(async move { revoke(&config, &credentials.refresh_token) }).detach();
                return;
            }
            Some(_) => {}
        }
        self.google_drives.session(&account.id).sign_in(credentials);
        // Any other queued consent prompts for this account can now proceed without asking Google again.
        let mut ready = Vec::new();
        let mut index = 0;
        while index < self.questions.len() {
            let matches = matches!(
                &self.questions[index],
                Asked::AddFiles(AddFiles { account: queued, stage: Stage::Asking, copy })
                    if queued.id == account.id && copy.destination.capabilities().upload == crate::api::Upload::Yes
            );
            if matches {
                if let Some(Asked::AddFiles(adding)) = self.questions.remove(index) {
                    ready.push(adding.copy);
                }
            } else {
                index += 1;
            }
        }
        cx.notify();
        self.run_paste(copy.target, copy.clipboard, copy.destination, copy.parent, cx);
        for extra in ready {
            self.run_paste(extra.target, extra.clipboard, extra.destination, extra.parent, cx);
        }
    }
}

/// Finishes the browser's answer, with every request to Google. Another
/// account's answer is not kept, and Google forgets it unless that account
/// is connected here too; so does a yes that came after Cancel.
fn allow(pending: oauth::Pending, config: &OAuthConfig, client: &Client, account: &DriveConnection, known: &[DriveConnection], cancel: &AtomicBool) -> Result<Grant> {
    let grant = pending.finish(&config.endpoints, client, cancel, oauth::SIGN_IN_TIMEOUT)?;
    if grant.email != account.account_email {
        if !known.iter().any(|saved| saved.account_email == grant.email) {
            revoke(config, &grant.refresh_token);
        }
        bail!("Google signed in {} in the browser. Choose {} to add files to its Google Drive.", grant.email, account.account_email);
    }
    // Cancelled while Google traded the code. A Cancel after this check is
    // the window's to catch, and it revokes that yes itself.
    if cancel.load(Ordering::Relaxed) {
        revoke(config, &grant.refresh_token);
        bail!("Cancelled");
    }
    Ok(grant)
}

/// Keeps the new sign-in in the keyring in place of the old one, under the
/// same connection.
fn keep(config: &OAuthConfig, account: &DriveConnection, client: Client, grant: Grant) -> Result<Credentials> {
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
