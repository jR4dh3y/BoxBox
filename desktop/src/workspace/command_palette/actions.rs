//! Commands use the same operations as the pane, including provider-specific confirmations.

use std::sync::Arc;

use gpui::{Context, Window};

use super::super::{operations::ClipboardMode, CopySelected, CreateFile, CreateFolder, CutSelected, DownloadSelected, FavoriteProvider, OpenSettings, RenameSelected, SettingsSection, ToggleSplit, ViewMode};
use super::{access, Load, Palette, Review, Row, Run, LoadingState, Target, Workspace};
use crate::api::ProviderId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    QuickLook, Reveal, Copy, Cut, Rename, Shelf, Compress, Download, Share, Properties, Delete,
    Paste, NewFolder, NewFile, Pin, Gallery, Library, Trash, Settings, Connections, AddLocation, Shortcuts, Split, List, Grid,
}

use Command::*;

const COMMANDS: &[(Command, &str, &str, &str)] = &[
    (QuickLook, "Quick Look", "eye", "Space"),
    (Reveal, "Show in folder", "folder-open", "Alt+Enter"),
    (Copy, "Copy", "copy", "Ctrl+C"),
    (Cut, "Cut", "scissors", "Ctrl+X"),
    (Rename, "Rename", "pencil", "F2"),
    (Shelf, "Add to shelf", "inbox", ""),
    (Compress, "Compress to ZIP", "file-archive", ""),
    (Download, "Download", "download", "Ctrl+D"),
    (Share, "Share", "share-2", ""),
    (Properties, "Properties", "info", "Alt+Enter"),
    (Delete, "Move to Trash", "trash-2", "Del"),
    (Paste, "Paste", "clipboard-paste", "Ctrl+V"),
    (NewFolder, "New folder", "folder-plus", "Ctrl+Shift+N"),
    (NewFile, "New file", "file-plus", "Ctrl+Shift+E"),
    (Pin, "Pin this folder to Favorites", "star", "Ctrl+B"),
    (Gallery, "Gallery", "images", ""),
    (Library, "Library", "layers", ""),
    (Trash, "Trash", "trash-2", ""),
    (Settings, "Settings", "settings", "Ctrl+,"),
    (Connections, "Connections", "server", "Ctrl+Shift+O"),
    (AddLocation, "Add location", "plus", ""),
    (Shortcuts, "Keyboard shortcuts", "keyboard", "F1"),
    (Split, "Toggle split pane", "columns-2", "F3"),
    (List, "List view", "list", ""),
    (Grid, "Grid view", "layout-grid", ""),
];

impl Command {
    pub(super) fn keywords(self) -> &'static str {
        match self {
            QuickLook => "preview",
            Reveal => "reveal containing folder",
            Delete => "delete remove",
            Compress => "zip archive",
            Trash => "bin restore",
            Connections | AddLocation => "server pair device",
            Split => "dual pane",
            _ => "",
        }
    }

    pub(super) fn for_folder(self) -> bool {
        matches!(self, Paste | NewFolder | NewFile | Pin)
    }

    pub(crate) fn navigation(self) -> bool {
        matches!(self, Gallery | Library | Trash | Settings | Connections | AddLocation | Shortcuts | Split | List | Grid)
    }

    fn label(self, workspace: &Workspace) -> &'static str {
        if self == Delete && !workspace.pane().api.capabilities().trash { return "Delete permanently"; }
        COMMANDS.iter().find(|(command, ..)| *command == self).unwrap().1
    }

    fn blocked(self, workspace: &Workspace, palette: &Palette) -> Option<&'static str> {
        let pane = workspace.pane();
        let can = pane.api.capabilities();
        let selected = &palette.selected;
        let read_only = workspace.read_only(workspace.active_pane);
        if self == Trash && !can.trash { return Some("Trash is unavailable on this provider."); }
        if matches!(self, List | Grid) && palette.trash { return Some("Leave Trash to change the folder view."); }
        if self.navigation() { return None; }
        if self.for_folder() {
            if pane.is_at_root() || pane.page.is_some() || palette.trash { return Some("Open a folder first."); }
            if self == Paste && palette.clipboard.is_none() { return Some("Copy or cut items first."); }
            if self == Pin && FavoriteProvider::for_api(&pane.api).is_none() { return Some("This provider doesn’t support favorites."); }
        } else {
            if selected.is_empty() { return Some("Select a file or folder first."); }
            if matches!(self, QuickLook | Reveal | Share) && selected.len() != 1 { return Some("Select just one item."); }
        }
        if workspace.operation_status.is_busy() && !matches!(self, QuickLook | Reveal | Properties) { return Some("Wait for the current operation to finish."); }
        if self == Share && !can.shares { return Some("Share links require a BoxBox server."); }
        if self == Compress && !pane.api.is_local() { return Some("Choose files on this computer to compress."); }
        if matches!(self, Download | Copy | Cut) && !can.download { return Some("Files here can’t be copied out."); }
        if (matches!(self, Rename | Delete | Cut | NewFolder | NewFile | Compress) && (read_only || !can.writable))
            || (self == Paste && !workspace.takes_copies(workspace.active_pane)) {
            return Some(if read_only { "This location is read-only." } else { "This location is unavailable." });
        }
        if matches!(pane.api.identity(), ProviderId::Server { .. }) {
            return match &palette.access {
                Load::Loaded(grants) => self.check_grants(grants, &pane.api, &pane.path, selected, palette.clipboard.as_ref()).err(),
                Load::Loading => Some("Checking access…"),
                Load::Failed(_) => Some("Reconnect to verify access."),
            };
        }
        None
    }

    fn review(self, workspace: &Workspace, palette: &Palette) -> Option<Review> {
        let pane = workspace.pane();
        let mut items = palette.selected.clone();
        let detail = match self {
            Delete if !pane.api.capabilities().trash => Some("This can’t be undone.".into()),
            Delete => None,
            Paste => {
                let clipboard = palette.clipboard.as_ref()?;
                items = Arc::new(clipboard.entries.iter().map(|entry| entry.item.clone()).collect());
                let verb = if clipboard.mode == ClipboardMode::Cut { "Move" } else { "Copy" };
                Some(format!("{verb} to {}", workspace.palette_path(&pane.path)))
            }
            _ if items.len() < 2 => return None,
            Compress => {
                let (parent, _) = items.first()?.path.rsplit_once('/')?;
                items.iter().any(|item| item.path.rsplit_once('/').map(|(folder, _)| folder) != Some(parent))
                    .then(|| format!("In {}", workspace.palette_path(parent)))
            }
            Copy | Cut | Shelf | Download => None,
            _ => return None,
        };
        let moving = self == Paste && palette.clipboard.as_ref().is_some_and(|files| files.mode == ClipboardMode::Cut);
        let destructive = self == Delete || moving;
        Some(Review { command: self, title: self.label(workspace), detail, items, destructive, confirm: !destructive })
    }
}

impl Workspace {
    pub(super) fn palette_commands(&self, palette: &Palette) -> Vec<Row> {
        COMMANDS.iter().map(|&(command, _, glyph, shortcut)| {
            let group = if command == Trash { "Places" } else if command.for_folder() || command.navigation() { "Actions" } else { "Selection" };
            let mut row = Row::new(command.label(self), group, glyph, Target::Command(command));
            row.reason = command.blocked(self, palette);
            row.shortcut = shortcut;
            row
        }).collect()
    }

    fn changed_since_review(&self, command: Command, palette: &Palette) -> Option<&'static str> {
        if !self.palette_current(palette) { return Some("The active location changed. Open the palette again."); }
        if command == Paste {
            let same = self.file_clipboard.as_ref().zip(palette.clipboard.as_ref()).is_some_and(|(current, reviewed)| current.same_items(reviewed));
            if !same { return Some("The clipboard changed. Review the files again."); }
        } else if !command.for_folder() {
            let pane = self.pane();
            let same = pane.selected.len() == palette.selected.len() && palette.selected.iter().all(|item| pane.selected.contains(&item.path));
            if !same { return Some("The selection changed. Review the files again."); }
        }
        command.blocked(self, palette)
    }

    pub(super) fn run_palette_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = &self.command_palette else { return };
        if command.navigation() {
            self.leave_palette(window, cx);
            return self.apply_palette_command(command, window, cx);
        }
        if let Some(reason) = self.changed_since_review(command, palette) {
            return self.palette_error(reason, cx);
        }
        if palette.review.is_none() {
            if let Some(review) = command.review(self, palette) {
                let palette = self.command_palette.as_mut().unwrap();
                palette.run.stop();
                palette.loading = LoadingState::Idle;
                palette.review = Some(review);
                palette.error = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
        }
        let api = self.pane().api.clone();
        let folder = self.pane().path.clone();
        let palette = self.command_palette.as_mut().unwrap();
        palette.run.stop();
        palette.run = Arc::new(Run::default());
        let run = palette.run.clone();
        let selected = palette.selected.clone();
        let clipboard = palette.clipboard.clone().filter(|_| command == Paste);
        palette.checking = true;
        palette.start_loading(cx);
        palette.error = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let check = run.clone();
            let verified = cx.background_executor().spawn(async move {
                access::verify(&api, &folder, command, &selected, clipboard.as_ref(), &check)
            }).await;
            this.update_in(cx, |this, window, cx| {
                if run.stopped() { return; }
                let Some(palette) = &this.command_palette else { return };
                let error = verified.err().or_else(|| this.changed_since_review(command, palette));
                if let Some(error) = error {
                    if palette.review.is_none() { gpui::Focusable::focus_handle(&palette.field, cx).focus(window, cx); }
                    return this.palette_error(error, cx);
                }
                this.leave_palette(window, cx);
                this.apply_palette_command(command, window, cx);
            }).ok();
        }).detach();
    }

    fn apply_palette_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_pane;
        match command {
            QuickLook => self.details_quick_look(window, cx),
            Reveal => if let Some(item) = self.pane().selected_items().first() { self.reveal_palette_file(&item.path, cx); },
            Copy => self.copy_selected(&CopySelected, window, cx),
            Cut => self.cut_selected(&CutSelected, window, cx),
            Rename => self.rename_selected(&RenameSelected, window, cx),
            Shelf => self.add_selection_to_shelf(target, &self.pane().selected_items(), cx),
            Compress => self.compress(target, self.pane().selected_items(), cx),
            Download => self.download_selected(&DownloadSelected, window, cx),
            Share => if let Some(item) = self.pane().selected_items().first() {
                self.settings_open = true;
                self.settings_section = SettingsSection::Links;
                self.open_create_share(item.path.clone(), cx);
            },
            Properties => self.show_properties(target, self.pane().selected_items(), cx),
            // The palette already confirmed these exact items. Recovery failures still ask separately.
            Delete => self.run_delete(target, self.pane().api.clone(), self.pane().selected_items(), false, cx),
            // Use the reviewed BoxBox clipboard, even if another app copied something meanwhile.
            Paste => self.paste_in_app(target, self.pane().path.clone(), cx),
            NewFolder => self.create_folder(&CreateFolder, window, cx),
            NewFile => self.create_file(&CreateFile, window, cx),
            Pin => self.add_favorite(&super::super::AddFavorite, window, cx),
            Gallery | Library => {
                let page = if command == Gallery { crate::pane::Page::Gallery } else { crate::pane::Page::Library };
                self.open_page(target,self.catalog_provider(),page,cx);
            }
            Trash => self.open_trash(cx),
            Settings | Connections => {
                self.open_settings(&OpenSettings, window, cx);
                if command == Connections { self.settings_section = SettingsSection::Connections; }
            }
            AddLocation => self.open_add_location(window, cx),
            Shortcuts => self.shortcuts_open = true,
            Split => self.toggle_split(&ToggleSplit, window, cx),
            List | Grid => self.choose_view_mode(target, if command == List { ViewMode::List } else { ViewMode::Grid }, cx),
        }
        cx.notify();
    }
}
