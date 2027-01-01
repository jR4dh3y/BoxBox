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
/// The strip's tiles, the room between them, and the dock around them.
const TILE: f32 = 40.;
const GAP: f32 = 8.;
const TILE_RADIUS: f32 = 6.;
const STEP: f32 = TILE + GAP;
const TILE_ICON: f32 = 24.;
const DOCK_PAD: f32 = 6.;
const DOCK_MAX: f32 = 760.;
const STRIP_INNER: f32 = crate::quick_look::STRIP_H - DOCK_PAD * 2.;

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
        let journey = crate::profile::journey("quick look", || subject.item.path.clone());
        self.request_quick_look_art(PaneTarget(subject.pane), &subject.item, cx);
        let style = Style { sans: self.fonts.sans.clone(), accent: self.accent_hex() };
        self.details_preview.update(cx, |preview, cx| preview.pause(cx));
        let workspace = cx.entity();
        self.quick_look = Some(cx.new(|cx| QuickLook::new(subject, workspace, style, journey, window, cx)));
        cx.notify();
    }

    pub(crate) fn close_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drop_quick_look(cx) {
            self.focus_handle.focus(window, cx);
        }
    }

    /// Closes Quick Look and leaves the focus where it is; false when it was not open.
    pub(crate) fn drop_quick_look(&mut self, cx: &mut Context<Self>) -> bool {
        if self.quick_look.take().is_none() {
            return false;
        }
        for crop in self.strip_tiles.clear() {
            cx.drop_image(crop, None);
        }
        cx.notify();
        true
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

    /// The Details preview clicked: Quick Look on the file it shows, the one
    /// selected item, even when the cursor has moved off it.
    pub(crate) fn details_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_pane;
        let Some(pane) = self.pane_mut_by_id(target.0) else { return };
        let selected = pane.selected_items();
        let [item] = selected.as_slice() else { return };
        if let Some(index) = pane.items.iter().position(|entry| entry.path == item.path) {
            pane.move_cursor(index, Move::Focus);
        }
        self.show_quick_look(window, cx);
    }

    /// What Quick Look shows for a pane: the item under its cursor, selected or
    /// not (Ctrl+arrows move it alone), else the first selected.
    pub(crate) fn quick_look_subject(&self, pane: usize) -> Option<Subject> {
        let pane = self.pane_by_id(pane)?;
        let at_cursor = pane.active.filter(|&index| index < pane.items.len());
        let index = at_cursor.or_else(|| pane.items.iter().position(|item| pane.is_selected(&item.path)))?;
        Some(Subject { pane: pane.id, index, api: pane.api.clone(), item: pane.items[index].clone() })
    }

    /// The icon Quick Look shows when it cannot draw the file, and the
    /// thumbnail that stands in while it loads.
    pub(crate) fn request_quick_look_art(&mut self, target: PaneTarget, item: &FileInfo, cx: &mut Context<Self>) {
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()) else { return };
        self.request_item_icon(&api, item, QUICK_LOOK_ICON, cx);
        self.request_thumbnail(target, item.clone(), cx);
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

    /// The strip of the folder's items under Quick Look: a dock no wider than
    /// `width`, centred on `center` (between two items while it slides). None
    /// for a lone item.
    pub(crate) fn render_quick_look_strip(&mut self, pane: usize, current: usize, center: f32, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = PaneTarget(pane);
        let (count, api) = self.pane_by_id(pane).map(|pane| (pane.items.len(), pane.api.clone()))?;
        if count < 2 {
            return None;
        }
        let dock = (count as f32 * STEP - GAP + DOCK_PAD * 2.).min(width.min(DOCK_MAX));
        let inner = dock - DOCK_PAD * 2.;
        let half = inner / 2.;
        // When the whole folder fits it is laid out from the left, every tile in place.
        let fits = count as f32 * STEP - GAP <= inner + 0.5;
        let reach = (half / STEP).ceil() + 1.;
        let (first, last) = if fits { (0, count - 1) } else { ((center - reach).floor().max(0.) as usize, ((center + reach).ceil() as usize).min(count - 1)) };
        let mut tiles = Vec::with_capacity(last.saturating_sub(first) + 1);
        for index in first..=last {
            let Some(item) = self.pane_by_id(pane).and_then(|pane| pane.items.get(index)).cloned() else { break };
            // As grid tiles do: asking each frame keeps what is shown in the cache.
            self.request_thumbnail(target, item.clone(), cx);
            let icon = self.request_and_item_icon(target, index, TILE_ICON, cx);
            let square = self.thumbnail(&api, &item).and_then(|thumbnail| {
                let (square, evicted) = self.strip_tiles.square(&thumbnail);
                if let Some(evicted) = evicted {
                    cx.drop_image(evicted, None);
                }
                square
            });
            let picture = match (square, icon) {
                // Edge to edge: the crop is square, so its corners round with the tile's.
                (Some(square), _) => img(square).size_full().rounded(px(TILE_RADIUS)).object_fit(ObjectFit::Fill).into_any_element(),
                (None, EntryIcon::Theme(image)) => img(image).size(px(TILE_ICON)).into_any_element(),
                (None, EntryIcon::Waiting) => div().into_any_element(),
                (None, EntryIcon::Glyph) => {
                    let style = self.glyph_style(&api, &item);
                    let tone = c(style.tint.unwrap_or(if item.is_dir { FOLDER } else { TEXT_SECONDARY }));
                    emblemed(thin_icon(style.glyph, TILE_ICON, tone), style.emblem, TILE_ICON, tone).into_any_element()
                }
            };
            let selected = index == current;
            // When the whole folder does not fit, the far tiles fade out at the dock's ends.
            let offset = (index as f32 - center) * STEP;
            let x = if fits { index as f32 * STEP } else { half + offset - TILE / 2. };
            let edge = if fits { 0. } else { ((offset.abs() - (half - STEP * 1.5)) / STEP).clamp(0., 1.) };
            let rest = if selected { 1. } else { 0.6 };
            // The current item is drawn larger, in a ring; the rest sit dimmed.
            let (edge_px, top) = if selected { (TILE + 6., (STRIP_INNER - TILE - 6.) / 2.) } else { (TILE, (STRIP_INNER - TILE) / 2.) };
            let left = x - (edge_px - TILE) / 2.;
            tiles.push(
                div()
                    .id(("quick-look-tile", index))
                    .debug_selector(move || format!("quick-look-tile-{index}"))
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .size(px(edge_px))
                    .rounded(px(TILE_RADIUS + 2.))
                    .when(selected, |tile| tile.p(px(2.)).bg(crate::quick_look::glass(0.95)).shadow_md())
                    .opacity(rest * (1. - edge))
                    .when(!selected, |tile| tile.hover(|style| style.opacity(0.9)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.quick_look_select(pane, index, window, cx)))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(TILE_RADIUS))
                            .bg(gpui::rgb(0x2a2a2e))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(picture),
                    ),
            );
        }
        let tray = div().relative().size_full().overflow_hidden().children(tiles);
        Some(
            div()
                .flex_none()
                .w_full()
                .h(px(crate::quick_look::STRIP_H))
                .flex()
                .justify_center()
                .child(
                    div()
                        .w(px(dock))
                        .h_full()
                        .p(px(DOCK_PAD))
                        .rounded(px(12.))
                        .bg(gpui::black().opacity(0.28))
                        .border_1()
                        .border_color(crate::quick_look::glass(0.07))
                        .child(tray),
                )
                .into_any_element(),
        )
    }
}
