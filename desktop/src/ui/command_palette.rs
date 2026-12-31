//! The palette sits high enough for the results to change without moving the input.

use std::time::Duration;

use gpui::{div, percentage, prelude::*, px, rgba, Animation, AnimationExt as _, AnyElement, Context, FontWeight, HighlightStyle, MouseButton, StyledText, Transformation, Window};

use super::{icon, TextScale};
use crate::components::{motion, Button, ButtonSize, ButtonVariant, Tooltip};
use crate::format::{file_icon, file_size};
use crate::theme::*;
use crate::workspace::command_palette::{LoadingState, Palette, Review, Row, Scope, Target};
use crate::workspace::Workspace;

const CONTROL_HEIGHT: f32 = 32.;

fn key(label: &'static str) -> gpui::Div {
    div().flex_none().px(px(5.)).py(px(1.)).rounded(px(4.))
        .bg(c(SURFACE_TERTIARY)).text_11().line_height(px(16.)).text_color(c(TEXT_SECONDARY)).child(label)
}

fn alert(text: &str) -> gpui::Div {
    div().flex().flex_none().items_center().gap(px(12.)).px(px(20.)).py(px(10.)).text_xs_tw()
        .bg(c(SURFACE_SECONDARY)).border_b_1().border_color(c(BORDER_SECONDARY))
        .child(div().min_w_0().flex_1().child(text.to_owned()))
}

fn segment(scope: Scope) -> (f32, f32) {
    // Offset and width inside the track, with two pixels between labels.
    match scope {
        Scope::All => (0., 32.),
        Scope::Files => (34., 42.),
        Scope::Places => (78., 54.),
        Scope::Actions => (134., 60.),
    }
}

fn highlighted_label(row: &Row, query: &str) -> StyledText {
    let title = StyledText::new(row.label.clone());
    if query.is_empty() || row.reason.is_some() { return title; }
    // ASCII folding keeps the byte offsets valid even in a Unicode filename.
    let highlight = HighlightStyle { color: Some(c(SEARCH_MATCH).into()), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
    let label = row.label.to_ascii_lowercase();
    title.with_highlights(label.match_indices(query).map(|(start, text)| (start..start + text.len(), highlight)))
}

impl Workspace {
    fn palette_spinner(&self, cx: &Context<Self>) -> AnyElement {
        let spinner = icon("loader-circle", 16., c(self.accent_hex()));
        if !motion::enabled(cx) { return spinner.into_any_element(); }
        spinner.with_animation("palette-spinner", Animation::new(Duration::from_secs(1)).repeat(),
            |svg, t| svg.with_transformation(Transformation::rotate(percentage(t)))).into_any_element()
    }

    fn palette_scopes(&self, p: &Palette, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let (mut left, mut width) = segment(p.scope);
        if let Some((from, since)) = p.scope_change {
            let t = motion::progress(Some(since), Duration::from_millis(150), window, cx);
            let (x, w) = segment(from);
            left = x + (left - x) * t;
            width = w + (width - w) * t;
        }
        let segment_height = px(CONTROL_HEIGHT - 6.); // One-pixel border and two pixels of padding per side.
        let thumb = div().debug_selector(|| "palette-thumb".into()).absolute().left(px(left)).top_0()
            .w(px(width)).h(segment_height).rounded(px(6.)).bg(c(SURFACE_ELEVATED)).shadow_sm();
        let track = div().relative().flex().items_center().gap(px(2.)).child(thumb)
            .children(Scope::ALL.into_iter().map(|scope| {
                let id = scope.label();
                div().id(id).debug_selector(move || format!("palette-scope-{id}")).w(px(segment(scope).1)).h(segment_height)
                    .flex().items_center().justify_center().rounded(px(6.)).cursor_pointer().text_xs_tw().font_weight(FontWeight::MEDIUM)
                    .text_color(c(if p.scope == scope { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(p.scope != scope, |tab| tab.hover(|s| s.bg(c(SURFACE_TERTIARY))))
                    .when(scope == Scope::Files, |tab| tab.tooltip(Tooltip::text(p.hint.clone())))
                    .child(id).on_click(cx.listener(move |this, _, _, cx| this.set_palette_scope(scope, cx)))
            }));
        div().debug_selector(|| "palette-scopes".into()).flex_none().p(px(2.)).rounded(px(8.))
            .border_1().border_color(c(BORDER_PRIMARY)).bg(c(SURFACE_SECONDARY)).child(track)
    }

    fn palette_row(&self, p: &Palette, index: usize, header: bool, cx: &mut Context<Self>) -> AnyElement {
        let row = &p.rows[index];
        let active = p.cursor == index;
        let disabled = row.reason.is_some();
        let heading = || if index == 0 && row.group == "Selection" && !p.selected.is_empty() {
            format!("{} selected", p.selected.len())
        } else {
            row.group.to_owned()
        };
        let label = row.label.clone();
        let title = highlighted_label(row, &p.query);
        let detail = if disabled && !active { "" } else { row.reason.unwrap_or(&row.detail) };
        let button = div().id(("palette-row", index)).debug_selector(move || format!("palette-row-{label}"))
            .w_full().flex().items_center().min_h(px(32.)).px(px(10.)).py(px(4.)).gap(px(10.)).rounded(px(6.))
            .when(active, |el| el.bg(self.selection_color()))
            .when(!active, |el| el.hover(|s| s.bg(c(SURFACE_TERTIARY))))
            .when(!disabled, |el| el.cursor_pointer())
            .when_some(row.reason.filter(|_| !active), |el, reason| el.tooltip(Tooltip::text(reason)))
            .child(icon(row.glyph, 16., c(if active && !disabled { TEXT_PRIMARY } else { TEXT_SECONDARY })))
            .child(div().flex_1().min_w_0().flex()
                .when(disabled, |el| el.flex_col())
                .when(!disabled, |el| el.items_center().gap(px(8.)))
                .child(div().min_w_0().truncate().text_13()
                    .text_color(c(if disabled && !active { TEXT_SECONDARY } else { TEXT_PRIMARY })).child(title))
                .when(!detail.is_empty() && detail != row.label, |el| el.child(div().min_w_0().text_xs_tw()
                    .when(!disabled, |text| text.max_w(gpui::relative(0.48)).truncate())
                    .text_color(c(if active { TEXT_PRIMARY } else { TEXT_SECONDARY })).child(detail.to_owned()))))
            .when(!row.shortcut.is_empty(), |el| el.child(key(row.shortcut)))
            .when(active && !disabled && row.shortcut.is_empty() && !matches!(row.target, Target::File(_)),
                |el| el.child(icon("corner-down-left", 14., c(TEXT_PRIMARY))))
            .on_click(cx.listener(move |this, _, window, cx| this.click_palette_row(index, window, cx)));
        div().flex_none().flex().flex_col().w_full()
            .when(header, |el| el.child(div().px(px(10.)).h(px(24.)).flex().items_center().text_xs_tw()
                .font_weight(FontWeight::MEDIUM).text_color(c(TEXT_SECONDARY)).child(heading())))
            .child(button).into_any_element()
    }

    fn palette_results(&self, p: &Palette, height: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let glyph = if p.loading == LoadingState::Visible {
            self.palette_spinner(cx)
        } else {
            icon("search", 16., c(TEXT_SECONDARY)).into_any_element()
        };
        let input = div().flex().flex_none().items_center().gap(px(8.)).pl(px(16.)).pr(px(8.)).h(px(49.))
            .border_b_1().border_color(c(BORDER_SECONDARY)).child(
                div().debug_selector(|| "palette-input".into()).flex().flex_1().min_w_0().items_center().gap(px(10.)).h(px(CONTROL_HEIGHT))
                    .child(glyph)
                    .child(div().flex_1().min_w_0().text_size(px(14.)).child(p.field.clone()))
            )
            .child(self.palette_scopes(p, window, cx));
        let retry = p.rows.last().filter(|row| matches!(row.target, Target::Retry)).map(|_| p.rows.len() - 1);
        let rows = &p.rows[..retry.unwrap_or(p.rows.len())];
        let grouped = rows.windows(2).any(|pair| pair[0].group != pair[1].group);
        let results = div().id("palette-results").min_h_0().p(px(6.))
            .overflow_y_scroll().track_scroll(&p.scroll)
            .when(rows.is_empty() && !p.more_files(), |el| {
                let empty = if p.scope == Scope::Files && p.query.chars().count() < 2 { "Type two characters to find files." } else { "No matches" };
                el.child(div().h(px(80.)).flex().flex_col().gap(px(8.)).items_center().justify_center().text_13().text_color(c(TEXT_SECONDARY))
                    .when(p.loading == LoadingState::Idle, |el| el.child(icon("search-x", 23., c(TEXT_SECONDARY))).child(empty)))
            })
            .children(rows.iter().enumerate().map(|(index, row)| {
                let selection = index == 0 && row.group == "Selection" && !p.selected.is_empty();
                let header = grouped && (index == 0 || rows[index - 1].group != row.group);
                self.palette_row(p, index, selection || header, cx)
            }))
            .when(p.more_files(), |el| el.child(div().px(px(12.)).py(px(8.)).text_xs_tw().text_color(c(TEXT_SECONDARY))
                .child("Refine your search to see more files.")));
        div().flex().flex_col().min_h_0().max_h(px(height)).child(input)
            .when_some(p.error.as_deref(), |el, error| el.child(alert(error).when_some(retry, |el, index| {
                el.child(div().debug_selector(|| "palette-row-Retry".into()).rounded(px(6.)).p(px(1.)).border_1()
                    .border_color(c(if p.cursor == index { BORDER_FOCUS } else { SURFACE_SECONDARY }))
                    .child(Button::new("palette-retry").label("Retry").size(ButtonSize::Sm).variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(move |this, _, window, cx| this.click_palette_row(index, window, cx)))))
            })))
            .when(!rows.is_empty() || p.error.is_none(), |el| el.child(results))
            .when_some(rows.get(p.cursor), |el, row| {
                let Target::File(item) = &row.target else { return el };
                let reveal = p.can_reveal(&item.path, &self.pane().api);
                el.child(div().h(px(36.)).flex().flex_none().items_center().px(px(16.)).gap(px(12.))
                    .border_t_1().border_color(c(BORDER_SECONDARY)).text_xs_tw().text_color(c(TEXT_SECONDARY))
                    .when(!reveal, |bar| bar.child("Containing folder isn’t shared"))
                    .when(reveal, |bar| bar.child(div().id("palette-reveal").debug_selector(|| "palette-reveal".into())
                        .flex().items_center().gap(px(6.)).h_full().cursor_pointer().hover(|s| s.text_color(c(TEXT_PRIMARY)))
                        .child(icon("folder-open", 14., c(TEXT_SECONDARY))).child("Show in folder").child(key("Alt+Enter"))
                        .on_click(cx.listener(|this, _, window, cx| this.choose_palette(true, window, cx)))))
                    .child(div().flex_1())
                    .child(div().id("palette-open").debug_selector(|| "palette-open".into()).flex().items_center().gap(px(6.))
                        .h_full().cursor_pointer().text_color(c(TEXT_PRIMARY)).child("Open").child(icon("corner-down-left", 14., c(TEXT_PRIMARY)))
                        .on_click(cx.listener(|this, _, window, cx| this.choose_palette(false, window, cx)))))
            }).into_any_element()
    }

    fn palette_review(&self, palette: &Palette, review: &Review, height: f32, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let count = review.items.len();
        let action = if review.destructive { ButtonVariant::Danger } else { ButtonVariant::Primary };
        let back = Button::new("palette-back").icon("chevron-left").variant(ButtonVariant::Ghost).size(ButtonSize::Icon).disabled(palette.checking)
            .on_click(cx.listener(|this, _, window, cx| this.palette_back(window, cx)));
        let confirm = Button::new("palette-confirm").label(review.title).variant(action).size(ButtonSize::Sm).disabled(palette.checking)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(review) = this.command_palette.as_mut().and_then(|p| p.review.as_mut()) { review.confirm = true; }
                this.choose_palette(false, window, cx);
            }));
        let ring = |active| div().flex().flex_none().rounded(px(6.)).p(px(1.)).border_1()
            .border_color(if active { c(BORDER_FOCUS) } else { rgba(0) });
        let files_only = review.items.iter().all(|item| !item.is_dir);
        let summary = match count {
            1 if files_only => "1 file".to_string(),
            1 => "1 folder".to_string(),
            _ => format!("{count} items"),
        };
        let title = div().flex().flex_none().items_center().gap(px(6.)).min_h(px(49.))
            .px(px(if compact { 4. } else { 8. })).py(px(6.)).border_b_1().border_color(c(BORDER_SECONDARY))
            .child(ring(!review.confirm).child(back))
            .child(div().debug_selector(|| "palette-count".into()).flex_none().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(summary))
            .when_some(review.detail.as_deref(), |el, detail| el.child(div().id("palette-detail").min_w_0().max_h(px(64.))
                .overflow_y_scroll().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(detail.to_owned())))
            .when(!compact && files_only && review.detail.is_none(), |el| {
                let bytes = review.items.iter().fold(0_u64, |sum, file| sum.saturating_add(file.size));
                el.child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(format!("· {}", file_size(bytes))))
            })
            .child(div().flex_1())
            .when(palette.loading == LoadingState::Visible, |el| el.child(self.palette_spinner(cx)))
            .child(ring(review.confirm).child(confirm));
        let rows = div().id("palette-review-files").debug_selector(|| "palette-review-files".into())
            .overflow_y_scroll().min_h_0().px(px(16.)).py(px(6.))
            .children(review.items.iter().take(50).enumerate().map(|(index, item)| {
                let location = item.path.rsplit_once('/').map_or(String::new(), |(parent, _)| self.palette_path(parent));
                div().flex().items_center().h(px(34.)).gap(px(10.)).text_13()
                    .when(index + 1 < count, |el| el.border_b_1().border_color(c(BORDER_SECONDARY)))
                    .child(icon(file_icon(&item.name, item.is_dir), 16., c(TEXT_SECONDARY)))
                    .child(div().flex_1().min_w_0().truncate().child(item.name.clone()))
                    .child(div().max_w(gpui::relative(0.48)).min_w_0().truncate().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(location))
            }))
            .when(count > 50, |el| el.child(div().py(px(8.)).text_13().text_color(c(TEXT_SECONDARY)).child(format!("and {} more", count - 50))));
        div().debug_selector(|| "palette-review".into()).flex().flex_col().min_h_0().max_h(px(height))
            .child(title)
            .when_some(palette.error.as_deref(), |el, error| el.child(alert(error)))
            .child(rows).into_any_element()
    }

    pub(crate) fn render_palette(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(palette) = &self.command_palette else { return div().into_any_element() };
        let screen = window.viewport_size();
        let width = (f32::from(screen.width) - 24.).clamp(0., 580.);
        let compact = f32::from(screen.width) < 640.;
        let top = if compact { 12. } else { (f32::from(screen.height) * 0.10).min(72.) };
        let height = if compact { (f32::from(screen.height) - 26.).clamp(0., 420.) } else { (f32::from(screen.height) * 0.72).min(420.) };
        let body = match &palette.review {
            Some(review) => self.palette_review(palette, review, height, compact, cx),
            None => self.palette_results(palette, height, window, cx),
        };
        div().id("command-palette").debug_selector(|| "command-palette".into())
            .absolute().inset_0().pt(px(top)).flex().items_start().justify_center().bg(rgba(0x00000073)).occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.close_palette(window, cx);
            }))
            .child(div().id("palette-panel").debug_selector(|| "palette-panel".into()).w(px(width)).max_h(px(height + 2.))
                .flex().flex_col().overflow_hidden().rounded(px(12.)).border_1().border_color(c(BORDER_PRIMARY)).shadow_2xl()
                .bg(c(SURFACE_PRIMARY)).text_color(c(TEXT_PRIMARY)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(body))
            .into_any_element()
    }
}
