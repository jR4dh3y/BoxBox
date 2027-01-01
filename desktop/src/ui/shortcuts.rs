//! `KeyboardShortcutsDialog.svelte`, listing the keys this app binds in
//! `workspace::bind_keys`.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, Window};

use super::TextScale;
use crate::components::{Modal, ModalSize};
use crate::theme::*;
use crate::workspace::Workspace;

const GROUPS: [(&str, &[(&str, &str)]); 3] = [
    (
        "Files and selection",
        &[
            ("Arrow keys", "Move and select"),
            ("Shift + arrows", "Extend selection"),
            ("Ctrl + arrows", "Move without selecting"),
            ("Ctrl + Space", "Select or deselect"),
            ("Home · End", "First · last item"),
            ("Page Up · Page Down", "Move a screen"),
            ("Ctrl + click", "Select or deselect"),
            ("Drag on empty space", "Select a rectangle, Ctrl adds"),
            ("Shift · Ctrl + Shift + click", "Select · add a range"),
            ("Type a name", "Jump to it"),
            ("Menu · Shift + F10", "Context menu"),
            ("Ctrl + A", "Select all"),
            ("Escape", "Clear selection or close a dialog"),
            ("Enter", "Open selected item"),
            ("Space", "Toggle Quick Look"),
            ("Alt + Enter", "Show selection details"),
            ("Ctrl + C · X · V", "Copy · Cut · Paste"),
            ("Ctrl + Shift + N · E", "New folder · New file"),
            ("Ctrl + K in a name prompt", "Switch file command"),
            ("F2", "Rename in place"),
            ("Delete", "Move to Trash when available"),
            ("Shift + Delete", "Delete permanently, without Trash"),
            ("Ctrl + S", "Select by pattern, such as *.jpg"),
            ("Ctrl + I", "Invert selection"),
            ("Ctrl + B", "Pin to Favorites"),
            ("Drag", "Move to a folder; copy to another disk"),
            ("Ctrl · Shift + Drag", "Copy · Move"),
        ],
    ),
    (
        "Browse",
        &[
            ("Ctrl + L", "Edit location"),
            ("Ctrl + F", "Search this folder"),
            ("Ctrl + K", "Find files, places and actions"),
            ("Tab · Alt + Enter", "Palette scope · Show in folder"),
            ("Alt + Left · Right · Up", "Back · Forward · Parent folder"),
            ("Right-click Back · Forward", "Places in history"),
            ("F5", "Refresh"),
            ("Ctrl + H", "Show or hide hidden files"),
            ("Ctrl + plus · minus · 0", "Zoom in · out · reset"),
            ("Ctrl + wheel", "Zoom"),
            ("Ctrl + T · W", "New tab · Close tab"),
            ("Ctrl + Tab", "Next tab"),
            ("Ctrl + Shift + Tab", "Previous tab"),
            ("F3", "Toggle split pane"),
            ("F11", "Show or hide Details"),
            ("Ctrl + ,", "Settings"),
            ("F1", "Show keyboard shortcuts"),
        ],
    ),
    ("Desktop", &[("Ctrl + Z", "Undo rename or trash"), ("Ctrl + Shift + O", "Connections")]),
];

impl Workspace {
    pub(crate) fn render_shortcuts(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let narrow = window.viewport_size().width < px(680.);
        let group = |(title, rows): (&'static str, &'static [(&'static str, &'static str)])| {
            div()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .bg(c(SURFACE_PRIMARY))
                .px(px(12.))
                .py(px(10.))
                .child(div().pb(px(6.)).text_13().font_weight(FontWeight::MEDIUM).text_color(c(TEXT_PRIMARY)).child(title))
                .children(rows.iter().map(|(keys, description)| {
                    div()
                        .flex()
                        .items_center()
                        .border_t_1()
                        .border_color(c(BORDER_SECONDARY))
                        .py(px(6.))
                        .text_xs_tw()
                        .child(
                            div().w(gpui::relative(0.48)).flex_none().pr(px(10.)).flex().child(
                                div()
                                    .rounded(px(4.))
                                    .bg(c(SURFACE_ELEVATED))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .text_color(c(TEXT_PRIMARY))
                                    .child(*keys),
                            ),
                        )
                        .child(div().flex_1().text_color(c(TEXT_SECONDARY)).child(*description))
                }))
        };
        let [files, browse, desktop] = GROUPS;
        div()
            .id("shortcuts-overlay")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title("Keyboard shortcuts")
                    .size(ModalSize::Lg)
                    .on_close(cx.listener(|this, _, _, cx| {
                        this.shortcuts_open = false;
                        cx.notify();
                    }))
                    .body(
                        div()
                            .flex()
                            .gap(px(12.))
                            .when(narrow, |layout| layout.flex_col())
                            .child(div().when(!narrow, |column| column.flex_1()).child(group(files)))
                            .child(
                                div()
                                    .when(!narrow, |column| column.flex_1())
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.))
                                    .child(group(browse))
                                    .child(group(desktop)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
