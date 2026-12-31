use super::{icon, TextScale};
use crate::catalog::{
    results::{Results, Tab},
    Query,
};
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::theme::*;
use crate::workspace::library::LibraryAction;
use crate::workspace::operations::PaneTarget;
use crate::workspace::Workspace;
use gpui::{div, prelude::*, px, uniform_list, AnyElement, Context, FontWeight, HighlightStyle, StyledText, Window};

impl Workspace {
    pub(crate) fn render_results(
        &self,
        target: PaneTarget,
        results: &Results,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane = self.pane_by_id(target.0).unwrap_or_else(|| self.pane());
        let mut tabs = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(14.))
            .px(px(12.))
            .py(px(6.))
            .text_xs_tw();
        for (tab, title) in Tab::OPTIONS {
            let count = results.groups[tab as usize].len();
            if count == 0 {
                continue;
            }
            let label = if tab == Tab::All {
                title.to_string()
            } else {
                format!("{title} {count}")
            };
            tabs = tabs.child(
                div()
                    .id(title)
                    .debug_selector(move || format!("results-{title}"))
                    .cursor_pointer()
                    .text_color(c(TEXT_MUTED))
                    .when(results.tab == tab, |entry| {
                        entry.font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT_PRIMARY))
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(pane) = this.pane_mut_by_id(target.0) {
                            pane.show_tab(tab);
                        }
                        cx.notify();
                    })),
            );
        }
        let query = Query {
            scope: vec![pane.path.clone()],
            text: pane.search_input.clone(),
            ..Default::default()
        };
        let api = pane.api.clone();
        let save = Button::new("save-query")
            .size(ButtonSize::Sm)
            .label("Save as smart folder")
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.library_dialog(target, LibraryAction::Smart(api.clone(), query.clone()), window, cx)
            }));
        let page = div().flex().flex_col().size_full().child(tabs.child(div().ml_auto().child(save)));
        if matches!(results.tab, Tab::Photos | Tab::Videos) {
            return page.child(self.render_file_grid(target, window, cx)).into_any_element();
        }
        let media = if results.tab == Tab::All { results.media } else { 0 };
        let width = self.pane_width(target, window);
        let mut body = page;
        if media > 0 {
            let first = ((f32::from(-pane.media_scroll.offset().x) / 92.) as usize).min(media);
            let end = (first + (width / 92.).ceil() as usize + 2).min(media);
            let strip = uniform_list(
                "media-strip",
                1,
                cx.processor(move |this, _, _, cx| {
                    vec![div()
                        .h(px(100.))
                        .id("strip-scroll")
                        .overflow_x_scroll()
                        .track_scroll(&this.pane_by_id(target.0).unwrap_or_else(|| this.pane()).media_scroll)
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .pl(px(first as f32 * 92.))
                                .w(px(media as f32 * 92.))
                                .children((first..end).filter_map(|i| this.media_tile(target, i, 88., cx))),
                        )]
                }),
            )
            .h(px(100.))
            .w_full()
            .flex_none();
            body = body.child(strip);
        }
        body.child(
            uniform_list(
                "result-list",
                pane.items.len() - media,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range.filter_map(|i| this.result_row(target, i + media, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&pane.list_scroll)
            .flex_1()
            .min_h_0()
            .w_full(),
        )
        .into_any_element()
    }

    fn result_row(&self, target: PaneTarget, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.pane_by_id(target.0)?;
        let file = pane.items.get(index)?;
        let path = file.path.clone();
        let is_dir = file.is_dir;
        let style = HighlightStyle {
            color: Some(c(SEARCH_MATCH).into()),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let query = pane.search_input.trim().to_ascii_lowercase();
        let name = StyledText::new(file.name.clone()).with_highlights(
            file.name
                .to_ascii_lowercase()
                .match_indices(&query)
                .map(|(start, text)| (start..start + text.len(), style)),
        );
        let detail = pane
            .found
            .matches
            .get(&path)
            .map(|m| {
                let place = m.place().unwrap_or_default();
                let words = m.snippet_text();
                if place.is_empty() {
                    words
                } else if words.is_empty() {
                    place
                } else {
                    format!("{place}: {words}")
                }
            })
            .unwrap_or_default();
        let label = if self.renaming(target, &path) {
            crate::components::rename_box(self.rename_field.clone()).into_any_element()
        } else {
            div()
                .truncate()
                .child(name)
                .child(
                    div()
                        .ml(px(8.))
                        .text_xs_tw()
                        .text_color(c(TEXT_MUTED))
                        .child(pane.item_note(file).unwrap_or_default()),
                )
                .flex()
                .items_center()
                .into_any_element()
        };
        Some(
            div()
                .id(("result", index))
                .h(px(48.))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .text_13()
                .when(pane.is_selected(&path), |row| row.bg(self.selection_color()))
                .when(!pane.is_selected(&path), |row| row.hover(|s| s.bg(c(SURFACE_SECONDARY))))
                .child(icon(self.glyph_style(&pane.api, file).glyph, 18., c(TEXT_SECONDARY)))
                .child(div().flex_1().min_w_0().child(label).when(!detail.is_empty(), |col| {
                    col.child(div().truncate().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(detail))
                }))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.show_item_context_menu(target, index, event.position, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_click(cx.listener(move |this, event, _, cx| {
                    this.active_pane = target;
                    this.activate_list_item(index, &path, is_dir, event, cx)
                }))
                .into_any_element(),
        )
    }
}
