//! How Quick Look looks: the file over the dimmed folder, with no title bar,
//! and a frosted band along the bottom holding its name, its controls and a
//! strip of the folder's items. The band fades away while nothing moves.
//!
//! GPUI cannot blur what is behind an element, so the band draws a small,
//! blurred copy of the picture over it, lined up with the picture. Thin
//! strips of that copy, fading in from the top, make the band's soft edge.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, linear_color_stop, linear_gradient, list, point, prelude::*, px, relative, size, Action, AnyElement, Bounds, Context, Div, FontWeight, Hsla,
    MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Render, RenderImage, ScrollWheelEvent, SharedString, Stateful, Window,
};

use super::player::{clock, Playback};
use super::{Close, Content, MediaView, Next, NextPage, OpenInApp, PdfView, Previous, PreviousPage, QuickLook, TogglePlaying, CHROME_FADE, LOADING_DELAY, STRIP_SLIDE};
use crate::components::motion;
use crate::components::{emblemed, Ellipsis, EntryIcon, Type};
use crate::format::{file_size, type_description};
use crate::theme::*;
use crate::ui::{icon, thin_icon};
use crate::workspace::quick_look::QUICK_LOOK_ICON;

/// The frosted copy of what is shown, and where the original is drawn.
type Frosted = (Arc<RenderImage>, Bounds<Pixels>);

/// Room around the file, inside the window.
const MARGIN_X: f32 = 56.;
const MARGIN_Y: f32 = 36.;
/// The band: its padding, rows and the soft edge above it.
const PAD_X: f32 = 24.;
const PAD_Y: f32 = 14.;
const GAP: f32 = 10.;
const INFO_H: f32 = 34.;
const TRANSPORT_H: f32 = 32.;
pub(crate) const STRIP_H: f32 = 60.;
const FADE: f32 = 72.;
/// Strips the soft edge is drawn in; more look smoother.
const BANDS: usize = 9;
/// How much of the folder shows through around the file.
const BACKDROP: f32 = 0.84;

fn black(alpha: f32) -> Hsla {
    gpui::black().opacity(alpha)
}

pub(crate) fn white(alpha: f32) -> Hsla {
    gpui::white().opacity(alpha)
}

/// A box placed at `rect` in the overlay.
fn placed(rect: Bounds<Pixels>) -> Div {
    div().absolute().left(rect.origin.x).top(rect.origin.y).w(rect.size.width).h(rect.size.height)
}

/// `natural` fitted in `area` and centred; smaller ones keep their size unless `grow`.
fn fit(natural: (f32, f32), area: Bounds<Pixels>, grow: bool) -> Bounds<Pixels> {
    let (width, height) = (natural.0.max(1.), natural.1.max(1.));
    let (room_x, room_y) = (f32::from(area.size.width), f32::from(area.size.height));
    let mut scale = (room_x / width).min(room_y / height);
    if !grow {
        scale = scale.min(1.);
    }
    let (w, h) = (width * scale, height * scale);
    Bounds::new(area.origin + point(px((room_x - w) / 2.), px((room_y - h) / 2.)), size(px(w), px(h)))
}

/// An image's size in window pixels.
fn natural(image: &RenderImage, scale: f32) -> (f32, f32) {
    let pixels = image.size(0);
    (pixels.width.0 as f32 / scale, pixels.height.0 as f32 / scale)
}

/// What a control on the band shows: a glyph in a circle, or words in a pill.
enum Face {
    Glyph(&'static str),
    Words(&'static str),
}

/// A round control on the band.
fn glass_button(id: &'static str, face: Face) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .map(|button| match face {
            Face::Words(words) => button.px(px(14.)).child(words),
            Face::Glyph(glyph) => button.w(px(30.)).child(icon(glyph, 16., gpui::white().into())),
        })
        .rounded_full()
        .bg(white(0.12))
        .hover(|style| style.bg(white(0.22)))
        .active(crate::components::pressed)
        .cursor_pointer()
        .type_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(white(1.))
}

impl Render for QuickLook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The overlay keeps the keyboard while it is open.
        if !self.focus.contains_focused(window, cx) {
            self.focus.focus(window);
        }
        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let scale = window.scale_factor();
        self.page_width = ((width - MARGIN_X * 2.) * scale).max(1.) as u32;
        self.icon_waiting.set(false);
        let stage = Bounds::new(point(px(MARGIN_X), px(MARGIN_Y)), size(px((width - MARGIN_X * 2.).max(1.)), px((height - MARGIN_Y * 2.).max(1.))));
        let (body, frosted) = self.body(stage, scale, cx);
        let chrome = self.chrome(width, height, frosted, window, cx);
        let root = div()
            .id("quick-look")
            .key_context("QuickLook")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .on_action(cx.listener(Self::open_in_app))
            .on_action(cx.listener(|this, _: &Previous, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Next, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.turn_page(-1, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.turn_page(1, cx)))
            .on_action(cx.listener(|this, _: &TogglePlaying, _, cx| this.toggle_playing(cx)))
            .absolute()
            .inset_0()
            .occlude()
            .bg(black(BACKDROP))
            .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| this.activity(cx)))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| this.scroll_pages(event, cx)))
            // A click beside the file closes it; the file and the band take their own.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.close(&Close, window, cx)))
            .child(body)
            .children(chrome);
        motion::enter_from("quick-look-enter", root, motion::MENU, (0., 0.), cx)
    }
}

impl QuickLook {
    /// The file, and the frosted copy with where it is drawn, for the band.
    fn body(&self, stage: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) -> (AnyElement, Option<Frosted>) {
        match &self.content {
            Content::Loading => {
                let late = self.shown_at.elapsed() >= LOADING_DELAY;
                (placed(stage).flex().items_center().justify_center().text_color(white(0.6)).when(late, |body| body.child("Loading…")).into_any_element(), None)
            }
            Content::Picture { drawn, .. } => {
                let rect = fit(natural(&drawn.image, scale), stage, false);
                // An id gives the image the state GPUI keeps an animation's frame in.
                let picture = img(drawn.image.clone()).id(("quick-look-picture", self.generation as usize)).size_full().object_fit(ObjectFit::Fill);
                let body = placed(rect).occlude().shadow_2xl().child(picture);
                (motion::enter_from(("quick-look-body", self.generation as usize), body, motion::MENU, (0., 0.), cx), drawn.ambient.clone().map(|ambient| (ambient, rect)))
            }
            Content::Text { lines, list: state, .. } => {
                let lines = lines.clone();
                let gutter = lines.len().to_string().len() as f32 * 8. + 16.;
                let panel_width = f32::from(stage.size.width).min(980.);
                let rect = Bounds::new(stage.origin + point(px((f32::from(stage.size.width) - panel_width) / 2.), px(0.)), size(px(panel_width), stage.size.height));
                let panel = placed(rect)
                    .occlude()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c(BORDER_SECONDARY))
                    .bg(c(SURFACE_PRIMARY))
                    .shadow_2xl()
                    .overflow_hidden()
                    .py(px(12.))
                    .font_family(self.style.mono.clone())
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(c(TEXT_PRIMARY))
                    .child(
                        list(state.clone(), move |index, _, _| {
                            let line = lines[index].clone();
                            div()
                                .flex()
                                .px(px(16.))
                                .child(div().flex_none().w(px(gutter)).text_color(c(TEXT_DISABLED)).child(SharedString::from((index + 1).to_string())))
                                .child(div().flex_1().min_w_0().child(if line.is_empty() { SharedString::from(" ") } else { line }))
                                .into_any_element()
                        })
                        .size_full(),
                    );
                (motion::enter_from(("quick-look-body", self.generation as usize), panel, motion::MENU, (0., 0.), cx), None)
            }
            Content::Pdf(pdf) => self.page(pdf, stage, scale, cx),
            Content::Media(media) => self.media(media, stage, scale, cx),
            Content::Folder => (self.no_preview(None, None, stage, scale, cx), None),
            Content::Other { poster, note } => (self.no_preview(poster.as_ref().map(|poster| poster.image.clone()), note.clone(), stage, scale, cx), None),
        }
    }

    fn page(&self, pdf: &PdfView, stage: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) -> (AnyElement, Option<Frosted>) {
        let Some(drawn) = &pdf.drawn else {
            let error = pdf.error.clone().unwrap_or_default();
            return (placed(stage).flex().items_center().justify_center().text_color(c(DANGER)).child(error).into_any_element(), None);
        };
        let rect = fit(natural(&drawn.image, scale), stage, true);
        let page = placed(rect)
            .occlude()
            .shadow_2xl()
            .child(img(drawn.image.clone()).size_full().object_fit(ObjectFit::Fill))
            .children(pdf.error.clone().map(|error| div().absolute().bottom(px(12.)).left_0().right_0().text_center().text_color(c(DANGER)).child(error)));
        (motion::enter_from(("quick-look-body", self.generation as usize), page, motion::MENU, (0., 0.), cx), drawn.ambient.clone().map(|ambient| (ambient, rect)))
    }

    fn media(&self, media: &MediaView, stage: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) -> (AnyElement, Option<Frosted>) {
        if let Playback::Failed(reason) = &media.status.playback {
            let failed = placed(stage).flex().items_center().justify_center().child(div().max_w(px(480.)).text_center().text_color(white(0.75)).child(reason.clone()));
            return (failed.into_any_element(), None);
        }
        let toggle = cx.listener(|this, _: &MouseDownEvent, _, cx| this.toggle_playing(cx));
        match (&media.frame, &media.poster) {
            (Some(frame), _) => {
                let pixels = frame.size(0);
                let rect = fit((pixels.width.0 as f32, pixels.height.0 as f32), stage, true);
                let video = placed(rect).occlude().bg(gpui::black()).shadow_2xl().cursor_pointer().on_mouse_down(MouseButton::Left, toggle).child(img(frame.clone()).size_full().object_fit(ObjectFit::Fill));
                (video.into_any_element(), media.ambient.clone().map(|ambient| (ambient, rect)))
            }
            // Audio, or a video before its first frame: the cover or waveform.
            (None, Some(poster)) => {
                let rect = fit(natural(&poster.image, scale), stage, false);
                let cover = placed(rect).occlude().shadow_2xl().cursor_pointer().on_mouse_down(MouseButton::Left, toggle).child(img(poster.image.clone()).size_full().object_fit(ObjectFit::Fill));
                (cover.into_any_element(), poster.ambient.clone().map(|ambient| (ambient, rect)))
            }
            (None, None) => (placed(stage).flex().items_center().justify_center().child(div().occlude().on_mouse_down(MouseButton::Left, toggle).child(self.icon(cx))).into_any_element(), None),
        }
    }

    fn no_preview(&self, poster: Option<Arc<RenderImage>>, note: Option<String>, stage: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) -> AnyElement {
        let note = match (&poster, note) {
            (_, Some(note)) => Some(note),
            (None, None) if !self.subject.item.is_dir => Some("There is no preview for this kind of file.".to_string()),
            _ => None,
        };
        let picture = match poster {
            Some(poster) => {
                let room = Bounds::new(stage.origin, size(stage.size.width, (stage.size.height - px(120.)).max(px(1.))));
                let rect = fit(natural(&poster, scale), room, false);
                div().w(rect.size.width).h(rect.size.height).shadow_2xl().child(img(poster).size_full().object_fit(ObjectFit::Fill)).into_any_element()
            }
            None => self.icon(cx),
        };
        let body = placed(stage)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(div().occlude().child(picture))
            .child(div().text_color(white(0.92)).font_weight(FontWeight::MEDIUM).child(self.subject.item.name.clone()))
            .children(note.map(|note| div().max_w(px(520.)).text_center().text_color(white(0.6)).child(note)));
        motion::enter_from(("quick-look-body", self.generation as usize), body, motion::MENU, (0., 0.), cx)
    }

    /// The file's icon, as the folder shows it.
    fn icon(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(workspace) = self.workspace.upgrade() else { return div().into_any_element() };
        let workspace = workspace.read(cx);
        let (api, item) = (&self.subject.api, &self.subject.item);
        match workspace.item_icon(api, item, QUICK_LOOK_ICON) {
            EntryIcon::Theme(image) => img(image).size(px(QUICK_LOOK_ICON)).into_any_element(),
            EntryIcon::Waiting => {
                // `follow` draws again once the workspace has it.
                self.icon_waiting.set(true);
                div().size(px(QUICK_LOOK_ICON)).into_any_element()
            }
            EntryIcon::Glyph => {
                let style = workspace.glyph_style(api, item);
                let tone = c(style.tint.unwrap_or(if item.is_dir { FOLDER } else { TEXT_SECONDARY }));
                emblemed(thin_icon(style.glyph, QUICK_LOOK_ICON, tone), style.emblem, QUICK_LOOK_ICON, tone).into_any_element()
            }
        }
    }

    /// The frosted band along the bottom, while it shows or fades.
    fn chrome(&mut self, width: f32, height: f32, frosted: Option<Frosted>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = motion::progress(self.chrome.changed, CHROME_FADE, window, cx);
        let opacity = if self.chrome.shown { t } else { 1. - t };
        if opacity <= 0. {
            return None;
        }
        if self.strip_from.1.is_some_and(|at| at.elapsed() < STRIP_SLIDE) {
            window.request_animation_frame();
        }
        let (pane, index, center) = (self.subject.pane, self.subject.index, self.strip_center());
        let strip = self.workspace.update(cx, |workspace, cx| workspace.render_quick_look_strip(pane, index, center, width - PAD_X * 2., cx)).ok().flatten();
        let count = self.workspace.upgrade().and_then(|workspace| workspace.read(cx).pane_by_id(pane).map(|pane| pane.items.len())).unwrap_or(0);
        let transport = self.transport(cx);
        let band = PAD_Y * 2. + INFO_H + transport.as_ref().map_or(0., |_| GAP + TRANSPORT_H) + strip.as_ref().map_or(0., |_| GAP + STRIP_H);
        let region = band + FADE;
        let top = height - region;
        let mut layers: Vec<AnyElement> = Vec::new();
        if let Some((ambient, rect)) = frosted {
            let strip_height = FADE / BANDS as f32;
            let bands = (0..BANDS).map(|band| (band as f32 * strip_height, strip_height, (band + 1) as f32 / (BANDS + 1) as f32)).chain([(FADE, band, 1.)]);
            for (offset, length, alpha) in bands {
                let copy = div()
                    .absolute()
                    .left(rect.origin.x)
                    .top(rect.origin.y - px(top + offset))
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .child(img(ambient.clone()).size_full().object_fit(ObjectFit::Fill));
                layers.push(div().absolute().left_0().top(px(offset)).w(px(width)).h(px(length)).overflow_hidden().opacity(alpha).child(copy).into_any_element());
            }
        }
        let shade = if layers.is_empty() { 0.78 } else { 0.5 };
        layers.push(
            div()
                .absolute()
                .inset_0()
                .bg(linear_gradient(180., linear_color_stop(black(0.), 0.), linear_color_stop(black(shade), FADE / region)))
                .into_any_element(),
        );
        let contents = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(band))
            .px(px(PAD_X))
            .py(px(PAD_Y))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(self.info(count))
            .children(transport)
            .children(strip);
        Some(
            div()
                .id("quick-look-chrome")
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(region))
                .opacity(opacity)
                .occlude()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.chrome_hovered(*hovered, cx)))
                .children(layers)
                .child(contents)
                .into_any_element(),
        )
    }

    /// The name and facts, with Open and Close.
    fn info(&self, count: usize) -> Div {
        let item = &self.subject.item;
        let mut facts: Vec<String> = vec![if item.is_dir { "Folder".into() } else { type_description(&item.name).into_owned() }];
        if !item.is_dir {
            facts.push(file_size(item.size));
        }
        match &self.content {
            Content::Picture { width, height, .. } => facts.push(format!("{width} × {height}")),
            Content::Text { lines, truncated, .. } => facts.push(format!("{}{}", counted(lines.len(), "line"), if *truncated { ", the start" } else { "" })),
            Content::Pdf(pdf) => facts.push(counted(pdf.count, "page")),
            Content::Media(media) => facts.extend(media.status.duration.map(clock)),
            Content::Loading | Content::Folder | Content::Other { .. } => {}
        }
        if count > 1 {
            facts.push(format!("{} of {count}", self.subject.index + 1));
        }
        div()
            .flex_none()
            .h(px(INFO_H))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().type_13().font_weight(FontWeight::MEDIUM).text_color(white(0.95)).ellipsis().child(item.name.clone()))
                    .child(div().type_11().text_color(white(0.6)).ellipsis().child(facts.join(" · "))),
            )
            .child(
                glass_button("quick-look-open", Face::Words(if item.is_dir { "Open" } else { "Open in App" }))
                    .on_click(|_, window, cx| window.dispatch_action(OpenInApp.boxed_clone(), cx)),
            )
            .child(glass_button("quick-look-close", Face::Glyph("x")).on_click(|_, window, cx| window.dispatch_action(Close.boxed_clone(), cx)))
    }

    /// Page turning for a PDF, playback for video and audio.
    fn transport(&self, cx: &mut Context<Self>) -> Option<Div> {
        let row = div().flex_none().h(px(TRANSPORT_H)).flex().items_center().gap(px(10.)).type_xs().text_color(white(0.8));
        match &self.content {
            Content::Pdf(pdf) => Some(
                row.justify_center()
                    .child(
                        glass_button("quick-look-previous-page", Face::Glyph("chevron-left"))
                            .when(pdf.page == 0, |button| button.opacity(0.35))
                            .on_click(|_, window, cx| window.dispatch_action(PreviousPage.boxed_clone(), cx)),
                    )
                    .child(div().min_w(px(110.)).text_center().child(format!("Page {} of {}", pdf.page + 1, pdf.count)))
                    .child(
                        glass_button("quick-look-next-page", Face::Glyph("chevron-right"))
                            .when(pdf.page + 1 >= pdf.count, |button| button.opacity(0.35))
                            .on_click(|_, window, cx| window.dispatch_action(NextPage.boxed_clone(), cx)),
                    ),
            ),
            Content::Media(media) if !matches!(media.status.playback, Playback::Failed(_)) => Some(self.playback(media, row, cx)),
            _ => None,
        }
    }

    fn playback(&self, media: &MediaView, row: Div, cx: &mut Context<Self>) -> Div {
        let status = &media.status;
        let playing = status.playback == Playback::Playing;
        let share = match status.duration {
            Some(duration) if !duration.is_zero() => (status.position.as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.),
            _ => 0.,
        };
        let bounds = self.seek_bar.clone();
        let track = div()
            .relative()
            .w_full()
            .h(px(4.))
            .rounded_full()
            .bg(white(0.25))
            .child(div().h_full().w(relative(share)).rounded_full().bg(c(self.style.accent)))
            .child(div().absolute().top(px(-4.)).left(relative(share)).ml(px(-6.)).size(px(12.)).rounded_full().bg(white(1.)).shadow_md());
        let seek = div()
            .id("quick-look-seek")
            .relative()
            .flex_1()
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(gpui::canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {}).absolute().inset_0())
            .child(track)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.seek_at(event.position.x, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.seek_at(event.position.x, cx);
                }
            }));
        row.child(glass_button("quick-look-play", Face::Glyph(if playing { "pause" } else { "play" })).on_click(cx.listener(|this, _, _, cx| this.toggle_playing(cx))))
            .child(time(status.position))
            .child(seek)
            .child(time(status.duration.unwrap_or_default()))
            .child(glass_button("quick-look-mute", Face::Glyph(if status.muted { "volume-x" } else { "volume-2" })).on_click(cx.listener(|this, _, _, cx| this.toggle_muted(cx))))
    }
}

fn time(at: Duration) -> Div {
    div().flex_none().min_w(px(40.)).text_center().child(clock(at))
}

fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_fitted_and_centred_and_small_ones_keep_their_size() {
        let area = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(200.)));
        let wide = fit((800., 200.), area, false);
        assert_eq!((wide.origin.x, wide.origin.y, wide.size.width, wide.size.height), (px(10.), px(70.), px(400.), px(100.)));
        let small = fit((40., 20.), area, false);
        assert_eq!((small.origin.x, small.size.width), (px(190.), px(40.)));
        assert_eq!(fit((40., 20.), area, true).size.width, px(400.));
    }
}
