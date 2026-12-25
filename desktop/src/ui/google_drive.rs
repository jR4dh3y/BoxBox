//! Settings → Connections → Google Drive: signing in with BoxBox's own Google
//! client or, under Advanced, the user's own; the accounts signed in on this
//! computer; and disconnecting one. Also the question before the first copy
//! into a Drive BoxBox may only view.

use gpui::{div, prelude::*, px, AnyElement, Context, MouseButton, Window};

use super::{icon, SettingsField, TextScale};
use crate::components::{Button, ButtonVariant, Modal};
use crate::google::Client;
use crate::settings_state::{GoogleSignIn, SettingsDialog};
use crate::theme::*;
use crate::workspace::drive_uploads::{AddFiles, Stage};
use crate::workspace::google_drive::{DriveState, DIRECT_LABEL, DIRECT_ROUTE};
use crate::workspace::Workspace;

const PROMISE: &str = "BoxBox can view and download your Drive files. Your Google sign-in stays on this computer.";

impl Workspace {
    /// The section: a button to add an account, then a row per account.
    pub(crate) fn render_google_drives(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.desktop_settings.google_drives.clone().into_iter().map(|account| {
            let status = match self.google_drives.state(&account.id) {
                Some(DriveState::Ready { .. }) => DIRECT_ROUTE.to_string(),
                Some(DriveState::Connecting(_)) | None => "Connecting…".to_string(),
                Some(DriveState::SignedOut(_)) => "Signed out. Open it to sign in again.".to_string(),
                Some(DriveState::Offline(reason)) => format!("Can’t reach Google: {reason}"),
            };
            let (open_id, disconnect_id) = (format!("google-open-{}", account.id), format!("google-disconnect-{}", account.id));
            let (opened, leaving) = (account.clone(), account.clone());
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .py(px(8.))
                .border_b_1()
                .border_color(c(BORDER_SECONDARY))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(DIRECT_LABEL))
                        .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).truncate().child(account.account_email.clone()))
                        .child(div().text_xs_tw().text_color(c(TEXT_MUTED)).truncate().child(status)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(self.settings_button(open_id, "Open".into(), true, cx, move |this, cx| this.open_google_drive(opened.clone(), cx)))
                        .child(self.settings_button(disconnect_id, "Disconnect Google Drive".into(), true, cx, move |this, cx| {
                            this.settings_panel.dialog = Some(SettingsDialog::DisconnectGoogleDrive { id: leaving.id.clone(), account: leaving.account_email.clone() });
                            cx.notify();
                        })),
                )
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm_tw().text_color(c(TEXT_PRIMARY)).child("Google Drive"))
                    .child(self.settings_button("google-add".into(), "Add Google Drive".into(), true, cx, |this, cx| this.open_google_sign_in(None, cx))),
            )
            .children(rows)
    }

    /// The sign-in dialog's body and its confirm button.
    pub(crate) fn render_google_sign_in(&self, sign_in: &GoogleSignIn, window: &Window, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let note = |text: &'static str| div().text_xs_tw().text_color(c(TEXT_MUTED)).child(text);
        let advanced = match sign_in {
            GoogleSignIn::Waiting(_) => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .debug_selector(|| "google-waiting".into())
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child("Finish signing in with Google in your browser."))
                    .child(note("My Drive opens here when you are done. Cancel stops waiting."))
                    .into_any_element();
                return (body, div().into_any_element());
            }
            GoogleSignIn::Choosing { advanced } => *advanced,
        };
        let built_in = self.google_drives.config.built_in.is_some();
        let fold = div()
            .id("google-advanced")
            .debug_selector(|| "google-advanced".into())
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_13()
            .text_color(c(TEXT_SECONDARY))
            .child(icon(if advanced { "chevron-down" } else { "chevron-right" }, 14., c(TEXT_SECONDARY)))
            .child("Advanced: Use your own Google credentials")
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings_panel.dialog = Some(SettingsDialog::GoogleDrive(GoogleSignIn::Choosing { advanced: !advanced }));
                if !advanced {
                    this.pending_field_focus = Some(SettingsField::ClientId);
                }
                cx.notify();
            }));
        let own = advanced.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .pl(px(20.))
                .child(self.settings_text_field("settings-google-client-id", "Client ID", SettingsField::ClientId, window, cx))
                .child(self.settings_text_field("settings-google-client-secret", "Client secret", SettingsField::ClientSecret, window, cx))
                .child(note("From a Google Cloud OAuth client of the “Desktop app” type."))
                .child(
                    div().flex().child(
                        Button::new("google-own-sign-in")
                            .label("Sign in with these credentials")
                            .variant(ButtonVariant::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.sign_in_with_own_client(cx))),
                    ),
                )
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(built_in, |body| body.child(note(PROMISE)))
            .child(fold)
            .children(own)
            .into_any_element();
        // A build without BoxBox's own client offers only Advanced.
        let confirm = match self.google_drives.config.built_in.clone() {
            Some(client) => Button::new("google-sign-in")
                .label("Sign in with Google")
                .variant(ButtonVariant::Primary)
                .on_click(cx.listener(move |this, _, _, cx| this.sign_in_to_google(client.clone(), cx)))
                .into_any_element(),
            None => div().into_any_element(),
        };
        (body, confirm)
    }

    /// "Allow BoxBox to add files to your Google Drive?", with the account it
    /// is for; then, while Google's page is open, what happens next.
    pub(crate) fn render_add_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(AddFiles { account, stage, .. }) = &self.google_drives.adding else { return div().into_any_element() };
        let line = |text: String, color| div().text_13().text_color(c(color)).child(text);
        let cancel = Button::new("drive-consent-cancel").label("Cancel").variant(ButtonVariant::Secondary).on_click(cx.listener(|this, _, _, cx| this.decline_adding_files(cx)));
        let (body, buttons) = match stage {
            Stage::Asking => (
                vec![line(account.account_email.clone(), TEXT_PRIMARY), line("Google asks you once, in your browser. Nothing is copied until you allow it.".into(), TEXT_SECONDARY)],
                vec![
                    cancel,
                    Button::new("drive-consent-continue").label("Continue in browser").variant(ButtonVariant::Primary).on_click(cx.listener(|this, _, _, cx| this.allow_adding_files(cx))),
                ],
            ),
            Stage::Browser(_) => (
                vec![line("Finish in your browser. The copy starts when you are done.".into(), TEXT_PRIMARY), line(account.account_email.clone(), TEXT_SECONDARY)],
                vec![cancel],
            ),
        };
        div()
            .id("drive-consent")
            .debug_selector(|| "drive-consent".into())
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title("Allow BoxBox to add files to your Google Drive?")
                    .close_selector("drive-consent-close")
                    .on_close(cx.listener(|this, _, _, cx| this.decline_adding_files(cx)))
                    .body(div().flex().flex_col().gap(px(6.)).children(body))
                    .footer(div().flex().gap(px(8.)).children(buttons)),
            )
            .into_any_element()
    }

    /// Signs in with the client typed under Advanced.
    pub(crate) fn sign_in_with_own_client(&mut self, cx: &mut Context<Self>) {
        let id = self.settings_field(SettingsField::ClientId).read(cx).text().trim().to_string();
        let secret = self.settings_field(SettingsField::ClientSecret).read(cx).text().trim().to_string();
        let usable = |value: &str| !value.is_empty() && !value.chars().any(|letter| letter.is_control() || letter.is_whitespace());
        if !usable(&id) || !usable(&secret) {
            self.settings_panel.error = Some("Enter the client ID and the client secret.".into());
            cx.notify();
            return;
        }
        self.sign_in_to_google(Client { id, secret }, cx);
    }
}
