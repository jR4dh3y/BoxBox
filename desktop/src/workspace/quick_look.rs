//! The workspace's side of Quick Look: Space opens or closes the window, which
//! shows the item under the active pane's cursor and moves that cursor.

use gpui::{Context, Window, WindowHandle};

use super::keyboard::ToggleQuickLook;
use super::operations::PaneTarget;
use super::Workspace;
use crate::api::FileInfo;
use crate::pane::Move;
use crate::quick_look::{QuickLook, Style, Subject};

/// The icon size Quick Look shows for a type it cannot draw.
pub(crate) const QUICK_LOOK_ICON: f32 = 128.;

impl Workspace {
    pub(crate) fn toggle_quick_look(&mut self, _: &ToggleQuickLook, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.quick_look.take() {
            if handle.update(cx, |_, window, _| window.remove_window()).is_ok() {
                return;
            }
        }
        self.show_quick_look(window, cx);
    }

    /// Opens Quick Look on the cursor's item, or brings it forward when open.
    pub(crate) fn show_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = &self.quick_look {
            if handle.update(cx, |_, window, _| window.activate_window()).is_ok() {
                return;
            }
        }
        if self.trash_open || self.dialog_open() {
            return;
        }
        let Some(subject) = self.quick_look_subject(self.active_pane.0) else { return };
        let Some(main_window) = window.window_handle().downcast::<Workspace>() else { return };
        self.request_quick_look_art(PaneTarget(subject.pane), &subject.item, cx);
        let style = Style { sans: self.fonts.sans.clone(), mono: self.fonts.mono.clone(), accent: self.accent_hex() };
        let display = window.display(cx).map(|display| display.id());
        let workspace = cx.entity();
        // The new window draws as it opens and reads the workspace, so not inside this update.
        cx.defer(move |cx| {
            let handle: Option<WindowHandle<QuickLook>> = crate::quick_look::open(subject, workspace.clone(), main_window, style, display, cx);
            workspace.update(cx, |this, _| this.quick_look = handle);
        });
    }

    /// The item menu's Quick Look: the item the menu is for.
    pub(crate) fn context_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, items)) = self.context_selection() else { return };
        let [item] = items.as_slice() else { return };
        let Some(pane) = self.pane_mut_by_id(target.0) else { return };
        if let Some(index) = pane.items.iter().position(|entry| entry.path == item.path) {
            pane.move_cursor(index, Move::Focus);
        }
        self.active_pane = target;
        self.show_quick_look(window, cx);
    }

    /// What Quick Look shows for a pane: the item under its cursor, else the first selected.
    pub(crate) fn quick_look_subject(&self, pane: usize) -> Option<Subject> {
        let pane = self.pane_by_id(pane)?;
        let item = pane.active_item().filter(|item| pane.is_selected(&item.path)).or_else(|| pane.selected_items().into_iter().next())?;
        Some(Subject { pane: pane.id, api: pane.api.clone(), item })
    }

    /// The icon Quick Look shows when it cannot draw the file nor has a thumbnail of it.
    pub(crate) fn request_quick_look_art(&mut self, target: PaneTarget, item: &FileInfo, cx: &mut Context<Self>) {
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()) else { return };
        self.request_item_icon(&api, item, QUICK_LOOK_ICON, cx);
    }

    /// Arrow keys in Quick Look: the previous or next item, selected alone, as in the folder.
    pub(crate) fn quick_look_step(&mut self, pane: usize, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.pane_mut_by_id(pane) else { return };
        let Some(index) = found.cursor_step(delta) else { return };
        found.move_cursor(index, Move::Select);
        self.reveal(PaneTarget(pane), index, window);
        cx.notify();
    }
}
