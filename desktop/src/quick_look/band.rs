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
    div, img, linear_color_stop, linear_gradient, prelude::*, px, Action, AnyElement, Bounds, Context, Div, Font, FontWeight, ObjectFit, Pixels, RenderImage,
    ScrollEvent, Stateful, Window,
};

use super::player::{clock, speaker, Playback};
use super::view::{black, white};
use super::{
    Close, Content, MediaView, NextPage, OpenFind, OpenInApp, PreviousPage, QuickLook, Rotate, RotateBack, ToggleWrap, ZoomActual, ZoomFit, ZoomIn, ZoomOut, CHROME_FADE,
    STRIP_SLIDE, TEXT_SIZE,
};
use crate::components::glass::{draggable, glass_button, glass_divider, glass_reading, slider, wheel_step, GlassFace, SliderLook, GLASS_HEIGHT, READING_WIDTH};
use crate::components::{marquee, motion};
use crate::format::{file_size, type_description};
use crate::theme::*;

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

/// Between the row's three parts, and between controls.
const ROW_GAP: f32 = 16.;
const CONTROL_GAP: f32 = 6.;
/// The right side's least: Open in App and Close.
const ACTIONS_MIN: f32 = 140.;
/// The name's least, in a window too narrow for anything more.
const TITLE_MIN: f32 = 80.;

/// The widths of the name's and the actions' sides for a row `width` wide
/// whose controls need `controls`. The sides match, so the controls sit in
/// the middle of the window, until the window is too narrow; then the
/// actions keep their room, the name shrinks, and the controls keep theirs.
fn sides(width: f32, controls: f32) -> (f32, f32) {
    let row = width - PAD_X * 2.;
    let side = (row * 0.27).clamp(170., 340.);
    let spare = row - ROW_GAP * 2. - controls;
    if side * 2. <= spare {
        return (side, side);
    }
    let actions = (spare / 2.).clamp(ACTIONS_MIN, side);
    ((spare - actions).clamp(TITLE_MIN, side), actions)
}

/// The least width of a row of controls: `buttons` glass buttons, `readings`
/// readings, `dividers` dividers and `others` more, with the gaps between.
fn span(buttons: usize, readings: usize, dividers: usize, others: &[f32]) -> f32 {
    // A reading is a little wider than its least with "100 / 100" in it.
    let parts = buttons + readings + dividers + others.len();
    buttons as f32 * GLASS_HEIGHT + readings as f32 * (READING_WIDTH + 8.) + dividers as f32 * 9. + others.iter().sum::<f32>() + parts.saturating_sub(1) as f32 * CONTROL_GAP
}

/// The least width of the controls `content` shows, as `QuickLook::controls` lays them out.
fn controls_width(content: &Content) -> f32 {
    match content {
        Content::Picture(_) => span(4, 0, 1, &[PICTURE_READING]),
        Content::Pdf(_) => span(5, 2, 2, &[]),
        Content::Text(_) => span(4, 1, 1, &[]),
        Content::Media(media) if !matches!(media.status.playback, Playback::Failed(_)) => span(2, 0, 0, &[TIME_WIDTH, SEEK_MIN, TIME_WIDTH, VOLUME_WIDTH]),
        _ => 0.,
    }
}

/// "Fit · 100%" needs more than other readings.
const PICTURE_READING: f32 = 92.;
const TIME_WIDTH: f32 = 40.;
const SEEK_MIN: f32 = 80.;
const VOLUME_WIDTH: f32 = 72.;

/// What Open does: a folder opens here, a file in its app, and one that
/// gives no bytes on its provider's website, when it has one there.
fn open_label(subject: &super::Subject) -> Option<&'static str> {
    if subject.item.is_dir {
        Some("Open")
    } else if subject.api.representation(&subject.item, crate::api::Purpose::Copy).unavailable().is_some() {
        subject.api.web_link(&subject.item.path).map(|_| "Open in Google Drive")
    } else {
        Some("Open in App")
    }
}

/// A glass button that sends `action`.
fn action_button(id: &'static str, glyph: &'static str, action: Box<dyn Action>, enabled: bool) -> Stateful<Div> {
    glass_button(id, GlassFace::Glyph(glyph), enabled).on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// A reading that sends `action` when clicked, if it has one.
fn reading(id: &'static str, words: String, action: Option<Box<dyn Action>>) -> Stateful<Div> {
    glass_reading(id, words, action.is_some()).when_some(action, |reading, action| reading.on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx)))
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
        let (title, actions) = sides(width, controls_width(&self.content));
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
            .child(self.row(count, title, actions, window, cx))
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

    fn row(&self, count: usize, title: f32, actions: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let actions = div()
            .w(px(actions))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .children(open_label(&self.subject).map(|label| glass_button("quick-look-open", GlassFace::Words(label), true).on_click(|_, window, cx| window.dispatch_action(OpenInApp.boxed_clone(), cx))))
            .child(glass_button("quick-look-close", GlassFace::Glyph("x"), true).on_click(|_, window, cx| window.dispatch_action(Close.boxed_clone(), cx)));
        div()
            .flex_none()
            .h(px(ROW_H))
            .flex()
            .items_center()
            .gap(px(ROW_GAP))
            .child(self.title(count, title, window, cx))
            .child(div().flex_1().min_w_0().h_full().flex().items_center().justify_center().gap(px(CONTROL_GAP)).text_xs().text_color(white(0.8)).children(self.controls(cx)))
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
            Content::Text(text) => facts.push(format!("{}{}", counted(text.line_count, "line"), if text.truncated { ", the start" } else { "" })),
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
            .child(div().w(px(side)).text_size(px(11.)).text_color(white(0.6)).truncate().child(facts.join(" · ")))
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
                    glass_divider().into_any_element(),
                    action_button("quick-look-rotate-back", "rotate-ccw", RotateBack.boxed_clone(), true).into_any_element(),
                    action_button("quick-look-rotate", "rotate-cw", Rotate.boxed_clone(), true).into_any_element(),
                ]
            }
            Content::Pdf(pdf) => {
                let page = pdf.current();
                vec![
                    action_button("quick-look-previous-page", "chevron-left", PreviousPage.boxed_clone(), page > 0).into_any_element(),
                    reading("quick-look-page", format!("{} / {}", page + 1, pdf.count()), None).into_any_element(),
                    action_button("quick-look-next-page", "chevron-right", NextPage.boxed_clone(), page + 1 < pdf.count()).into_any_element(),
                    glass_divider().into_any_element(),
                    action_button("quick-look-zoom-out", "minus", ZoomOut.boxed_clone(), pdf.zoom > super::pages::MIN_ZOOM).into_any_element(),
                    reading("quick-look-zoom", percent(pdf.zoom), Some(ZoomFit.boxed_clone())).into_any_element(),
                    action_button("quick-look-zoom-in", "plus", ZoomIn.boxed_clone(), pdf.zoom < super::pages::MAX_ZOOM).into_any_element(),
                    glass_divider().into_any_element(),
                    action_button("quick-look-rotate", "rotate-cw", Rotate.boxed_clone(), true).into_any_element(),
                ]
            }
            Content::Text(text) => vec![
                action_button("quick-look-find", "search", OpenFind.boxed_clone(), true).into_any_element(),
                action_button("quick-look-wrap", "wrap-text", ToggleWrap.boxed_clone(), true).when(text.wrap, |button| button.bg(white(0.16))).into_any_element(),
                glass_divider().into_any_element(),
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
        let seek = draggable(slider("quick-look-seek", share, c(self.style.accent).into(), SliderLook::Glass, self.seek_bar.clone()), cx, Self::seek_pointer).flex_1().min_w(px(SEEK_MIN));
        let level = if status.muted { 0. } else { status.volume };
        let volume = draggable(slider("quick-look-volume", level, gpui::white(), SliderLook::Glass, self.volume_bar.clone()), cx, Self::volume_pointer)
            .flex_none()
            .w(px(VOLUME_WIDTH))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                this.step_volume(wheel_step(event), cx);
            }));
        vec![
            glass_button("quick-look-play", GlassFace::Glyph(if playing { "pause" } else { "play" }), true).on_click(cx.listener(|this, _, _, cx| this.toggle_playing(cx))).into_any_element(),
            time(status.position).into_any_element(),
            seek.into_any_element(),
            time(status.duration.unwrap_or_default()).into_any_element(),
            glass_button("quick-look-mute", GlassFace::Glyph(speaker(status.muted, status.volume)), true).on_click(cx.listener(|this, _, _, cx| this.toggle_muted(cx))).into_any_element(),
            volume.into_any_element(),
        ]
    }
}

fn time(at: Duration) -> Div {
    div().flex_none().min_w(px(TIME_WIDTH)).text_center().child(clock(at))
}

pub(super) fn counted(count: usize, noun: &str) -> String {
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
    fn the_sides_match_until_the_controls_need_their_room() {
        assert_eq!(sides(1400., 309.), (340., 340.));
        // 640 px, a PDF's controls: the actions keep theirs, the name gives way.
        let (title, actions) = sides(640., 309.);
        assert_eq!(actions, ACTIONS_MIN);
        assert!(title + actions + 309. + ROW_GAP * 2. <= 640. - PAD_X * 2. + 0.01, "{title} {actions}");
        assert!(title >= TITLE_MIN);
        assert_eq!(span(4, 2, 1, &[]), 309.);
    }
}
