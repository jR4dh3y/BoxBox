//! The workspace's side of Quick Look: Space opens it over the folder, and it
//! shows the item under the active pane's cursor, which its keys and strip move.

use gpui::{div, img, prelude::*, px, AnyElement, Context, ObjectFit, Window};

use super::keyboard::ToggleQuickLook;
use super::operations::PaneTarget;
use super::Workspace;
use crate::api::FileInfo;
use crate::components::{emblemed, EntryIcon};
use crate::pane::Move;
use crate::quick_look::{QuickLook, Style, Subject};
use crate::theme::*;
use crate::ui::thin_icon;

/// The icon size Quick Look shows for a type it cannot draw.
pub(crate) const QUICK_LOOK_ICON: f32 = 128.;
/// The strip's tiles, and the distance from one to the next.
const TILE: f32 = 52.;
const STEP: f32 = 60.;
const TILE_ICON: f32 = 32.;

impl Workspace {
    pub(crate) fn toggle_quick_look(&mut self, _: &ToggleQuickLook, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_look.is_some() {
            self.close_quick_look(window, cx);
        } else {
            self.show_quick_look(window, cx);
        }
    }

    /// Opens Quick Look on the cursor's item.
    pub(crate) fn show_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_look.is_some() || self.trash_open || self.dialog_open() {
            return;
        }
        let Some(subject) = self.quick_look_subject(self.active_pane.0) else { return };
        self.request_quick_look_art(PaneTarget(subject.pane), &subject.item, cx);
        let style = Style { mono: self.fonts.mono.clone(), accent: self.accent_hex() };
        let workspace = cx.entity();
        self.quick_look = Some(cx.new(|cx| QuickLook::new(subject, workspace, style, window, cx)));
        cx.notify();
    }

    pub(crate) fn close_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_look.take().is_some() {
            self.focus_handle.focus(window);
            cx.notify();
        }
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
        self.context_menu = None;
        self.show_quick_look(window, cx);
    }

    /// What Quick Look shows for a pane: the item under its cursor, else the first selected.
    pub(crate) fn quick_look_subject(&self, pane: usize) -> Option<Subject> {
        let pane = self.pane_by_id(pane)?;
        let at_cursor = pane.active.filter(|&index| pane.items.get(index).is_some_and(|item| pane.is_selected(&item.path)));
        let index = at_cursor.or_else(|| pane.items.iter().position(|item| pane.is_selected(&item.path)))?;
        Some(Subject { pane: pane.id, index, api: pane.api.clone(), item: pane.items[index].clone() })
    }

    /// The icon Quick Look shows when it cannot draw the file nor has a thumbnail of it.
    pub(crate) fn request_quick_look_art(&mut self, target: PaneTarget, item: &FileInfo, cx: &mut Context<Self>) {
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()) else { return };
        self.request_item_icon(&api, item, QUICK_LOOK_ICON, cx);
    }

    /// Arrow keys in Quick Look: the previous or next item, selected alone, as in the folder.
    pub(crate) fn quick_look_step(&mut self, pane: usize, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.pane_by_id(pane) else { return };
        let Some(index) = found.cursor_step(delta) else { return };
        self.quick_look_select(pane, index, window, cx);
    }

    /// A tile in Quick Look's strip, or an arrow key: that item, selected alone.
    pub(crate) fn quick_look_select(&mut self, pane: usize, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.pane_mut_by_id(pane) else { return };
        found.move_cursor(index, Move::Select);
        self.reveal(PaneTarget(pane), index, window);
        cx.notify();
    }

    /// The strip of the folder's items under Quick Look, `width` wide, centred
    /// on `center` (between two items while it slides). None for a lone item.
    pub(crate) fn render_quick_look_strip(&mut self, pane: usize, current: usize, center: f32, width: f32, accent: u32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = PaneTarget(pane);
        let (count, api) = self.pane_by_id(pane).map(|pane| (pane.items.len(), pane.api.clone()))?;
        if count < 2 {
            return None;
        }
        let reach = (width / STEP / 2.).ceil() + 1.;
        let first = (center - reach).floor().max(0.) as usize;
        let last = ((center + reach).ceil() as usize).min(count - 1);
        let mut tiles = Vec::with_capacity(last.saturating_sub(first) + 1);
        for index in first..=last {
            let Some(item) = self.pane_by_id(pane).and_then(|pane| pane.items.get(index)).cloned() else { break };
            // As grid tiles do: asking each frame keeps what is shown in the cache.
            self.request_thumbnail(target, item.clone(), cx);
            let icon = self.request_and_item_icon(target, index, TILE_ICON, cx);
            let picture = match (self.thumbnail(&api, &item), icon) {
                (Some(thumbnail), _) => img(thumbnail).size_full().rounded(px(6.)).object_fit(ObjectFit::Cover).into_any_element(),
                (None, EntryIcon::Theme(image)) => img(image).size(px(TILE_ICON)).into_any_element(),
                (None, EntryIcon::Waiting) => div().into_any_element(),
                (None, EntryIcon::Glyph) => {
                    let style = self.glyph_style(&api, &item);
                    let tone = c(style.tint.unwrap_or(if item.is_dir { FOLDER } else { TEXT_SECONDARY }));
                    emblemed(thin_icon(style.glyph, TILE_ICON, tone), style.emblem, TILE_ICON, tone).into_any_element()
                }
            };
            let selected = index == current;
            let x = width / 2. + (index as f32 - center) * STEP - TILE / 2.;
            tiles.push(
                div()
                    .id(("quick-look-tile", index))
                    .debug_selector(move || format!("quick-look-tile-{index}"))
                    .absolute()
                    .left(px(x))
                    .top(px(if selected { 0. } else { 5. }))
                    .size(px(TILE))
                    .p(px(2.))
                    .rounded(px(8.))
                    // Cover draws past the tile; this keeps it inside.
                    .overflow_hidden()
                    .border_2()
                    .border_color::<gpui::Hsla>(if selected { c(accent).into() } else { gpui::transparent_black() })
                    .bg(crate::quick_look::glass(0.08))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(if selected { 1. } else { 0.62 })
                    .hover(|style| style.opacity(1.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.quick_look_select(pane, index, window, cx)))
                    .child(picture),
            );
        }
        Some(div().flex_none().relative().w_full().h(px(crate::quick_look::STRIP_H)).overflow_hidden().children(tiles).into_any_element())
    }
}
