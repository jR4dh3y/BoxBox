//! The Details panel under the toolbar, as Dolphin's Information panel (F11):
//! the active pane's selection, or the folder when nothing is selected. From
//! the top: the preview, the name, then the details as label and value columns.
//! A single file's preview is the file itself (`quick_look/panel.rs`), with
//! its thumbnail until that loads. Dragging the panel's left edge sizes it.

use std::time::Duration;

use gpui::{div, img, prelude::*, px, AnyElement, Context, DragMoveEvent, ObjectFit, SharedString, Window};

use super::{thin_icon, TextScale};
use crate::api::FileInfo;
use crate::components::{emblemed, EntryIcon};
use crate::format::{file_size, full_date, type_description};
use crate::theme::*;
use crate::workspace::Workspace;

pub(crate) const DETAILS_WIDTH: f32 = 260.;
const MIN_WIDTH: f32 = 200.;
/// At most this, and half the window.
const MAX_WIDTH: f32 = 640.;
/// The browser beside the panel keeps at least this.
const BROWSER_MIN: f32 = 200.;
const PADDING: f32 = 16.;
/// The strip at the left edge that a drag sizes the panel by.
const GRIP: f32 = 6.;
/// A resize is saved once the edge rests this long.
const SAVE_DELAY: Duration = Duration::from_millis(400);
const PREVIEW_HEIGHT: f32 = 128.;
const ICON_SIZE: f32 = 64.;

/// Wide enough for "Modified", so every value starts on one line.
const LABEL_WIDTH: f32 = 56.;

/// The label in its column, the value beside it, wrapping under itself.
fn row(label: &'static str, value: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .py(px(8.)).border_t_1().border_color(c(BORDER_SECONDARY))
        .child(div().w(px(LABEL_WIDTH)).flex_none().text_color(c(TEXT_SECONDARY)).child(label))
        .child(div().flex_1().min_w_0().text_right().text_color(c(TEXT_PRIMARY)).child(value))
}

/// "Details" over its rows.
fn rows(children: Vec<gpui::Div>) -> gpui::Div {
    div()
        .mt(px(16.)).rounded(px(12.)).bg(c(SURFACE_PRIMARY)).px(px(12.)).py(px(8.))
        .flex()
        .flex_col()
        .child(div().mb(px(4.)).text_13().font_weight(gpui::FontWeight::MEDIUM).text_color(c(TEXT_PRIMARY)).child("Details"))
        .children(children)
}

/// The name, and a line under it when there is one.
fn title(name: impl IntoElement, under: impl Into<SharedString>) -> gpui::Div {
    let under = under.into();
    div()
        .flex()
        .flex_col()
        .child(div().w_full().text_sm_tw().font_weight(gpui::FontWeight::SEMIBOLD).text_color(c(TEXT_PRIMARY)).child(name))
        .when(!under.is_empty(), |title| title.child(div().mt(px(2.)).text_color(c(TEXT_SECONDARY)).child(under)))
}

/// The panel's left edge being dragged.
struct DetailsResize;

/// The drag draws nothing under the pointer; the panel itself follows it.
struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

fn parent(path: &str) -> String {
    path.rsplit_once('/').map(|(parent, _)| parent.to_string()).unwrap_or_default()
}

impl Workspace {
    /// Starts making what the panel draws for a single item: its thumbnail and its icon.
    pub(crate) fn request_details_preview(&mut self, cx: &mut Context<Self>) {
        if !self.preferences.details_panel || self.trash_open {
            return;
        }
        let target = self.active_pane;
        let pane = self.pane();
        let items = pane.selected_items();
        let [item] = items.as_slice() else { return };
        let (item, api) = (item.clone(), pane.api.clone());
        self.request_thumbnail(target, item.clone(), cx);
        self.request_item_icon(&api, &item, ICON_SIZE, cx);
    }

    /// The panel's width: as last dragged, within its limits and half the window.
    pub(crate) fn details_width(&self, window: &Window) -> f32 {
        self.preferences.details_width.clamp(MIN_WIDTH, self.details_most(window))
    }

    /// The widest the panel goes: its limit, half the window, and what leaves
    /// the browser beside it room, in a split window too.
    fn details_most(&self, window: &Window) -> f32 {
        let beside = self.browser_width(window) - BROWSER_MIN - 1.;
        MAX_WIDTH.min(f32::from(window.viewport_size().width) / 2.).min(beside).max(MIN_WIDTH)
    }

    fn resize_details(&mut self, width: f32, window: &Window, cx: &mut Context<Self>) {
        let width = width.round().clamp(MIN_WIDTH, self.details_most(window));
        if width == self.preferences.details_width {
            return;
        }
        self.preferences.details_width = width;
        self.details_resized += 1;
        let resized = self.details_resized;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            this.update(cx, |this, cx| {
                if this.details_resized == resized {
                    this.save_preferences(cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The panel while it is open, opening or closing.
    pub(crate) fn render_details(&self, window: &gpui::Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Asks for frames while it moves; the panel and the panes read one share.
        crate::components::motion::progress(self.details_toggled, crate::components::motion::PANEL, window, cx);
        let open = self.details_share();
        let pane = self.pane();
        let selected = if self.trash_open || open <= 0. { Vec::new() } else { pane.selected_items() };
        if !matches!(selected.as_slice(), [item] if !item.is_dir) {
            self.details_preview.update(cx, |preview, cx| preview.clear(cx));
        }
        if open <= 0. {
            return None;
        }
        let width = self.details_width(window);
        let body = match selected.as_slice() {
            [item] => self.single_details(item, width - PADDING * 2., window, cx),
            [] => self.folder_details(cx),
            items => self.many_details(items, cx),
        };
        let grip = div()
            .id("details-grip")
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(px(GRIP))
            .cursor(gpui::CursorStyle::ResizeColumn)
            .on_drag(DetailsResize, |_, _, _, cx| cx.new(|_| NoPreview));
        // The pane under the pointer takes a press in the capture phase, and this
        // panel sits in the rightmost pane. It describes the active pane, so a
        // press here keeps that one active and the panel keeps its file.
        let described = self.active_pane;
        let panel = div()
            .id("details-panel")
            .debug_selector(|| "details-panel".into())
            .capture_any_mouse_down(cx.listener(move |this, _, _, _| this.active_pane = described))
            .relative()
            .w(px(width))
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(c(BORDER_SECONDARY))
            .bg(self.chrome_background())
            .child(div().id("details-body").size_full().overflow_y_scroll().text_xs_tw().p(px(PADDING)).child(body))
            .child(grip);
        // It opens by its width, so the contents beside it make room as it comes
        // and take it back as it goes; the panel itself is drawn whole and slides
        // out from the right edge.
        Some(
            div()
                .flex()
                .justify_end()
                .flex_none()
                .h_full()
                .w(px(width * open))
                .overflow_hidden()
                .opacity(open)
                .on_drag_move(cx.listener(|this, event: &DragMoveEvent<DetailsResize>, window, cx| {
                    // The panel's right edge stays; its left follows the pointer.
                    let width = f32::from(event.bounds.right() - event.event.position.x);
                    this.resize_details(width, window, cx);
                }))
                .child(panel)
                .into_any_element(),
        )
    }

    fn preview(&self, item: &FileInfo) -> gpui::Div {
        let pane = self.pane();
        let frame = div().h(px(PREVIEW_HEIGHT)).w_full().flex().items_center().justify_center().overflow_hidden().rounded(px(6.));
        match self.thumbnail(&pane.api, item) {
            Some(image) => frame.child(img(image).size_full().object_fit(ObjectFit::Contain)),
            None => match self.item_icon(&pane.api, item, ICON_SIZE) {
                EntryIcon::Theme(image) => frame.child(img(image).size(px(ICON_SIZE))),
                EntryIcon::Waiting => frame,
                EntryIcon::Glyph => {
                    let style = self.glyph_style(&pane.api, item);
                    let tone = c(style.tint.unwrap_or(if item.is_dir { FOLDER } else { TEXT_SECONDARY }));
                    frame.child(emblemed(thin_icon(style.glyph, ICON_SIZE, tone), style.emblem, ICON_SIZE, tone))
                }
            },
        }
    }

    fn single_details(&self, item: &FileInfo, width: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let api = self.pane().api.clone();
        let mut facts = api.facts(&item.path);
        let google_kind = facts.iter().position(|(label, _)| *label == "Kind").map(|index| facts.remove(index).1);
        let kind = google_kind.unwrap_or_else(|| if item.is_dir { "Folder".to_string() } else { type_description(&item.name).into_owned() });
        let representation = api.representation(item, crate::api::Purpose::Copy);
        let mut details = vec![row("Type", self.selectable("details-type", kind, cx))];
        // A Google Doc has no size until it is converted.
        if !item.is_dir && representation.form != crate::api::Form::Export {
            details.push(row("Size", self.selectable("details-size", file_size(item.size), cx)));
        }
        details.push(row("Location", self.selectable("details-location", self.location_label(&parent(&item.path)), cx)));
        details.push(row("Modified", self.selectable("details-modified", full_date(item.mod_time), cx)));
        details.extend(facts.into_iter().map(|(label, value)| row(label, value)));
        // One that gives no bytes says why, as Quick Look does, and opens on its provider's website.
        let web = representation.unavailable().filter(|_| !item.is_dir && api.web_link(&item.path).is_some()).map(|reason| {
            let (api, item) = (api.clone(), item.clone());
            div()
                .mt(px(12.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .child(div().text_color(c(TEXT_SECONDARY)).child(self.selectable("details-web-reason", reason.to_string(), cx)))
                .child(
                    crate::components::Button::new("details-open-web")
                        .label("Open in Google Drive")
                        .on_click(cx.listener(move |this, _, _, cx| this.open_on_web(&api, &item, cx))),
                )
        });
        let name = self.selectable("details-name", item.name.clone(), cx);
        let preview = if item.is_dir {
            self.preview(item)
        } else if self.quick_look.is_some() {
            // Hidden behind Quick Look, which loads the file itself; closing it renders this again.
            self.preview(item)
        } else {
            let panel = crate::quick_look::panel::Panel { width, scale_factor: window.scale_factor(), accent: self.accent_hex() };
            let thumbnail = self.thumbnail(&api, item);
            self.details_preview.update(cx, |preview, cx| preview.show(&api, item, thumbnail, panel, cx));
            if self.details_preview.read(cx).claims() { div().child(self.details_preview.clone()) } else { self.preview(item) }
        };
        div().flex().flex_col().child(preview).child(div().mt(px(12.)).child(title(name, ""))).children(web).child(rows(details))
    }

    fn folder_details(&self, cx: &mut Context<Self>) -> gpui::Div {
        let pane = self.pane();
        let (name, under) = if self.trash_open {
            ("Trash".to_string(), String::new())
        } else if pane.is_at_root() {
            ("Overview".to_string(), String::new())
        } else {
            (self.location_label(&pane.path), counted(pane.items.len(), "item"))
        };
        div()
            .flex()
            .flex_col()
            .child(title(self.selectable("details-name", name, cx), under))
            .child(div().mt(px(14.)).text_color(c(TEXT_MUTED)).child("Select an item to see its details."))
    }

    fn many_details(&self, items: &[FileInfo], cx: &mut Context<Self>) -> gpui::Div {
        const LISTED: usize = 50;
        let folders = items.iter().filter(|item| item.is_dir).count();
        let files = items.len() - folders;
        let bytes: u64 = items.iter().filter(|item| !item.is_dir).map(|item| item.size).sum();
        let mut details = vec![row("Files", files.to_string()), row("Folders", folders.to_string())];
        // Folders are not walked here; Properties counts what is inside them.
        details.push(row("Size", if folders > 0 { format!("{}, files only", file_size(bytes)) } else { file_size(bytes) }));
        div()
            .flex()
            .flex_col()
            .child(title(format!("{} items selected", items.len()), ""))
            .child(rows(details))
            .child(
                div()
                    .mt(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_color(c(TEXT_SECONDARY))
                    .child(div().mb(px(2.)).text_13().font_weight(gpui::FontWeight::MEDIUM).text_color(c(TEXT_PRIMARY)).child("Selected"))
                    .children(items.iter().take(LISTED).enumerate().map(|(index, item)| div().truncate().child(self.selectable(format!("details-selected-{index}"), item.name.clone(), cx))))
                    .when(items.len() > LISTED, |list| list.child(div().text_color(c(TEXT_MUTED)).child(format!("and {} more", items.len() - LISTED)))),
            )
    }

    /// A virtual path as the path bar names it: the drive or place, then the folders under it.
    fn location_label(&self, path: &str) -> String {
        let crumbs = self.breadcrumbs(self.active_pane);
        match crumbs.first() {
            Some(root) if path == root.path || path.starts_with(&format!("{}/", root.path)) => {
                let below = self.pane().api.display_path(path);
                let skipped = root.path.split('/').count();
                let rest: String = below.split('/').skip(skipped).map(|segment| format!("/{segment}")).collect();
                format!("{}{rest}", root.label)
            }
            _ => path.to_string(),
        }
    }
}

fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

