//! One keyboard entry point. The pane keeps its search, selection and scroll while this is open.

mod access;
mod actions;
mod lookup;
mod rows;
#[cfg(test)]
mod tests;

use std::{sync::Arc, time::Instant};

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, KeyBinding, ScrollHandle, Subscription, Window};

use super::{Api, FileClipboard, InputEvent, Load, LocationEditor, OpenPalette, PaneTarget, TextField, Workspace};
use crate::api::{FileInfo, RemoteAccessEntry};
use crate::pane::{Listing, Move};
use crate::search::Run;

pub(crate) use actions::Command;
pub(crate) use rows::{Row, Scope, Target};

gpui::actions!(command_palette, [Next, Previous, NextScope, PreviousScope, ShowInFolder, Choose]);

pub fn bind_keys(cx: &mut App) {
    let context = Some("CommandPalette");
    cx.bind_keys([
        KeyBinding::new("down", Next, context),
        KeyBinding::new("up", Previous, context),
        KeyBinding::new("tab", NextScope, context),
        KeyBinding::new("shift-tab", PreviousScope, context),
        KeyBinding::new("alt-enter", ShowInFolder, context),
        KeyBinding::new("enter", Choose, context),
        KeyBinding::new("ctrl-k", super::ClearSelection, context),
    ]);
}

pub(crate) struct Palette {
    pub field: Entity<TextField>,
    _subscription: Subscription,
    previous: Option<FocusHandle>,
    origin: LocationEditor,
    trash: bool,
    pub selected: Arc<Vec<FileInfo>>,
    clipboard: Option<FileClipboard>,
    access: Load<Vec<RemoteAccessEntry>>,
    pub scope: Scope,
    pub scope_change: Option<(Scope, Instant)>,
    pub query: String,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub scroll: ScrollHandle,
    moved: bool,
    pub review: Option<Review>,
    pub checking: bool,
    pub error: Option<String>,
    pub loading: LoadingState,
    pub hint: String,
    run: Arc<Run>,
    results: lookup::Matches,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadingState { Idle, Waiting, Visible }

pub(crate) struct Review {
    pub command: Command,
    pub title: &'static str,
    pub detail: Option<String>,
    pub items: Arc<Vec<FileInfo>>,
    pub destructive: bool,
    pub confirm: bool,
}

impl Palette {
    fn start_loading(&mut self, cx: &mut Context<Workspace>) {
        self.loading = LoadingState::Waiting;
        let run = self.run.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            if run.stopped() { return; }
            this.update(cx, |this, cx| {
                if let Some(palette) = this.command_palette.as_mut().filter(|p| p.loading == LoadingState::Waiting) {
                    palette.loading = LoadingState::Visible;
                    cx.notify();
                }
            }).ok();
        }).detach();
    }

    pub(crate) fn more_files(&self) -> bool {
        self.results.more
    }

    fn scroll_to_cursor(&self) {
        if !matches!(self.rows.get(self.cursor).map(|row| &row.target), Some(Target::Retry)) {
            self.scroll.scroll_to_item(self.cursor);
        }
    }
}

impl Drop for Palette {
    fn drop(&mut self) {
        self.run.stop();
    }
}

pub(super) struct Reveal {
    pane: PaneTarget,
    generation: u64,
    path: String,
}

impl Workspace {
    pub(super) fn palette_on_top(&self) -> bool {
        self.command_palette.is_some() && self.questions.is_empty() && self.devices.prompt.is_none() && self.confirm.is_none() && self.operation_dialog.is_none()
    }

    pub(crate) fn open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open() || self.inline_rename.is_some() { return; }
        self.context_menu = None;
        self.place_menu = None;
        self.history_menu = None;
        self.add_menu = None;
        self.shelf_open = false;
        self.location_completion = None;
        self.completion_generation += 1;
        let field = cx.new(|cx| TextField::new("Search", cx));
        let subscription = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            if !this.palette_on_top() { return; }
            match event {
                InputEvent::Changed => {
                    let Some(palette) = this.command_palette.as_mut() else { return };
                    palette.query = field.read(cx).text().trim().to_lowercase();
                    this.search_palette(cx);
                }
                InputEvent::Submit => this.choose_palette(false, window, cx),
                InputEvent::Cancel => this.close_palette(window, cx),
            }
        });
        let previous = window.focused(cx);
        field.focus_handle(cx).focus(window, cx);
        self.command_palette = Some(Palette {
            field, _subscription: subscription, previous, origin: LocationEditor::on(self.pane()),
            trash: self.trash_open,
            selected: Arc::new(if self.trash_open { Vec::new() } else { self.pane().selected_items() }),
            clipboard: self.file_clipboard.clone(),
            access: Load::Loading, scope: Scope::All, scope_change: None, query: String::new(), rows: Vec::new(),
            cursor: 0, scroll: ScrollHandle::new(), moved: false, review: None, checking: false,
            error: None, loading: LoadingState::Idle, hint: String::new(), run: Arc::default(), results: lookup::Matches::default(),
        });
        self.refresh_palette_access(cx);
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.command_palette.take() {
            palette.previous.as_ref().unwrap_or(&self.focus_handle).focus(window, cx);
            cx.notify();
        }
    }

    fn leave_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.location_editor = None;
        self.command_palette = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn palette_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.command_palette.as_mut() else { return };
        if palette.checking { return; }
        palette.review = None;
        palette.error = None;
        palette.field.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn step_palette(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(palette) = self.command_palette.as_mut() else { return };
        if palette.checking { return; }
        if let Some(review) = &mut palette.review {
            review.confirm = !review.confirm;
        } else if !palette.rows.is_empty() {
            let len = palette.rows.len();
            palette.cursor = (palette.cursor + if forward { 1 } else { len - 1 }) % len;
            palette.moved = true;
            palette.scroll_to_cursor();
        }
        cx.notify();
    }

    pub(super) fn step_scope(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(palette) = &self.command_palette else { return };
        if palette.review.is_some() { return self.step_palette(forward, cx); }
        let scopes = Scope::ALL;
        let index = scopes.iter().position(|s| *s == palette.scope).unwrap_or(0);
        self.set_palette_scope(scopes[(index + if forward { 1 } else { scopes.len() - 1 }) % scopes.len()], cx);
    }

    pub(crate) fn set_palette_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let Some(palette) = self.command_palette.as_mut() else { return };
        if palette.checking { return; }
        if palette.scope == scope { return; }
        palette.scope_change = Some((palette.scope, Instant::now()));
        palette.scope = scope;
        self.search_palette(cx);
    }

    fn palette_current(&self, palette: &Palette) -> bool {
        self.active_pane.0 == palette.origin.target_id && palette.origin.still_on(self.pane()) && self.trash_open == palette.trash
    }

    pub(crate) fn choose_palette(&mut self, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = &self.command_palette else { return };
        if palette.checking { return; }
        if !self.palette_current(palette) {
            self.close_palette(window, cx);
            self.set_operation_error("The active location changed. Open the command palette again.", cx);
            return;
        }
        if let Some(review) = &palette.review {
            if reveal { return; }
            if !review.confirm { return self.palette_back(window, cx); }
            return self.run_palette_command(review.command, window, cx);
        }
        let Some(row) = palette.rows.get(palette.cursor) else { return };
        if row.reason.is_some() { return; }
        if reveal && !matches!(row.target, Target::File(_) | Target::Command(Command::Reveal)) { return; }
        let target = row.target.clone();
        match target {
            Target::Command(command) => self.run_palette_command(command, window, cx),
            Target::Retry => self.refresh_palette_access(cx),
            Target::File(item) => {
                if reveal && !palette.can_reveal(&item.path, &self.pane().api) {
                    self.palette_error("You don’t have access to the containing folder.", cx);
                    return;
                }
                self.leave_palette(window, cx);
                if reveal { self.reveal_palette_file(&item.path, cx); }
                else {
                    self.trash_open = false;
                    self.activate_item(self.active_pane, item, cx);
                }
            }
            Target::Folder(api, path) => {
                self.leave_palette(window, cx);
                if Arc::ptr_eq(&api, &self.pane().api) && self.pane().path == path { self.pane_mut().clear_search(); }
                self.navigate_to(self.active_pane, api, path, cx);
            }
            Target::Device(storage) => {
                self.leave_palette(window, cx);
                self.open_storage(*storage, window, cx);
            }
        }
    }

    pub(crate) fn click_palette_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.command_palette.as_mut() else { return };
        palette.cursor = index;
        if palette.rows.get(index).is_some_and(|row| row.reason.is_some()) {
            palette.scroll_to_cursor();
            cx.notify();
            return;
        }
        self.choose_palette(false, window, cx);
    }

    fn palette_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(palette) = &mut self.command_palette {
            if palette.checking { palette.loading = LoadingState::Idle; }
            palette.checking = false;
            palette.error = Some(message.into());
            cx.notify();
        }
    }

    pub(crate) fn reveal_palette_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some((folder, _)) = path.rsplit_once('/') else { return };
        self.pane_mut().clear_search();
        self.navigate_in(self.active_pane, folder.to_string(), cx);
        self.pending_reveal = Some(Reveal { pane: self.active_pane, generation: self.pane().generation, path: path.to_string() });
    }

    pub(super) fn finish_reveal(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(reveal) = &self.pending_reveal else { return };
        let pane = self.pane();
        if reveal.pane != self.active_pane || pane.generation != reveal.generation || pane.is_searching() {
            self.pending_reveal = None;
            return;
        }
        if matches!(pane.listing, Listing::Loading) { return; }
        let index = pane.items.iter().position(|item| item.path == reveal.path);
        self.pending_reveal = None;
        if let Some(index) = index {
            self.pane_mut().move_cursor(index, Move::Select);
            self.reveal(self.active_pane, index, window);
        } else if matches!(self.pane().listing, Listing::Loaded) {
            self.set_operation_error("This item is no longer in the folder.", cx);
        }
    }
}
