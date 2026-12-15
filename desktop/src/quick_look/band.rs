//! The band along the bottom of Quick Look: one row with the name and facts
//! at the left, the controls for what is shown in the middle, and Open and
//! Close at the right, over a strip of the folder's items. The row is the
//! same height for every kind of file, so nothing moves as you step through
//! the folder. The band fades away while nothing moves.
//!
//! GPUI cannot blur what is behind an element, so over a picture the band
//! draws a small, blurred copy of it, lined up with the picture. Thin strips
//! of that copy, fading in from the top, make the band's soft edge. Over
//! video, text and pages it is a plain shade.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, Action, AnyElement, Bounds, Context, Div, Font, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, RenderImage, Stateful, Window,
};

use super::player::{clock, Playback};
use super::view::{black, white};
use super::{Close, Content, MediaView, NextPage, OpenInApp, PreviousPage, QuickLook, Rotate, ZoomActual, ZoomFit, ZoomIn, ZoomOut, CHROME_FADE, STRIP_SLIDE, TEXT_SIZE};
use crate::components::{marquee, motion, Ellipsis};
use crate::format::{file_size, type_description};
use crate::theme::*;
use crate::ui::icon;

/// The frosted copy of what is shown, and where the original is drawn.
pub(super) type Frosted = (Arc<RenderImage>, Bounds<Pixels>);

const PAD_X: f32 = 24.;
const PAD_Y: f32 = 14.;
const GAP: f32 = 10.;
const ROW_H: f32 = 36.;
pub(crate) const STRIP_H: f32 = 60.;
/// The soft edge above the band.
const FADE: f32 = 72.;
/// Strips the soft edge is drawn in; more look smoother.
const BANDS: usize = 9;

/// The band's height below its soft edge.
pub(super) fn height(strip: bool) -> f32 {
    PAD_Y * 2. + ROW_H + if strip { GAP + STRIP_H } else { 0. }
}

/// What a control shows: a glyph in a circle, or words in a pill.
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
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(white(1.))
}

/// A control that sends `action`, dimmed when it would do nothing.
fn action_button(id: &'static str, glyph: &'static str, action: Box<dyn Action>, enabled: bool) -> Stateful<Div> {
    glass_button(id, Face::Glyph(glyph)).when(!enabled, |button| button.opacity(0.35)).on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// A zoom or page reading between two controls, wide enough not to jump as it changes.
fn reading(id: &'static str, words: String, action: Option<Box<dyn Action>>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .min_w(px(64.))
        .h(px(30.))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_xs()
        .text_color(white(0.85))
        .child(words)
        .when_some(action, |reading, action| {
            reading.cursor_pointer().hover(|style| style.bg(white(0.1))).on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        })
}

fn divider() -> Div {
    div().flex_none().w(px(1.)).h(px(18.)).mx(px(4.)).bg(white(0.18))
}

fn percent(scale: f32) -> String {
    format!("{:.0}%", scale * 100.)
}

impl QuickLook {
    /// The band along the bottom, while it shows or fades.
    pub(super) fn chrome(&mut self, width: f32, height: f32, frosted: Option<Frosted>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        let band = self::height(strip.is_some());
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
        let shade = if layers.is_empty() { 0.8 } else { 0.5 };
        layers.push(
            div()
                .absolute()
                .inset_0()
                .bg(linear_gradient(180., linear_color_stop(black(0.), 0.), linear_color_stop(black(shade), FADE / region)))
                .into_any_element(),
        );
        // The sides match, so the controls sit in the middle of the window.
        let side = ((width - PAD_X * 2.) * 0.27).clamp(170., 340.);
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
            .child(self.row(count, side, window, cx))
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

    fn row(&self, count: usize, side: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let item = &self.subject.item;
        let actions = div()
            .w(px(side))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .child(glass_button("quick-look-open", Face::Words(if item.is_dir { "Open" } else { "Open in App" })).on_click(|_, window, cx| window.dispatch_action(OpenInApp.boxed_clone(), cx)))
            .child(glass_button("quick-look-close", Face::Glyph("x")).on_click(|_, window, cx| window.dispatch_action(Close.boxed_clone(), cx)));
        div()
            .flex_none()
            .h(px(ROW_H))
            .flex()
            .items_center()
            .gap(px(16.))
            .child(self.title(count, side, window, cx))
            .child(div().flex_1().min_w_0().h_full().flex().items_center().justify_center().gap(px(6.)).text_xs().text_color(white(0.8)).children(self.controls(cx)))
            .child(actions)
    }

    /// The name, cut to its room and scrolling while the pointer rests on it, over the facts.
    fn title(&self, count: usize, side: f32, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let item = &self.subject.item;
        let mut facts: Vec<String> = vec![if item.is_dir { "Folder".into() } else { type_description(&item.name).into_owned() }];
        if !item.is_dir {
            facts.push(file_size(item.size));
        }
        match &self.content {
            Content::Picture(picture) => facts.push(format!("{} × {}", picture.width, picture.height)),
            Content::Text(text) => facts.push(format!("{}{}", counted(text.lines.len(), "line"), if text.truncated { ", the start" } else { "" })),
            Content::Pdf(pdf) => facts.push(counted(pdf.count(), "page")),
            Content::Media(media) => facts.extend(media.status.duration.map(clock)),
            Content::Loading | Content::Folder | Content::Other { .. } => {}
        }
        if count > 1 {
            facts.push(format!("{} of {count}", self.subject.index + 1));
        }
        let font = Font { weight: FontWeight::MEDIUM, ..gpui::font(self.style.sans.clone()) };
        div()
            .id("quick-look-title")
            .w(px(side))
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.name_hover(*hovered, cx)))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(white(0.95))
                    .child(marquee(item.name.clone().into(), font, 13., side, self.name_hovered, window)),
            )
            .child(div().w(px(side)).text_size(px(11.)).text_color(white(0.6)).ellipsis().child(facts.join(" · ")))
    }

    /// Zoom for pictures, PDFs and text, pages for a PDF, playback for video and audio.
    fn controls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match &self.content {
            Content::Picture(picture) => {
                let natural = picture.natural(self.scale_factor);
                let scale = picture.zoom.scale(natural, self.stage);
                let words = if picture.zoom.is_fitted() { format!("Fit · {}", percent(scale)) } else { percent(scale) };
                let toggle: Box<dyn Action> = if picture.zoom.is_fitted() { ZoomActual.boxed_clone() } else { ZoomFit.boxed_clone() };
                vec![
                    action_button("quick-look-zoom-out", "minus", ZoomOut.boxed_clone(), !picture.zoom.is_fitted()).into_any_element(),
                    reading("quick-look-zoom", words, Some(toggle)).min_w(px(84.)).into_any_element(),
                    action_button("quick-look-zoom-in", "plus", ZoomIn.boxed_clone(), scale < super::zoom::MAX_SCALE).into_any_element(),
                    divider().into_any_element(),
                    action_button("quick-look-rotate", "rotate-cw", Rotate.boxed_clone(), !picture.rotating).into_any_element(),
                ]
            }
            Content::Pdf(pdf) => {
                let page = pdf.current();
                vec![
                    action_button("quick-look-previous-page", "chevron-left", PreviousPage.boxed_clone(), page > 0).into_any_element(),
                    reading("quick-look-page", format!("{} / {}", page + 1, pdf.count()), None).into_any_element(),
                    action_button("quick-look-next-page", "chevron-right", NextPage.boxed_clone(), page + 1 < pdf.count()).into_any_element(),
                    divider().into_any_element(),
                    action_button("quick-look-zoom-out", "minus", ZoomOut.boxed_clone(), pdf.zoom > super::pages::MIN_ZOOM).into_any_element(),
                    reading("quick-look-zoom", percent(pdf.zoom), Some(ZoomFit.boxed_clone())).into_any_element(),
                    action_button("quick-look-zoom-in", "plus", ZoomIn.boxed_clone(), pdf.zoom < super::pages::MAX_ZOOM).into_any_element(),
                ]
            }
            Content::Text(text) => vec![
                action_button("quick-look-zoom-out", "a-arrow-down", ZoomOut.boxed_clone(), text.size > super::TEXT_SIZES.0).into_any_element(),
                reading("quick-look-zoom", percent(text.size / TEXT_SIZE), Some(ZoomFit.boxed_clone())).into_any_element(),
                action_button("quick-look-zoom-in", "a-arrow-up", ZoomIn.boxed_clone(), text.size < super::TEXT_SIZES.1).into_any_element(),
            ],
            Content::Media(media) if !matches!(media.status.playback, Playback::Failed(_)) => self.playback(media, cx),
            _ => Vec::new(),
        }
    }

    fn playback(&self, media: &MediaView, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
            .min_w(px(80.))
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
        vec![
            glass_button("quick-look-play", Face::Glyph(if playing { "pause" } else { "play" })).on_click(cx.listener(|this, _, _, cx| this.toggle_playing(cx))).into_any_element(),
            time(status.position).into_any_element(),
            seek.into_any_element(),
            time(status.duration.unwrap_or_default()).into_any_element(),
            glass_button("quick-look-mute", Face::Glyph(if status.muted { "volume-x" } else { "volume-2" })).on_click(cx.listener(|this, _, _, cx| this.toggle_muted(cx))).into_any_element(),
        ]
    }
}

fn time(at: Duration) -> Div {
    div().flex_none().min_w(px(40.)).text_center().child(clock(at))
}

pub(super) fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
