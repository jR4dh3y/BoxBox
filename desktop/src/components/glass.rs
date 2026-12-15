//! Controls drawn over a picture or video, as Quick Look's band shows them:
//! translucent white on the dark shade, the same over any colour behind.
//! The web app's preview has no such band, so these have no Svelte twin.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{div, prelude::*, px, relative, Bounds, Div, FontWeight, Hsla, Pixels, SharedString, Stateful};

use crate::ui::icon;

/// The height of a glass button.
pub const GLASS_HEIGHT: f32 = 30.;
/// The narrowest a glass reading is, so it does not jump as it changes.
pub const READING_WIDTH: f32 = 64.;

fn white(alpha: f32) -> Hsla {
    gpui::white().opacity(alpha)
}

/// What a glass button shows: a glyph in a circle, or words in a pill.
pub enum GlassFace {
    Glyph(&'static str),
    Words(&'static str),
}

/// A round button over a picture, dimmed when it would do nothing.
pub fn glass_button(id: &'static str, face: GlassFace, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(GLASS_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .map(|button| match face {
            GlassFace::Words(words) => button.px(px(14.)).child(words),
            GlassFace::Glyph(glyph) => button.w(px(GLASS_HEIGHT)).child(icon(glyph, 16., gpui::white().into())),
        })
        .rounded_full()
        .bg(white(0.12))
        .hover(|style| style.bg(white(0.22)))
        .active(super::pressed)
        .cursor_pointer()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(white(1.))
        .when(!enabled, |button| button.opacity(0.35))
}

/// A zoom or page reading between two glass buttons; `clickable` when it
/// does something, which the caller wires.
pub fn glass_reading(id: &'static str, words: impl Into<SharedString>, clickable: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .min_w(px(READING_WIDTH))
        .h(px(GLASS_HEIGHT))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_xs()
        .text_color(white(0.85))
        .child(words.into())
        .when(clickable, |reading| reading.cursor_pointer().hover(|style| style.bg(white(0.1))))
}

/// A thin rule between groups of glass buttons.
pub fn glass_divider() -> Div {
    div().flex_none().w(px(1.)).h(px(18.)).mx(px(4.)).bg(white(0.18))
}

/// How a seek bar looks: over a picture, or on the panel's surface.
pub enum SeekLook {
    Glass,
    Surface { track: Hsla },
}

/// A seek bar `share` of the way through, its bounds written to `bounds`
/// each frame for the caller's press and drag handlers.
pub fn seek_bar(id: &'static str, share: f32, fill: Hsla, look: SeekLook, bounds: Rc<Cell<Bounds<Pixels>>>) -> Stateful<Div> {
    let (track, thickness, height, knob) = match look {
        SeekLook::Glass => (white(0.25), 4., 20., true),
        SeekLook::Surface { track } => (track, 3., 16., false),
    };
    let line = div()
        .relative()
        .w_full()
        .h(px(thickness))
        .rounded_full()
        .bg(track)
        .child(div().h_full().w(relative(share)).rounded_full().bg(fill))
        .when(knob, |line| line.child(div().absolute().top(px(-4.)).left(relative(share)).ml(px(-6.)).size(px(12.)).rounded_full().bg(white(1.)).shadow_md()));
    div()
        .id(id)
        .relative()
        .flex_1()
        .h(px(height))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(gpui::canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {}).absolute().inset_0())
        .child(line)
}
