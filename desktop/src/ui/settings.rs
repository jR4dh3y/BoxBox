//! Settings navigation, connections and shared links.

mod preferences;
mod preview;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, MouseButton, PathPromptOptions, Window,
};

use super::TextScale;
use crate::components::{
    InputEvent, TextField,
    settings_rows, Button, ButtonSize, ButtonVariant, Input, Modal, ModalSize, SettingsRow, SettingsTab, Toggle,
};
use crate::pane::ViewMode;
use crate::sort::{SortDir, SortField};
use crate::api::{Api, SharePermissions, ShareSummary};
use crate::settings_state::{
    validate_connection, AccentColor, DesktopSettings, ServerConnection, SettingsDialog, ShareExpiry,
    ShareListState, WallpaperFit,
};
use crate::theme::*;
use crate::workspace::{IconStyle, Preferences, SettingsSection, StartLocation, Workspace};

pub(super) fn provider_label(logo: &'static str, name: &'static str) -> impl IntoElement {
    div().flex().items_center().gap(px(8.)).text_sm_tw().text_color(c(TEXT_PRIMARY))
        .child(gpui::img(logo).size(px(21.))).child(name)
}

/// What the window shows behind the files. A see-through window hides any wallpaper.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Background {
    Solid,
    Wallpaper,
    Transparent,
}

impl Background {
    const OPTIONS: [(Self, &'static str); 3] = [(Self::Solid, "Solid color"), (Self::Wallpaper, "Wallpaper"), (Self::Transparent, "Transparent")];

    fn of(settings: &DesktopSettings) -> Self {
        match (settings.transparent, settings.wallpaper.is_some()) {
            (true, _) => Self::Transparent,
            (false, true) => Self::Wallpaper,
            (false, false) => Self::Solid,
        }
    }
}

/// Which settings text field a dialog input uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsField {
    /// A connection's name, a share path or an upload limit.
    First,
    /// A connection's URL.
    Second,
    /// The pairing code a server's Settings show.
    Code,
    /// An own Google OAuth client's ID, under Advanced.
    ClientId,
    /// Its secret.
    ClientSecret,
    /// A bucket's endpoint URL, for MinIO and other servers.
    BucketEndpoint,
    /// A Cloudflare account ID.
    BucketAccount,
    BucketRegion,
    BucketName,
    BucketKeyId,
    /// The masked secret access key.
    BucketSecret,
    /// The folder of the bucket to show.
    BucketFolder,
}

#[derive(Clone, Copy)]
enum SharePermissionField {
    Upload,
    Delete,
    Manage,
}

impl Workspace {
    fn confirm_reset_preferences(&mut self, cx: &mut Context<Self>) {
        let confirm = crate::workspace::confirm::Confirm::new(
            "Reset all preferences?",
            "This removes server favorites and the saved wallpaper. Saved servers and local favorites stay.",
            "Reset",
            |this, cx| {
                this.preferences = Preferences::default();
                this.sync_accent_field(None, cx);
                this.wallpaper_choice = this.wallpaper_choice.wrapping_add(1);
                this.commit_preferences(cx);
                let connections = std::mem::take(&mut this.desktop_settings.connections);
                let google_drives = std::mem::take(&mut this.desktop_settings.google_drives);
                let rclone_drives = std::mem::take(&mut this.desktop_settings.rclone_drives);
                let buckets = std::mem::take(&mut this.desktop_settings.buckets);
                this.desktop_settings = DesktopSettings { connections, google_drives, rclone_drives, buckets, ..DesktopSettings::default() };
                this.favorites.entries.retain(|favorite| favorite.provider == crate::workspace::favorites::FavoriteProvider::Local);
                this.save_favorites(false, cx);
                this.reload_wallpaper(cx);
                this.save_desktop_settings(cx);
            },
        );
        self.ask(confirm, cx);
    }

    /// A toggle for one boolean preference.
    fn preference_toggle(&self, id: &'static str, checked: bool, field: fn(&mut Preferences) -> &mut bool, cx: &mut Context<Self>) -> Toggle {
        let workspace = cx.entity().downgrade();
        Toggle::new(id, checked).accent(self.accent_hex()).on_change(move |value, _, _, cx| {
            workspace
                .update(cx, |this, cx| {
                    *field(&mut this.preferences) = value;
                    this.commit_preferences(cx);
                })
                .ok();
        })
    }

    /// Applies the accent field as it is typed, once it holds a colour.
    pub(crate) fn on_accent_field(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Cancel) {
            return self.close_settings(&crate::workspace::CloseSettings, window, cx);
        }
        let text = self.accent_field.read(cx).text().to_string();
        match parse_hex_color(&text) {
            Some(color) => {
                self.accent_invalid = false;
                self.desktop_settings.custom_accent = Some(color);
                self.desktop_settings.accent_from_wallpaper = false;
                self.save_desktop_settings(cx);
            }
            None => self.accent_invalid = !text.trim().is_empty(),
        }
        cx.notify();
    }

    /// Routes other apps' file dialogs to BoxBox, or back. The portal restarts, off the UI thread.
    #[cfg(target_os = "linux")]
    fn set_picker(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings_panel.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match on {
                        true => crate::chooser::routing::enable(),
                        false => crate::chooser::routing::disable(),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.settings_panel.busy = false;
                match result {
                    Ok(_) => {
                        this.settings_panel.picker = on;
                        this.settings_panel.notice = Some(if on { "Apps now ask BoxBox for files. Apps already open may need a restart." } else { "Apps use the previous Open and Save dialogs again." }.into());
                    }
                    Err(error) => this.settings_panel.error = Some(format!("Could not change the file dialogs: {error:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Solid drops the wallpaper; Transparent keeps it for later; Wallpaper
    /// shows the kept one or asks for one.
    fn set_background(&mut self, choice: Background, cx: &mut Context<Self>) {
        if choice != Background::Wallpaper {
            // A wallpaper still being prepared would undo this choice.
            self.wallpaper_choice = self.wallpaper_choice.wrapping_add(1);
        }
        match choice {
            Background::Solid => {
                self.desktop_settings.transparent = false;
                if self.desktop_settings.wallpaper.take().is_some() {
                    self.reload_wallpaper(cx);
                }
            }
            Background::Transparent => self.desktop_settings.transparent = true,
            Background::Wallpaper if self.desktop_settings.wallpaper.is_some() => self.desktop_settings.transparent = false,
            // Shown once an image is chosen; a cancelled picker changes nothing.
            Background::Wallpaper => return self.choose_wallpaper(cx),
        }
        self.save_desktop_settings(cx);
    }

    pub(super) fn settings_button(
        &self,
        id: String,
        label: String,
        enabled: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
    ) -> impl IntoElement {
        let selector = id.clone();
        div().debug_selector(move || selector).child(
            Button::new(gpui::SharedString::from(id))
                .label(label)
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx))),
        )
    }

    pub(crate) fn settings_field(&self, field: SettingsField) -> &gpui::Entity<TextField> {
        match field {
            SettingsField::First => &self.settings_fields[0],
            SettingsField::Second => &self.settings_fields[1],
            SettingsField::Code => &self.settings_fields[2],
            SettingsField::ClientId => &self.settings_fields[3],
            SettingsField::ClientSecret => &self.settings_fields[4],
            SettingsField::BucketEndpoint => &self.settings_fields[5],
            SettingsField::BucketAccount => &self.settings_fields[6],
            SettingsField::BucketRegion => &self.settings_fields[7],
            SettingsField::BucketName => &self.settings_fields[8],
            SettingsField::BucketKeyId => &self.settings_fields[9],
            SettingsField::BucketSecret => &self.settings_fields[10],
            SettingsField::BucketFolder => &self.settings_fields[11],
        }
    }

    /// Opens a settings dialog with its fields' starting text, focusing the first.
    pub(crate) fn open_settings_dialog(&mut self, dialog: SettingsDialog, texts: &[(SettingsField, String)], cx: &mut Context<Self>) {
        self.settings_panel.error = None;
        self.settings_panel.dialog = Some(dialog);
        for (field, text) in texts {
            let (text, end) = (text.clone(), text.len());
            self.settings_field(*field).clone().update(cx, |field, cx| field.set_text(text, end..end, cx));
        }
        self.pending_field_focus = texts.first().map(|(field, _)| *field);
        cx.notify();
    }

    /// The new-share dialog, starting from `path`.
    pub(crate) fn open_create_share(&mut self, path: String, cx: &mut Context<Self>) {
        let permissions = SharePermissions { view: true, download: true, ..Default::default() };
        self.open_settings_dialog(
            SettingsDialog::CreateShare { permissions, expires: ShareExpiry::default() },
            &[(SettingsField::First, path)],
            cx,
        );
    }

    /// A labelled field (`text-xs` label over the input).
    pub(super) fn settings_text_field(&self, id: &'static str, label: &'static str, field: SettingsField, window: &Window, cx: &App) -> impl IntoElement {
        let inset = matches!(self.settings_panel.dialog, Some(SettingsDialog::GoogleDrive(_) | SettingsDialog::Bucket(_)));
        let entity = self.settings_field(field).clone();
        let focused = entity.read(cx).is_focused(window);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(label))
            .child(div().id(id).debug_selector(move || id.to_string()).child(Input::new("").inset(inset).focused(focused).editor(entity)))
    }

    /// Enter submits and Escape cancels the open settings dialog.
    pub(crate) fn on_settings_field(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Submit => self.submit_settings_dialog(cx),
            InputEvent::Cancel => self.cancel_settings_dialog(window, cx),
            InputEvent::Changed => self.bucket_field_changed(cx),
        }
    }

    fn cancel_settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_panel.dialog = None;
        self.settings_panel.error = None;
        window.focus(&self.settings_focus, cx);
        cx.notify();
    }

    pub(crate) fn save_desktop_settings(&mut self, cx: &mut Context<Self>) {
        match self.desktop_settings.encode() {
            Ok(bytes) => self.persist(&crate::persist::DESKTOP_SETTINGS, bytes, cx, |this, result, _| match result {
                Ok(()) => {
                    this.desktop_settings.load_error = None;
                    this.settings_panel.error = None;
                }
                Err(error) => this.settings_panel.error = Some(format!("Could not save desktop settings: {error}")),
            }),
            Err(error) => self.settings_panel.error = Some(error),
        }
        cx.notify();
    }

    fn choose_wallpaper(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a wallpaper image".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.install_wallpaper(path, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        this.settings_panel.error =
                            Some(format!("Could not open the wallpaper picker: {error}"));
                        cx.notify();
                    }
                    Ok(Ok(None)) | Err(_) => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn render_settings_notices(&self) -> impl IntoElement {
        let error = self
            .settings_panel
            .error
            .as_deref()
            .or(self.desktop_settings.load_error.as_deref());
        let mut notices = div().flex().flex_col().gap(px(5.)).when(error.is_some() || self.settings_panel.notice.is_some(), |notices| notices.mt(px(10.)));
        if let Some(error) = error {
            notices = notices.child(
                div()
                    .rounded(px(4.))
                    .bg(alpha(DANGER, 0.16))
                    .px(px(9.))
                    .py(px(6.))
                    .text_13()
                    .text_color(c(DANGER))
                    .child(error.to_string()),
            );
        }
        if let Some(notice) = self.settings_panel.notice.as_deref() {
            notices = notices.child(
                div()
                    .text_13()
                    .text_color(c(TEXT_SECONDARY))
                    .child(notice.to_string()),
            );
        }
        notices
    }

    fn render_connections(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let local = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(10.))
            .border_t_1()
            .border_color(c(BORDER_SECONDARY))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child("Local computer"))
                    .child(
                        div()
                            .text_xs_tw()
                            .text_color(c(TEXT_MUTED))
                            .child("Browse files on this computer"),
                    ),
            )
            .child(self.settings_button(
                "connection-open-local".to_string(),
                "Open".to_string(),
                true,
                cx,
                |this, cx| this.open_local_provider(cx),
            ));

        let connections = self
            .desktop_settings
            .connections
            .iter()
            .enumerate()
            .map(|(index, connection)| {
                let connection_id = connection.id.clone();
                let name = connection.name.clone();
                let url = connection.url.clone();
                let identity = self.servers.identity(&connection_id).cloned();
                let counts = self.servers.access_counts(&connection_id);
                let is_ready = matches!(self.servers.state(&connection_id), Some(crate::workspace::servers::ServerState::Ready { .. }));
                let is_owner = identity.as_ref().is_some_and(|id| id.role == "owner");
                let identity_line = identity.as_ref().map(|id| {
                    let who = if id.display_name.is_empty() { id.username.as_str() } else { id.display_name.as_str() };
                    let role = if id.role == "owner" { "Owner" } else { "Member" };
                    match counts {
                        Some((access, shared)) if shared > 0 => format!("{who} · {role} · {access} access · {shared} shared"),
                        Some((access, _)) if access > 0 => format!("{who} · {role} · {access} access"),
                        _ => format!("{who} · {role}"),
                    }
                });
                let account_conn = connection.clone();
                let rescan_conn = connection.clone();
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
                            .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(name.clone()))
                            .child(
                                div()
                                    .text_xs_tw()
                                    .text_color(c(TEXT_MUTED))
                                    .truncate()
                                    .child(url),
                            )
                            .when_some(identity_line, |col, line| {
                                col.child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).truncate().child(line))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .when(is_ready && identity.is_none(), |row| {
                                let conn = account_conn.clone();
                                row.child(self.settings_button(
                                    format!("connection-account-{connection_id}"),
                                    "Account".to_string(),
                                    true,
                                    cx,
                                    move |this, cx| this.check_server_identity(conn.clone(), cx),
                                ))
                            })
                            .when(is_owner, |row| {
                                let conn = rescan_conn.clone();
                                row.child(self.settings_button(
                                    format!("connection-rescan-{connection_id}"),
                                    "Rescan".to_string(),
                                    true,
                                    cx,
                                    move |this, cx| this.rescan_server(conn.clone(), cx),
                                ))
                            })
                            .child(self.settings_button(
                                format!("connection-open-{connection_id}"),
                                "Open".to_string(),
                                true,
                                cx,
                                move |this, cx| this.connect_saved_connection(index, cx),
                            ))
                            .child(self.settings_button(
                                format!("connection-edit-{connection_id}"),
                                "Edit".to_string(),
                                true,
                                cx,
                                move |this, cx| this.edit_saved_connection(index, cx),
                            ))
                            .child(self.settings_button(
                                format!("connection-remove-{connection_id}"),
                                "Remove".to_string(),
                                true,
                                cx,
                                move |this, cx| this.confirm_remove_connection(index, cx),
                            )),
                    )
            })
            .collect::<Vec<_>>();
        let group = || div().rounded(px(12.)).bg(c(SURFACE_PRIMARY)).p(px(14.));
        let servers = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        provider_label("logos/boxbox.png", "Saved server connections"),
                    )
                    .child(self.settings_button(
                        "connection-add".to_string(),
                        "Add server".to_string(),
                        true,
                        cx,
                        |this, cx| this.open_add_server(cx),
                    )),
            )
            .child(local)
            .children(connections);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(group().child(servers))
            .child(group().child(self.render_google_drives(cx)))
            .child(group().child(self.render_buckets(cx)))
    }
    fn open_local_provider(&mut self, cx: &mut Context<Self>) {
        match Api::local() {
            Ok(api) => {
                self.settings_panel.dialog = None;
                self.settings_open = false;
                self.open_provider(api, cx);
            }
            Err(error) => {
                self.settings_panel.error = Some(format!("Could not open local files: {error:#}"));
                cx.notify();
            }
        }
    }

    fn edit_saved_connection(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(connection) = self.desktop_settings.connections.get(index) else {
            return;
        };
        let texts = [(SettingsField::First, connection.name.clone()), (SettingsField::Second, connection.url.clone()), (SettingsField::Code, String::new())];
        self.open_settings_dialog(SettingsDialog::EditConnection { index: Some(index) }, &texts, cx);
    }

    fn connect_saved_connection(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(connection) = self.desktop_settings.connections.get(index).cloned() {
            self.settings_panel.error = None;
            self.connect_server(connection, true, cx);
        }
    }

    /// Pairs in the background. On success `done` runs with the paired
    /// connection; on failure the dialog comes back with the server's reason.
    fn pair_connection(
        &mut self,
        connection: ServerConnection,
        code: String,
        dialog: SettingsDialog,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, ServerConnection, &mut Context<Self>) + 'static,
    ) {
        self.settings_panel.busy = true;
        self.settings_panel.error = None;
        self.settings_panel.dialog = Some(dialog);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let pairing = connection.clone();
            let result = cx.background_executor().spawn(async move { crate::workspace::servers::pair(&pairing, &code) }).await;
            this.update(cx, |this, cx| {
                this.settings_panel.busy = false;
                match result {
                    Ok(()) => {
                        // The code is spent; it does not stay in the field.
                        this.settings_field(SettingsField::Code).clone().update(cx, |field, cx| field.set_text("", 0..0, cx));
                        done(this, connection, cx);
                    }
                    Err(error) => this.settings_panel.error = Some(format!("Could not pair with {}: {error:#}", connection.url)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn confirm_remove_connection(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(connection) = self.desktop_settings.connections.get(index) else {
            return;
        };
        self.settings_panel.dialog = Some(SettingsDialog::RemoveConnection {
            index,
            name: connection.name.clone(),
        });
        cx.notify();
    }

    fn remove_saved_connection(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.desktop_settings.connections.len() {
            self.settings_panel.dialog = None;
            self.settings_panel.error = Some("That saved connection no longer exists.".into());
        } else {
            let connection = self.desktop_settings.connections.remove(index);
            self.settings_panel.dialog = None;
            self.save_desktop_settings(cx);
            self.forget_server(connection, cx);
        }
        cx.notify();
    }

    fn save_saved_connection(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let name = self.settings_field(SettingsField::First).read(cx).text().to_string();
        let url = self.settings_field(SettingsField::Second).read(cx).text().to_string();
        let connection = match validate_connection(&name, &url) {
            Ok(connection) => connection,
            Err(error) => {
                self.settings_panel.error = Some(error);
                self.settings_panel.dialog = Some(SettingsDialog::EditConnection { index });
                cx.notify();
                return;
            }
        };
        if self.desktop_settings.connections.iter().enumerate().any(
            |(existing_index, existing)| {
                Some(existing_index) != index
                    && existing.name.eq_ignore_ascii_case(&connection.name)
            },
        ) {
            self.settings_panel.error =
                Some("A saved connection already uses that name.".into());
            self.settings_panel.dialog = Some(SettingsDialog::EditConnection { index });
            cx.notify();
            return;
        }

        let existing = index.and_then(|index| self.desktop_settings.connections.get(index).cloned());
        if index.is_some() && existing.is_none() {
            self.settings_panel.error = Some("That saved connection no longer exists.".into());
            self.settings_panel.dialog = Some(SettingsDialog::EditConnection { index });
            cx.notify();
            return;
        }
        let connection = ServerConnection { id: existing.as_ref().map_or(connection.id.clone(), |existing| existing.id.clone()), ..connection };
        let code = self.settings_field(SettingsField::Code).read(cx).text().trim().to_string();
        // A credential belongs to one server, so a new address needs a new code.
        let paired = existing.as_ref().is_some_and(|existing| existing.url == connection.url);
        if code.is_empty() && !paired {
            self.settings_panel.error = Some("Enter the pairing code from that server’s Settings → Account → Devices → Pair a desktop.".into());
            self.settings_panel.dialog = Some(SettingsDialog::EditConnection { index });
            cx.notify();
            return;
        }
        if code.is_empty() {
            self.keep_connection(connection, cx);
            self.settings_panel.dialog = None;
            return;
        }
        // A new server opens once paired; an edited one only reconnects.
        let adding = index.is_none();
        self.pair_connection(connection, code, SettingsDialog::EditConnection { index }, cx, move |this, connection, cx| {
            this.keep_connection(connection.clone(), cx);
            this.settings_panel.dialog = None;
            this.reconnect_server(connection, adding, cx);
        });
    }

    /// Saves a connection over the one with its id, or as a new one.
    fn keep_connection(&mut self, connection: ServerConnection, cx: &mut Context<Self>) {
        match self.desktop_settings.connections.iter_mut().find(|existing| existing.id == connection.id) {
            Some(existing) => *existing = connection,
            None => self.desktop_settings.connections.push(connection),
        }
        self.save_desktop_settings(cx);
    }

    fn submit_settings_dialog(&mut self, cx: &mut Context<Self>) {
        match self.settings_panel.dialog.as_ref() {
            Some(SettingsDialog::EditConnection { .. }) => {
                if let Some(SettingsDialog::EditConnection { index }) = self.settings_panel.dialog.take() {
                    self.save_saved_connection(index, cx);
                }
            }
            Some(SettingsDialog::Pair { .. }) => {
                if let Some(SettingsDialog::Pair { connection, reason }) = self.settings_panel.dialog.take() {
                    let code = self.settings_field(SettingsField::Code).read(cx).text().trim().to_string();
                    if code.is_empty() {
                        self.settings_panel.dialog = Some(SettingsDialog::Pair { connection, reason });
                        return;
                    }
                    let dialog = SettingsDialog::Pair { connection: connection.clone(), reason };
                    self.pair_connection(connection, code, dialog, cx, |this, connection, cx| {
                        this.settings_panel.dialog = None;
                        this.reconnect_server(connection, true, cx);
                    });
                }
            }
            Some(SettingsDialog::CreateShare { .. }) => self.create_share(cx),
            Some(SettingsDialog::EditShare { .. }) => self.save_share_permissions(cx),
            Some(SettingsDialog::RemoveConnection { index, .. }) => {
                let index = *index;
                self.remove_saved_connection(index, cx);
            }
            Some(SettingsDialog::RevokeShare { .. }) => self.revoke_share(cx),
            Some(SettingsDialog::GoogleDrive(crate::settings_state::GoogleSignIn::Choosing { advanced: true })) => self.sign_in_with_own_client(cx),
            Some(SettingsDialog::DisconnectGoogleDrive { id, .. }) => {
                let id = id.clone();
                self.settings_panel.dialog = None;
                self.disconnect_google_drive(&id, cx);
            }
            Some(SettingsDialog::RemoveRcloneDrive { id, .. }) => {
                let id = id.clone();
                self.settings_panel.dialog = None;
                self.remove_rclone_drive(&id, cx);
            }
            Some(SettingsDialog::Bucket(_)) => self.test_bucket(true, cx),
            Some(SettingsDialog::RemoveBucket { id, .. }) => {
                let id = id.clone();
                self.settings_panel.dialog = None;
                self.remove_bucket(&id, cx);
            }
            _ => {}
        }
    }


    fn start_share_mutation(
        &mut self,
    ) -> Option<(std::sync::Arc<Api>, String, u64)> {
        let api = self.active_api();
        if !api.capabilities().shares {
            self.settings_panel.error =
                Some("Public sharing requires a connected BoxBox server.".into());
            return None;
        }
        let Some(server) = api.server_url().map(str::to_owned) else {
            self.settings_panel.error =
                Some("No remote server is available for share management.".into());
            return None;
        };
        self.settings_panel.share_request = self.settings_panel.share_request.wrapping_add(1);
        self.settings_panel.busy = true;
        self.settings_panel.error = None;
        self.settings_panel.notice = None;
        Some((api, server, self.settings_panel.share_request))
    }

    fn render_share_management(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let api = self.active_api();
        let empty = |message: &'static str| {
            div()
                .h_full()
                .min_h(px(205.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(16.))
                .child(gpui::img("share-plane.png").w(px(256.)).h(px(140.)))
                .child(div().text_size(px(16.)).text_center().text_color(c(TEXT_PRIMARY)).child(message))
        };
        if !api.capabilities().shares {
            return empty("Open a BoxBox server to manage shared links.");
        }

        let server = api.server_url().unwrap_or_default().to_string();
        let shares: AnyElement = match &self.settings_panel.shares {
            ShareListState::Loading { server: loaded, provider } if loaded == &server && std::sync::Arc::ptr_eq(provider, &api) => {
                div().py(px(12.)).text_13().text_color(c(TEXT_SECONDARY)).child("Loading shared links…").into_any_element()
            }
            ShareListState::Loaded { server: loaded, provider, shares } if loaded == &server && std::sync::Arc::ptr_eq(provider, &api) => {
                if shares.is_empty() {
                    empty("No shared links.").into_any_element()
                } else {
                    let count = shares.len();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(div().text_13().text_color(c(TEXT_SECONDARY)).child(format!("{count} active {}", if count == 1 { "link" } else { "links" })))
                        .child(
                            div()
                                .rounded(px(12.))
                                .bg(c(SURFACE_PRIMARY))
                                .px(px(14.))
                                .children(shares.iter().enumerate().map(|(i, share)| self.render_share_row(share, i + 1 == count, cx))),
                        )
                        .into_any_element()
                }
            }
            ShareListState::Failed { server: loaded, provider, error } if loaded == &server && std::sync::Arc::ptr_eq(provider, &api) => {
                div().py(px(12.)).text_13().text_color(c(DANGER)).child(error.clone()).into_any_element()
            }
            _ => div().py(px(12.)).text_13().text_color(c(TEXT_SECONDARY)).child("Load shared links from the active server.").into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .size_full()
            .child(
                div().flex().items_center().justify_between().child(div().min_w_0().text_xs_tw().text_color(c(TEXT_MUTED)).truncate().child(server)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.settings_button(
                            "shares-refresh".to_string(),
                            if self.settings_panel.busy { "Loading…".to_string() } else { "Refresh".to_string() },
                            !self.settings_panel.busy,
                            cx,
                            |this, cx| this.load_shares(cx),
                        ))
                        .child(self.settings_button("shares-create".to_string(), "Create share".to_string(), !self.settings_panel.busy, cx, |this, cx| {
                            this.open_create_share(String::new(), cx)
                        })),
                ),
            )
            .child(div().flex_1().child(shares))
    }

    fn render_share_row(&self, share: &ShareSummary, last: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let copy_id = share.id.clone();
        let edit_id = share.id.clone();
        let revoke_id = share.id.clone();
        let label = share.file_name.clone();
        let edit_label = label.clone();
        let revoke_label = label.clone();
        let permissions = share.permissions.clone();
        let edit_permissions = permissions.clone();
        let edit_max_upload_bytes = share.max_upload_bytes;
        let expiry = share.expires_at.as_deref().unwrap_or("Never");
        let upload_limit = if permissions.upload {
            format!(" · {} bytes per file", share.max_upload_bytes)
        } else {
            String::new()
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .py(px(12.))
            .when(!last, |row| row.border_b_1().border_color(c(BORDER_SECONDARY)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_13()
                            .text_color(c(TEXT_PRIMARY))
                            .truncate()
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .text_xs_tw()
                            .text_color(c(TEXT_MUTED))
                            .truncate()
                            .child(format!(
                                "{} · {}{} · expires {}",
                                if share.is_folder { "Folder" } else { "File" },
                                share_permission_summary(&permissions),
                                upload_limit,
                                expiry
                            )),
                    )
                    .child(
                        div()
                            .text_xs_tw()
                            .text_color(c(TEXT_MUTED))
                            .truncate()
                            .child(share.path.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(self.settings_button(
                        format!("share-copy-{}", share.id),
                        "Copy link".to_string(),
                        !self.settings_panel.busy,
                        cx,
                        move |this, cx| this.copy_share_link(&copy_id, cx),
                    ))
                    .when(share.is_folder, |row| {
                        row.child(self.settings_button(
                            format!("share-edit-{}", share.id),
                            "Permissions".to_string(),
                            !self.settings_panel.busy,
                            cx,
                            move |this, cx| {
                                this.edit_share_permissions(
                                    &edit_id,
                                    &edit_label,
                                    edit_permissions.clone(),
                                    edit_max_upload_bytes,
                                    cx,
                                )
                            },
                        ))
                    })
                    .child(self.settings_button(
                        format!("share-revoke-{}", share.id),
                        "Revoke".to_string(),
                        !self.settings_panel.busy,
                        cx,
                        move |this, cx| {
                            this.confirm_revoke_share(&revoke_id, &revoke_label, cx)
                        },
                    )),
            )
    }

    fn load_shares(&mut self, cx: &mut Context<Self>) {
        let api = self.active_api();
        if !api.capabilities().shares {
            self.settings_panel.share_request = self.settings_panel.share_request.wrapping_add(1);
            self.settings_panel.shares = ShareListState::Idle;
            self.settings_panel.busy = false;
            self.settings_panel.error = None;
            self.settings_panel.notice = None;
            cx.notify();
            return;
        }
        let Some(server) = api.server_url().map(str::to_owned) else {
            self.settings_panel.shares = ShareListState::Failed {
                server: String::new(),
                provider: api,
                error: "No remote server is available for share management.".into(),
            };
            self.settings_panel.busy = false;
            cx.notify();
            return;
        };
        self.settings_panel.share_request = self.settings_panel.share_request.wrapping_add(1);
        let request = self.settings_panel.share_request;
        self.settings_panel.shares = ShareListState::Loading {
            server: server.clone(),
            provider: api.clone(),
        };
        self.settings_panel.busy = true;
        self.settings_panel.error = None;
        self.settings_panel.notice = None;
        cx.notify();
        let request_api = api.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request_api.list_shares() })
                .await;
            this.update(cx, |this, cx| {
                let active = this.active_api();
                if this.settings_panel.share_request != request
                    || !std::sync::Arc::ptr_eq(&active, &api)
                {
                    return;
                }
                this.settings_panel.busy = false;
                this.settings_panel.shares = match result {
                    Ok(shares) => ShareListState::Loaded {
                        server,
                        provider: api.clone(),
                        shares,
                    },
                    Err(error) => ShareListState::Failed {
                        server,
                        provider: api.clone(),
                        error: format!("{error:#}"),
                    },
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn copy_share_link(&mut self, share_id: &str, cx: &mut Context<Self>) {
        let api = self.active_api();
        let Some(server) = api.server_url() else {
            self.settings_panel.error =
                Some("A connected server is required to copy this share link.".into());
            cx.notify();
            return;
        };
        let share_url = match &self.settings_panel.shares {
            ShareListState::Loaded {
                server: loaded,
                provider,
                shares,
            } if loaded == server && std::sync::Arc::ptr_eq(provider, &api) => shares
                .iter()
                .find(|share| share.id == share_id)
                .map(|share| share.url.as_str()),
            _ => None,
        };
        let Some(link) = share_url.and_then(|url| absolute_share_url(server, url)) else {
            self.settings_panel.error =
                Some("The share link is unavailable or invalid for this server.".into());
            cx.notify();
            return;
        };
        crate::clipboard::copy_text(link, cx);
        self.settings_panel.error = None;
        self.settings_panel.notice = Some("Share link copied to the clipboard.".into());
        cx.notify();
    }

    fn edit_share_permissions(
        &mut self,
        id: &str,
        label: &str,
        mut permissions: SharePermissions,
        max_upload_bytes: i64,
        cx: &mut Context<Self>,
    ) {
        permissions.view = true;
        permissions.download = true;
        self.open_settings_dialog(
            SettingsDialog::EditShare { id: id.to_string(), label: label.to_string(), permissions },
            &[(SettingsField::First, max_upload_bytes.to_string())],
            cx,
        );
    }

    fn confirm_revoke_share(&mut self, id: &str, label: &str, cx: &mut Context<Self>) {
        self.settings_panel.dialog = Some(SettingsDialog::RevokeShare {
            id: id.to_string(),
            label: label.to_string(),
        });
        self.settings_panel.error = None;
        cx.notify();
    }

    fn toggle_share_permission(&mut self, field: SharePermissionField, cx: &mut Context<Self>) {
        let permissions = match self.settings_panel.dialog.as_mut() {
            Some(SettingsDialog::CreateShare { permissions, .. })
            | Some(SettingsDialog::EditShare { permissions, .. }) => permissions,
            _ => return,
        };
        match field {
            SharePermissionField::Upload => {
                permissions.upload = !permissions.upload;
                if !permissions.upload {
                    permissions.delete = false;
                    permissions.manage = false;
                }
            }
            SharePermissionField::Delete => {
                permissions.delete = !permissions.delete;
                if permissions.delete {
                    permissions.upload = true;
                } else {
                    permissions.manage = false;
                }
            }
            SharePermissionField::Manage => {
                permissions.manage = !permissions.manage;
                if permissions.manage {
                    permissions.upload = true;
                    permissions.delete = true;
                }
            }
        }
        permissions.view = true;
        permissions.download = true;
        cx.notify();
    }

    fn share_permission_row(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        field: SharePermissionField,
        cx: &mut Context<Self>,
    ) -> SettingsRow {
        let workspace = cx.entity().downgrade();
        SettingsRow::new(label).control(Toggle::new(id, checked).accent(self.accent_hex()).on_change(move |_, _, _, cx| {
            workspace.update(cx, |this, cx| this.toggle_share_permission(field, cx)).ok();
        }))
    }

    fn run_share_mutation(
        &mut self,
        api: std::sync::Arc<Api>,
        server: String,
        request: u64,
        action: &'static str,
        operation: impl FnOnce(&Api) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        cx.spawn(async move |this, cx| {
            let operation_api = api.clone();
            let result = cx
                .background_executor()
                .spawn(async move { operation(&operation_api) })
                .await;
            this.update(cx, |this, cx| {
                // The link changed on its server whether or not Settings still shows it.
                if result.is_ok() {
                    this.load_share_status(api.clone(), cx);
                }
                let active = this.active_api();
                if this.settings_panel.share_request != request
                    || !std::sync::Arc::ptr_eq(&active, &api)
                {
                    return;
                }
                this.settings_panel.busy = false;
                match result {
                    Ok(()) => this.load_shares(cx),
                    Err(error) => {
                        this.settings_panel.error = Some(format!("Could not {action}: {error}"));
                        if !matches!(
                            &this.settings_panel.shares,
                            ShareListState::Loaded {
                                server: loaded,
                                provider,
                                ..
                            } if loaded == &server
                                && std::sync::Arc::ptr_eq(provider, &api)
                        ) {
                            this.settings_panel.shares = ShareListState::Failed {
                                server,
                                provider: api.clone(),
                                error: format!("Could not {action}: {error}"),
                            };
                        }
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn create_share(&mut self, cx: &mut Context<Self>) {
        let Some(SettingsDialog::CreateShare { mut permissions, expires }) = self.settings_panel.dialog.take() else {
            return;
        };
        let path = self.settings_field(SettingsField::First).read(cx).text().trim().to_string();
        if path.is_empty() || path.contains('\0') {
            self.settings_panel.error = Some("Enter a valid file or folder path.".into());
            self.settings_panel.dialog = Some(SettingsDialog::CreateShare { permissions, expires });
            cx.notify();
            return;
        }
        permissions.view = true;
        permissions.download = true;
        if !permissions.upload {
            permissions.delete = false;
            permissions.manage = false;
        }
        if !permissions.delete {
            permissions.manage = false;
        }
        let Some((api, server, request)) = self.start_share_mutation() else {
            self.settings_panel.dialog = Some(SettingsDialog::CreateShare { permissions, expires });
            cx.notify();
            return;
        };
        let expiry = expires.seconds();
        self.run_share_mutation(
            api,
            server,
            request,
            "create share",
            move |api| {
                api.create_share(&path, permissions, expiry)
                    .map(|_| ())
                    .map_err(|error| format!("{error:#}"))
            },
            cx,
        );
    }

    fn save_share_permissions(&mut self, cx: &mut Context<Self>) {
        let Some(SettingsDialog::EditShare { id, label, mut permissions }) = self.settings_panel.dialog.take() else {
            return;
        };
        let max_upload_bytes = self.settings_field(SettingsField::First).read(cx).text().to_string();
        permissions.view = true;
        permissions.download = true;
        if !permissions.upload {
            permissions.delete = false;
            permissions.manage = false;
        }
        if !permissions.delete {
            permissions.manage = false;
        }
        let max_upload_bytes = if permissions.upload && !max_upload_bytes.trim().is_empty() {
            match max_upload_bytes.trim().parse::<i64>() {
                Ok(limit) if limit > 0 => Some(limit),
                _ => {
                    self.settings_panel.error =
                        Some("Upload limit must be a positive number of bytes.".into());
                    self.settings_panel.dialog = Some(SettingsDialog::EditShare { id, label, permissions });
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        let Some((api, server, request)) = self.start_share_mutation() else {
            self.settings_panel.dialog = Some(SettingsDialog::EditShare { id, label, permissions });
            cx.notify();
            return;
        };
        self.settings_panel.dialog = None;
        self.run_share_mutation(
            api,
            server,
            request,
            "update share permissions",
            move |api| {
                api.update_share(&id, permissions, max_upload_bytes)
                    .map(|_| ())
                    .map_err(|error| format!("{error:#}"))
            },
            cx,
        );
    }

    fn revoke_share(&mut self, cx: &mut Context<Self>) {
        let Some(SettingsDialog::RevokeShare { id, label }) = self.settings_panel.dialog.take() else {
            return;
        };
        let Some((api, server, request)) = self.start_share_mutation() else {
            self.settings_panel.dialog = Some(SettingsDialog::RevokeShare { id, label });
            cx.notify();
            return;
        };
        self.run_share_mutation(
            api,
            server,
            request,
            "revoke share",
            move |api| api.revoke_share(&id).map_err(|error| format!("{error:#}")),
            cx,
        );
    }
    fn render_settings_dialog(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = &self.settings_panel.dialog else {
            return div().into_any_element();
        };
        let has_actions = !matches!(dialog, SettingsDialog::GoogleDrive(crate::settings_state::GoogleSignIn::Choosing { advanced: false })
            if self.google_drives.config.built_in.is_none());
        let busy = self.settings_panel.busy;
        let hint = |text: &'static str| div().text_xs_tw().text_color(c(TEXT_MUTED)).child(text);
        let confirm = |id: &'static str, label: &'static str, enabled: bool, variant: ButtonVariant, cx: &mut Context<Self>| {
            Button::new(id)
                .label(label)
                .variant(variant)
                .disabled(!enabled)
                .on_click(cx.listener(|this, _, _, cx| this.submit_settings_dialog(cx)))
                .into_any_element()
        };
        let (title, body, confirm): (&'static str, AnyElement, AnyElement) = match dialog {
            SettingsDialog::EditConnection { index } => (
                if index.is_some() { "Edit server connection" } else { "Add server connection" },
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(self.settings_text_field("settings-connection-name", "Name", SettingsField::First, window, cx))
                    .child(self.settings_text_field("settings-connection-url", "Server URL", SettingsField::Second, window, cx))
                    .child(self.settings_text_field("settings-connection-code", "Pairing code", SettingsField::Code, window, cx))
                    .child(hint(if index.is_some() {
                        "From that server’s Settings → Account → Devices → Pair a desktop. Leave it blank to keep this computer’s pairing."
                    } else {
                        "From that server’s Settings → Account → Devices → Pair a desktop."
                    }))
                    .into_any_element(),
                confirm("settings-connection-save", if index.is_some() { "Save" } else { "Pair and open" }, !busy, ButtonVariant::Primary, cx),
            ),
            SettingsDialog::Pair { connection, reason } => (
                "Pair with server",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(connection.name.clone()))
                    .child(div().text_xs_tw().text_color(c(TEXT_MUTED)).child(connection.url.clone()))
                    .child(div().text_13().text_color(c(TEXT_SECONDARY)).child(reason.clone()))
                    .child(self.settings_text_field("settings-connection-code", "Pairing code", SettingsField::Code, window, cx))
                    .child(hint("From that server’s Settings → Account → Devices → Pair a desktop."))
                    .into_any_element(),
                confirm("settings-connection-pair", "Pair and open", !busy, ButtonVariant::Primary, cx),
            ),
            SettingsDialog::RemoveConnection { name, .. } => (
                "Remove server connection",
                div()
                    .text_13()
                    .text_color(c(TEXT_SECONDARY))
                    .child(format!("Remove the saved connection “{name}”? Its open tabs are not affected."))
                    .into_any_element(),
                confirm("settings-connection-confirm-remove", "Remove", true, ButtonVariant::Danger, cx),
            ),
            SettingsDialog::CreateShare { permissions, expires } => (
                "Create shared link",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.settings_text_field("settings-share-path", "File or folder path", SettingsField::First, window, cx))
                    .child(hint("View and download are always included. Upload permissions apply to folders."))
                    .child(settings_rows(vec![
                        self.share_permission_row("share-create-upload", "Allow uploads", permissions.upload, SharePermissionField::Upload, cx),
                        self.share_permission_row(
                            "share-create-delete",
                            "Allow deleting uploaded files",
                            permissions.delete,
                            SharePermissionField::Delete,
                            cx,
                        ),
                        self.share_permission_row("share-create-manage", "Full access", permissions.manage, SharePermissionField::Manage, cx),
                        SettingsRow::new("Link expiry").control(self.select(
                            "share-create-expiry",
                            *expires,
                            &ShareExpiry::OPTIONS,
                            160.,
                            cx,
                            |this, value, cx| {
                                if let Some(SettingsDialog::CreateShare { expires, .. }) = &mut this.settings_panel.dialog {
                                    *expires = value;
                                }
                                cx.notify();
                            },
                        )),
                    ]))
                    .into_any_element(),
                confirm("settings-share-create-confirm", "Create link", !busy, ButtonVariant::Primary, cx),
            ),
            SettingsDialog::EditShare { label, permissions, .. } => (
                "Edit shared-link permissions",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(label.clone()))
                    .child(hint("View and download are always included. Expiry is fixed after creation."))
                    .child(settings_rows(vec![
                        self.share_permission_row("share-edit-upload", "Allow uploads", permissions.upload, SharePermissionField::Upload, cx),
                        self.share_permission_row(
                            "share-edit-delete",
                            "Allow deleting uploaded files",
                            permissions.delete,
                            SharePermissionField::Delete,
                            cx,
                        ),
                        self.share_permission_row("share-edit-manage", "Full access", permissions.manage, SharePermissionField::Manage, cx),
                    ]))
                    .when(permissions.upload, |body| {
                        body.child(self.settings_text_field(
                            "settings-share-upload-limit",
                            "Maximum upload per file (bytes)",
                            SettingsField::First,
                            window,
                            cx,
                        ))
                        .child(hint("Leave blank to keep the server's current limit."))
                    })
                    .into_any_element(),
                confirm("settings-share-save-permissions", "Save permissions", !busy, ButtonVariant::Primary, cx),
            ),
            SettingsDialog::RevokeShare { label, .. } => (
                "Revoke shared link",
                div()
                    .text_13()
                    .text_color(c(TEXT_SECONDARY))
                    .child(format!("Revoke the link for “{label}”? Anyone using it will lose access."))
                    .into_any_element(),
                confirm("settings-share-revoke-confirm", "Revoke link", !busy, ButtonVariant::Danger, cx),
            ),
            SettingsDialog::GoogleDrive(sign_in) => {
                let (body, confirm) = self.render_google_sign_in(sign_in, window, cx);
                ("Google Drive", body, confirm)
            }
            SettingsDialog::DisconnectGoogleDrive { account, .. } => (
                "Disconnect Google Drive",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(account.clone()))
                    .child(div().text_13().text_color(c(TEXT_SECONDARY)).child("This removes access on this computer. Your files stay in Google Drive."))
                    .into_any_element(),
                confirm("settings-google-disconnect-confirm", "Disconnect Google Drive", true, ButtonVariant::Danger, cx),
            ),
            SettingsDialog::RemoveRcloneDrive { remote, .. } => (
                "Remove from BoxBox",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(crate::workspace::rclone_drives::label(remote)))
                    .child(div().text_13().text_color(c(TEXT_SECONDARY)).child("Your existing connection and files will stay in place."))
                    .into_any_element(),
                confirm("settings-rclone-remove-confirm", "Remove from BoxBox", true, ButtonVariant::Danger, cx),
            ),
            SettingsDialog::Bucket(dialog) => {
                let (body, confirm) = self.render_bucket_dialog(dialog, window, cx);
                (if dialog.editing.is_some() { "Edit bucket" } else { "Add bucket" }, body, confirm)
            }
            SettingsDialog::RemoveBucket { label, .. } => (
                "Remove from BoxBox",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_13().text_color(c(TEXT_PRIMARY)).child(label.clone()))
                    .child(div().text_13().text_color(c(TEXT_SECONDARY)).child("BoxBox forgets this bucket and its keys on this computer. Your files stay in the bucket."))
                    .into_any_element(),
                confirm("settings-bucket-remove-confirm", "Remove from BoxBox", true, ButtonVariant::Danger, cx),
            ),
        };
        div()
            .id("settings-dialog-overlay")
            .absolute()
            .inset_0()
            .key_context("SettingsDialog")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title(title)
                    .map(|modal| match dialog {
                        SettingsDialog::GoogleDrive(_) => modal.seamless().leading(gpui::img("logos/google-drive.png").size(px(26.))),
                        SettingsDialog::Bucket(bucket) => modal.seamless()
                            .when(bucket.service == crate::s3::service::Kind::Aws, |m| m.leading(gpui::img("logos/amazon-s3.png").size(px(26.))))
                            .footer(self.bucket_test_button(bucket, cx)),
                        SettingsDialog::EditConnection { .. } | SettingsDialog::Pair { .. } => modal.seamless().leading(gpui::img("logos/boxbox.png").size(px(28.))),
                        _ => modal.without_close_button(),
                    })
                    .on_close(cx.listener(|this, _, window, cx| this.cancel_settings_dialog(window, cx)))
                    .body(div().flex().flex_col().child(body).child(self.render_settings_notices()))
                    .when(has_actions, |modal| {
                        let cancel = Button::new("settings-dialog-cancel")
                            .label("Cancel")
                            .variant(ButtonVariant::Secondary)
                            .on_click(cx.listener(|this, _, window, cx| this.cancel_settings_dialog(window, cx)));
                        modal.footer(cancel).footer(confirm)
                    }),
            )
            .into_any_element()
    }

    /// Each section scrolls independently of the sidebar and close button.
    pub(crate) fn render_settings(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = match self.settings_section {
            SettingsSection::General => self.render_general_settings(window, cx).into_any_element(),
            SettingsSection::Appearance => self.render_appearance_settings(window, cx).into_any_element(),
            SettingsSection::Links => self.render_share_management(cx).into_any_element(),
            SettingsSection::Connections => self.render_connections(cx).into_any_element(),
            SettingsSection::About => self.render_about(cx).into_any_element(),
        };
        use SettingsSection::*;
        let sections = [General, Appearance, Links, Connections, About];
        let tab = |section| match section {
            General => ("settings-general", "General", "sliders-horizontal"),
            Appearance => ("settings-appearance", "Appearance", "palette"),
            Links => ("settings-links", "Shared links", "link"),
            Connections => ("settings-connections", "Connections", "server"),
            About => ("settings-about", "About", "info"),
        };
        let compact = window.viewport_size().width < px(850.);
        let inset = px(if compact { 16. } else { 40. });
        let heading = |title: &'static str| {
            div()
                .flex_none()
                .h(px(66.))
                .flex()
                .items_center()
                .text_size(px(20.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(c(TEXT_PRIMARY))
                .child(title)
        };
        let nav = div()
            .w(px(if compact { 166. } else { 210. }))
            .flex_none()
            .bg(c(SURFACE_PRIMARY))
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(if compact { 6. } else { 12. }))
            .pb(px(12.))
            .child(heading("Settings").pl(px(10.)))
            .children(sections.map(|section| {
                let (id, label, glyph) = tab(section);
                SettingsTab::new(id, label, glyph, c(self.accent_hex())).active(self.settings_section == section).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.settings_focus.focus(window, cx);
                        this.select_settings_section(section, cx);
                        if section == SettingsSection::Appearance {
                            this.sync_accent_field(this.desktop_settings.custom_accent, cx);
                        }
                        if section == SettingsSection::Links {
                            this.load_shares(cx);
                        }
                    },
                ))
            }))
            .child(div().flex_1())
            .child(
                SettingsTab::new("settings-reset-button", "Reset to defaults", "rotate-ccw", c(TEXT_SECONDARY))
                    .quiet()
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_reset_preferences(cx))),
            );
        let (_, title, _) = tab(self.settings_section);
        let body = div().flex().flex_none().h(px(660_f32.min(f32::from(window.viewport_size().height) - 34.))).child(nav).child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .child(heading(title).pl(inset))
                .child(div().id(title).flex_1().min_h_0().overflow_y_scroll().px(inset).pb(px(16.)).child(content).child(self.render_settings_notices())),
        );
        div()
            .id("settings-overlay")
            .track_focus(&self.settings_focus)
            .when(self.settings_panel.dialog.is_none(), |panel| panel.key_context("SettingsPanel"))
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .size(ModalSize::Settings)
                    .padded(false)
                    .close_selector("close-settings")
                    .on_close(cx.listener(|this, _, window, cx| this.close_settings(&crate::workspace::CloseSettings, window, cx)))
                    .body(body),
            )
            .child(self.render_settings_dialog(window, cx))
    }
}

/// `#4a9eff` or `4a9eff`.
fn parse_hex_color(text: &str) -> Option<u32> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    (hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
}

fn absolute_share_url(server: &str, share_url: &str) -> Option<String> {
    if share_url.starts_with("http://") || share_url.starts_with("https://") {
        return crate::settings_state::validate_server_url(share_url).ok();
    }
    let Some(token) = share_url.strip_prefix("/s/") else {
        return None;
    };
    if token.is_empty()
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return None;
    }
    let server = crate::settings_state::validate_server_url(server).ok()?;
    Some(format!("{}{share_url}", server.trim_end_matches('/')))
}

fn share_permission_summary(permissions: &SharePermissions) -> String {
    let mut labels = Vec::with_capacity(5);
    if permissions.view {
        labels.push("view");
    }
    if permissions.download {
        labels.push("download");
    }
    if permissions.upload {
        labels.push("upload");
    }
    if permissions.delete {
        labels.push("delete");
    }
    if permissions.manage {
        labels.push("full access");
    }
    labels.join(", ")
}
