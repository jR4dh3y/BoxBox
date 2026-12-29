//! The palette sits high enough for the results to change without moving the input.

use std::time::Duration;

use gpui::{div, percentage, prelude::*, px, rgba, Animation, AnimationExt as _, AnyElement, Context, FontWeight, MouseButton, Transformation, Window};

use super::{icon, TextScale};
use crate::components::{Button, ButtonVariant};
use crate::format::{file_icon, file_size};
use crate::theme::*;
use crate::workspace::command_palette::{Command, Palette, Review, Row, Scope, SearchState, Target};
use crate::workspace::Workspace;

fn key(label: &'static str) -> gpui::Div {
    div().flex_none().px(px(6.)).py(px(2.)).rounded(px(4.)).border_1().border_color(c(BORDER_PRIMARY))
        .bg(c(SURFACE_PRIMARY)).text_11().text_color(c(TEXT_SECONDARY)).child(label)
}

fn message(text: &str) -> gpui::Div {
    div().px(px(16.)).py(px(10.)).text_xs_tw().text_color(c(TEXT_SECONDARY)).child(text.to_owned())
}

impl Workspace {
    fn palette_escape(&self, cx: &mut Context<Self>) -> impl IntoElement {
        icon("x", 16., c(TEXT_SECONDARY)).id("palette-escape").cursor_pointer()
            .p(px(4.)).rounded(px(5.)).hover(|s| s.bg(c(SURFACE_TERTIARY)))
            .on_click(cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
    }

    fn palette_row(&self, row: &Row, index: usize, header: bool, active: bool, cx: &mut Context<Self>) -> AnyElement {
        let disabled = row.reason.is_some();
        let accent = self.accent_hex();
        let color = if active && !disabled { accent } else { TEXT_SECONDARY };
        let selected = self.command_palette.as_ref().map_or(0, |p| p.selected.len());
        let heading = || if index == 0 && row.group == "Selection" && selected > 0 {
            format!("{selected} SELECTED")
        } else {
            row.group.to_uppercase()
        };
        let label = row.label.clone();
        let button = div().id(("palette-row", index)).debug_selector(move || format!("palette-row-{label}"))
            .w_full().flex().items_center().min_h(px(40.)).px(px(10.)).py(px(6.)).gap(px(12.)).rounded(px(7.))
            .when(active, |row| row.bg(c(SURFACE_ELEVATED)).border_1().border_color(c(BORDER_PRIMARY)).shadow_2xl())
            .when(!disabled, |row| row.cursor_pointer().when(!active, |row| row.hover(|s| s.bg(c(SURFACE_ELEVATED)))))
            .child(icon(row.glyph, 16., c(color)))
            .child(div().flex_1().min_w_0().flex().flex_col()
                .child(div().truncate().text_13().text_color(c(if disabled && !active { TEXT_SECONDARY } else { TEXT_PRIMARY })).child(row.label.clone()))
                .when_some(row.reason, |el, why| el.child(div().text_xs_tw().text_color(c(if active { TEXT_PRIMARY } else { TEXT_SECONDARY })).child(why))))
            .when(!row.detail.is_empty(), |el| el.child(div().max_w(gpui::relative(0.48)).min_w_0().truncate().text_xs_tw()
                .text_color(c(if active { TEXT_PRIMARY } else { TEXT_SECONDARY })).child(row.detail.clone())))
            .when(!row.shortcut.is_empty(), |el| el.child(key(row.shortcut)))
            .on_click(cx.listener(move |this, _, window, cx| this.click_palette_row(index, window, cx)));
        div().flex_none().flex().flex_col().w_full()
            .when(header, |el| el.child(div().px(px(10.)).pt(px(7.)).pb(px(4.)).text_11().text_color(c(TEXT_SECONDARY)).child(heading())))
            .child(button).into_any_element()
    }

    fn palette_results(&self, p: &Palette, height: f32, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let glyph = if p.search == SearchState::Searching {
            icon("refresh-cw", 17., c(self.accent_hex()))
                .with_animation("palette-search", Animation::new(Duration::from_secs(1)).repeat(),
                    |svg, t| svg.with_transformation(Transformation::rotate(percentage(t)))).into_any_element()
        } else {
            icon("search", 18., c(TEXT_SECONDARY)).into_any_element()
        };
        let scopes = div().flex().flex_none().items_center().gap(px(4.))
            .children(Scope::ALL.into_iter().map(|scope| {
                let id = scope.label();
                div().id(id).debug_selector(move || format!("palette-scope-{id}")).px(px(if compact { 5. } else { 8. })).h(px(24.))
                    .flex().items_center().rounded(px(6.)).cursor_pointer().text_xs_tw()
                    .text_color(c(if p.scope == scope { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(p.scope == scope, |tab| tab.bg(c(SURFACE_ELEVATED)).shadow_sm())
                    .when(p.scope != scope, |tab| tab.hover(|s| s.bg(c(SURFACE_TERTIARY))))
                    .child(id).on_click(cx.listener(move |this, _, _, cx| this.set_palette_scope(scope, cx)))
            }));
        let input = div().flex().flex_none().items_center().gap(px(8.)).px(px(12.)).h(px(52.))
            .border_b_1().border_color(c(BORDER_SECONDARY)).bg(c(SURFACE_PRIMARY)).child(
                div().flex().flex_1().min_w_0().items_center().gap(px(8.)).px(px(10.)).h(px(36.))
                    .rounded(px(8.)).border_1().border_color(c(BORDER_PRIMARY)).bg(c(SURFACE_SECONDARY))
                    .child(glyph)
                    .child(div().debug_selector(|| "palette-input".into()).flex_1().min_w_0().text_size(px(14.)).child(p.field.clone()))
                    .when(!compact, |el| el.child(key("Ctrl K")))
                    .child(self.palette_escape(cx))
            )
            .child(scopes);
        let empty = if p.scope == Scope::Files && p.query.chars().count() < 2 { "Type at least two characters to find files." }
            else if p.search == SearchState::Waiting { "" }
            else if p.search == SearchState::Searching { "Searching…" } else { "No matches" };
        let results = div().id("palette-results").max_h(px((height - 110.).clamp(56., 520.))).min_h_0().p(px(10.))
            .overflow_y_scroll().track_scroll(&p.scroll)
            .when(p.rows.is_empty(), |el| el.child(div().h(px(90.)).flex().items_center().justify_center().child(message(empty))))
            .children(p.rows.iter().enumerate().map(|(index, row)| {
                self.palette_row(row, index, index == 0 || p.rows[index - 1].group != row.group, p.cursor == index, cx)
            }));
        let file = p.rows.get(p.cursor).and_then(|row| match &row.target { Target::File(item) => Some(item), _ => None });
        let hint = if let Some(item) = file {
            if p.can_reveal(&item.path, &self.pane().api) { "Alt+Enter   Show in folder" } else { "Containing folder isn’t shared" }
        } else if matches!(p.scope, Scope::All | Scope::Files) { &p.hint } else { "Tab   Change scope" };
        let verb = match p.rows.get(p.cursor) {
            Some(row) if row.reason.is_some() => "Unavailable",
            Some(_) if file.is_some() => "Enter   Open",
            Some(_) => "Enter   Choose",
            None => "",
        };
        let footer = div().h(px(40.)).flex().flex_none().items_center().gap(px(16.)).px(px(16.))
            .bg(c(SURFACE_PRIMARY)).border_t_1().border_color(c(BORDER_PRIMARY)).text_xs_tw().text_color(c(TEXT_SECONDARY))
            .child(div().flex_none().child("↑  ↓   Navigate"))
            .child(div().flex_none().child(verb))
            .child(div().flex_1())
            .child(div().min_w_0().truncate().child(hint.to_owned()));
        div().flex().flex_col().min_h_0().max_h(px(height)).child(input)
            .when_some(p.error.as_deref(), |el, error| el.child(message(error)))
            .child(results).child(footer).into_any_element()
    }

    fn palette_review(&self, palette: &Palette, review: &Review, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let count = review.items.len();
        let title = div().flex().flex_none().items_center().gap(px(12.)).h(px(52.)).px(px(16.))
            .border_b_1().border_color(c(BORDER_PRIMARY))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(review.title))
            .when(count > 1, |el| {
                let mut summary = format!("{count} items");
                if review.items.iter().all(|item| !item.is_dir) {
                    let bytes = review.items.iter().fold(0_u64, |sum, file| sum.saturating_add(file.size));
                    summary.push_str(&format!("  ·  {}", file_size(bytes)));
                }
                el.child(div().debug_selector(|| "palette-count".into()).text_xs_tw().text_color(c(TEXT_SECONDARY)).child(summary))
            })
            .child(div().flex_1()).child(self.palette_escape(cx));
        let rows = div().id("palette-review-files").overflow_y_scroll().min_h_0().max_h(px((height - 156.).clamp(56., 340.)))
            .children(review.items.iter().take(100).map(|item| {
                let location = item.path.rsplit_once('/').map_or(String::new(), |(parent, _)| self.palette_path(parent));
                div().flex().items_center().h(px(36.)).px(px(16.)).gap(px(10.)).text_13()
                    .child(icon(file_icon(&item.name, item.is_dir), 15., c(TEXT_SECONDARY)))
                    .child(div().flex_1().min_w_0().truncate().child(item.name.clone()))
                    .child(div().max_w(gpui::relative(0.48)).min_w_0().truncate().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(location))
            }))
            .when(count > 100, |el| el.child(message(&format!("And {} more", count - 100))));
        let action = if review.command == Command::Delete { ButtonVariant::Danger } else { ButtonVariant::Primary };
        let back = Button::new("palette-back").label("Back").variant(ButtonVariant::Secondary).disabled(palette.checking)
            .on_click(cx.listener(|this, _, window, cx| this.palette_back(window, cx)));
        let confirm = Button::new("palette-confirm").label(if palette.checking { "Checking access…" } else { review.title })
            .variant(action).disabled(palette.checking)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(review) = this.command_palette.as_mut().and_then(|p| p.review.as_mut()) { review.confirm = true; }
                this.choose_palette(false, window, cx);
            }));
        let ring = |active| div().flex().rounded(px(6.)).p(px(1.)).border_1().border_color(c(if active { BORDER_FOCUS } else { SURFACE_SECONDARY }));
        let footer = div().flex().flex_none().items_center().justify_end().gap(px(6.)).p(px(10.)).border_t_1().border_color(c(BORDER_PRIMARY))
            .child(ring(!review.confirm).debug_selector(|| "palette-back".into()).child(back))
            .child(ring(review.confirm).debug_selector(|| "palette-confirm".into()).child(confirm));
        div().debug_selector(|| "palette-review".into()).flex().flex_col().min_h_0().max_h(px(height))
            .child(title)
            .when_some(review.detail.as_deref(), |el, detail| el.child(message(detail).flex_none().bg(c(SURFACE_PRIMARY))
                .border_b_1().border_color(c(BORDER_PRIMARY)).truncate()))
            .child(rows).when_some(palette.error.as_deref(), |el, error| el.child(message(error)))
            .child(footer).into_any_element()
    }

    pub(crate) fn render_palette(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(palette) = &self.command_palette else { return div().into_any_element() };
        let screen = window.viewport_size();
        let width = (f32::from(screen.width) - 32.).clamp(0., 640.);
        let compact = f32::from(screen.width) < 540.;
        let top = (f32::from(screen.height) * 0.13).clamp(12., 132.);
        let height = (f32::from(screen.height) - top - 16.).max(0.);
        let body = match &palette.review {
            Some(review) => self.palette_review(palette, review, height, cx),
            None => self.palette_results(palette, height, compact, cx),
        };
        div().id("command-palette").debug_selector(|| "command-palette".into())
            .absolute().inset_0().pt(px(top)).flex().items_start().justify_center().bg(rgba(0x0000008c)).occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.close_palette(window, cx);
            }))
            .child(div().id("palette-panel").debug_selector(|| "palette-panel".into()).w(px(width)).max_h(px(height))
                .flex().flex_col().overflow_hidden().rounded(px(16.)).border_1().border_color(c(BORDER_PRIMARY)).shadow_2xl()
                .bg(c(SURFACE_PRIMARY)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(body))
            .into_any_element()
    }
}
