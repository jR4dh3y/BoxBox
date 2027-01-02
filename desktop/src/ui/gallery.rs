use super::{icon, TextScale};
use crate::catalog::Kind;
use crate::components::{Button, ButtonSize, ButtonVariant, ContextMenu, MenuItem, Select};
use crate::theme::*;
use crate::workspace::library::LibraryAction;
use crate::workspace::operations::PaneTarget;
use crate::workspace::pages::{Gallery, MediaFilter, PageData};
use crate::workspace::Workspace;
use gpui::{
    anchored, deferred, div, img, point, prelude::*, px, uniform_list, AnchoredPositionMode, AnyElement, Context, FontWeight,
    ObjectFit, Window,
};

fn month_label(year: i32, month: u32, short: bool) -> String {
    chrono::NaiveDate::from_ymd_opt(year, month, 1).map_or_else(
        || "Unknown date".into(),
        |d| d.format(if short { "%b %Y" } else { "%B %Y" }).to_string(),
    )
}

impl Workspace {
    fn gallery_controls(&self, target: PaneTarget, gallery: &Gallery, cx: &mut Context<Self>) -> AnyElement {
        let pane = self.pane_by_id(target.0).unwrap_or_else(|| self.pane());
        let view = &pane.gallery;
        let api = pane.api.clone();
        let query = view.query();
        let save = Button::new("gallery-save")
            .label("Save as smart folder")
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.library_dialog(target, LibraryAction::Smart(api.clone(), query.clone()), window, cx)
            }));
        let mut controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .px(px(12.))
            .py(px(8.))
            .flex_none();
        for (filter, label) in MediaFilter::OPTIONS {
            let mut next = view.clone();
            next.filter = filter;
            controls = controls.child(
                Button::new(label)
                    .size(ButtonSize::Sm)
                    .label(label)
                    .variant(if view.filter == filter {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_gallery_view(target, next.clone(), cx))),
            );
        }
        let label = gallery
            .folders
            .iter()
            .find(|folder| Some(&folder.path) == view.scope.as_ref())
            .map_or("All indexed folders", |folder| folder.name.as_str());
        let scope = Select::new("gallery-scope", label.to_owned()).on_press(cx.listener(move |this, _, _, cx| {
            this.open_select = Some("gallery-scope");
            cx.notify();
        }));
        let mut slot = div().relative().w(px(180.)).child(scope);
        if self.open_select == Some("gallery-scope") && self.active_pane == target {
            let options = std::iter::once((None, "All indexed folders".to_owned()))
                .chain(gallery.folders.iter().map(|f| (Some(f.path.clone()), f.name.clone())));
            let items = options
                .enumerate()
                .map(|(i, (scope, label))| {
                    let mut next = view.clone();
                    next.scope = scope;
                    MenuItem::action(("scope", i), label).on_select(cx.listener(move |this, _, _, cx| {
                        this.open_select = None;
                        this.set_gallery_view(target, next.clone(), cx);
                        cx.notify();
                    }))
                })
                .collect();
            slot = slot.child(
                div().absolute().top_0().left_0().child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(point(px(0.), px(30.)))
                            .snap_to_window()
                            .child(
                                div()
                                    .id("gallery-options")
                                    .occlude()
                                    .min_w(px(180.))
                                    .max_h(px(320.))
                                    .overflow_y_scroll()
                                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                        this.open_select = None;
                                        cx.notify();
                                    }))
                                    .child(ContextMenu::new(items)),
                            ),
                    )
                    .with_priority(3),
                ),
            );
        }
        controls.child(slot).child(div().ml_auto().child(save)).into_any_element()
    }

    pub(crate) fn render_gallery(&self, target: PaneTarget, gallery: &Gallery, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pane = self.pane_by_id(target.0).unwrap_or_else(|| self.pane());
        let width = (self.pane_width(target, window) - 110.).max(80.);
        let columns = ((width / 120.) as usize).max(1);
        let edge = (width / columns as f32).floor() - 2.;
        let mut starts = Vec::new();
        let mut rows = 0;
        let mut rail = div()
            .id("gallery-months")
            .w(px(88.))
            .flex_none()
            .overflow_y_scroll()
            .text_xs_tw()
            .text_color(c(TEXT_SECONDARY));
        for (i, group) in gallery.groups.iter().enumerate() {
            let start = rows;
            starts.push(start);
            rows += group.len.div_ceil(columns);
            let scroll = pane.grid_scroll.clone();
            rail = rail.child(
                div()
                    .id(("month", i))
                    .p(px(5.))
                    .cursor_pointer()
                    .hover(|s| s.text_color(c(TEXT_PRIMARY)))
                    .child(month_label(group.year, group.month, true))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        scroll.scroll_to_item(start, gpui::ScrollStrategy::Top);
                        cx.notify();
                    })),
            );
        }
        let grid = uniform_list(
            "gallery-grid",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(PageData::Gallery(data)) = this.pane_by_id(target.0).map(|pane| pane.page_data.clone()) else {
                    return Vec::new();
                };
                range
                    .filter_map(|row| {
                        let i = starts.partition_point(|start| *start <= row).checked_sub(1)?;
                        let group = data.groups.get(i)?;
                        let start = group.start + (row - starts[i]) * columns;
                        let end = (start + columns).min(group.start + group.len);
                        let heading = div()
                            .h(px(26.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_13()
                            .when(row == starts[i], |h| {
                                h.child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(month_label(group.year, group.month, false)),
                                )
                                .child(div().text_color(c(TEXT_SECONDARY)).child(group.count.to_string()))
                            });
                        Some(
                            div().h(px(edge + 28.)).child(heading).child(
                                div()
                                    .flex()
                                    .gap(px(2.))
                                    .children((start..end).filter_map(|index| this.media_tile(target, index, edge, cx))),
                            ),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&pane.grid_scroll)
        .size_full();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.gallery_controls(target, gallery, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .pl(px(12.))
                    .when(rows == 0, |grid| {
                        grid.child(
                            div()
                                .p(px(16.))
                                .text_13()
                                .text_color(c(TEXT_MUTED))
                                .child("No photos or videos found"),
                        )
                    })
                    .when(rows > 0, |body| body.child(div().flex_1().min_w_0().child(grid)).child(rail)),
            )
            .into_any_element()
    }

    pub(super) fn media_tile(&mut self, target: PaneTarget, index: usize, edge: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let file = self.pane_by_id(target.0)?.items.get(index)?.clone();
        self.request_thumbnail(target, file.clone(), cx);
        let pane = self.pane_by_id(target.0)?;
        let mut tile = div()
            .id(("media", index))
            .relative()
            .size(px(edge))
            .flex_none()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(c(SURFACE_SECONDARY))
            .cursor_pointer();
        tile = match self.thumbnail(&pane.api, &file) {
            Some(image) => tile.child(img(image).size_full().object_fit(ObjectFit::Cover)),
            None => tile.child(icon(self.glyph_style(&pane.api, &file).glyph, 28., c(TEXT_MUTED))),
        };
        let renaming = self.renaming(target, &file.path);
        if !renaming && pane.found.kind(&file) == Kind::Video {
            let duration = match &pane.page_data {
                PageData::Gallery(data) => data.durations.get(&file.path).copied(),
                _ => pane.found.durations.get(&file.path).copied(),
            };
            tile = tile.child(
                div()
                    .absolute()
                    .bottom(px(4.))
                    .right(px(4.))
                    .flex()
                    .gap(px(4.))
                    .items_center()
                    .rounded(px(4.))
                    .p(px(3.))
                    .bg(gpui::rgba(0x000000aa))
                    .text_color(gpui::rgb(0xffffff))
                    .text_xs_tw()
                    .child(icon("video", 14., gpui::rgb(0xffffff)))
                    .when_some(duration, |tag, ms| tag.child(format!("{}:{:02}", ms / 60000, ms / 1000 % 60))),
            );
        }
        if renaming {
            tile = tile.child(
                div()
                    .absolute()
                    .left(px(2.))
                    .right(px(2.))
                    .bottom(px(2.))
                    .rounded(px(4.))
                    .bg(c(SURFACE_PRIMARY))
                    .p(px(2.))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(crate::components::rename_box(self.rename_field.clone())),
            );
        }
        let path = file.path;
        Some(
            tile.when(pane.is_selected(&path), |t| t.border_2().border_color(c(self.accent_hex())))
                .tooltip(crate::components::Tooltip::text(file.name))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.show_item_context_menu(target, index, event.position, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_click(cx.listener(move |this, event, _, cx| {
                    this.active_pane = target;
                    this.activate_list_item(index, &path, false, event, cx)
                }))
                .into_any_element(),
        )
    }
}
