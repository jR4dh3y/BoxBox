//! Controls drawn over a picture or video, as Quick Look's band shows them:
//! white on the dark shade, the same over any colour behind. A glyph stands
//! alone, as video players draw their controls, and a soft square shows
//! under it while the pointer is on it. The web app's preview has no such
//! band, so these have no Svelte twin.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, relative, Bounds, Context, Div, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollWheelEvent,
    SharedString, Stateful,
};

use crate::ui::icon;

/// The height of a glass button.
pub const GLASS_HEIGHT: f32 = 30.;
/// The narrowest a glass reading is, so it does not jump as it changes.
pub const READING_WIDTH: f32 = 64.;
/// Corners of a glass button's hover square and of a pill with words.
const CORNER: f32 = 6.;

fn white(alpha: f32) -> Hsla {
    gpui::white().opacity(alpha)
}

/// What a glass button shows: a glyph alone, or words on a pill.
pub enum GlassFace {
    Glyph(&'static str),
    Words(&'static str),
}

/// A button over a picture, dimmed when it would do nothing.
pub fn glass_button(id: &'static str, face: GlassFace, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_none()
        .h(px(GLASS_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(CORNER))
        .map(|button| match face {
            // Words need a shape to read as a button; a glyph does not.
            GlassFace::Words(words) => button.px(px(12.)).bg(white(0.14)).hover(|style| style.bg(white(0.24))).child(words),
            GlassFace::Glyph(glyph) => button.w(px(GLASS_HEIGHT)).hover(|style| style.bg(white(0.14))).child(icon(glyph, 18., gpui::white().into())),
        })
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
        .rounded(px(CORNER))
        .text_xs()
        .text_color(white(0.85))
        .child(words.into())
        .when(clickable, |reading| reading.cursor_pointer().hover(|style| style.bg(white(0.1))))
}

/// A thin rule between groups of glass buttons.
pub fn glass_divider() -> Div {
    div().flex_none().w(px(1.)).h(px(18.)).mx(px(4.)).bg(white(0.18))
}

/// How a slider looks: over a picture, or on the panel's surface.
pub enum SliderLook {
    Glass,
    Surface { track: Hsla },
}

/// A seek bar or volume slider `share` of the way along, its bounds written
/// to `bounds` each frame for the caller's press and drag handlers. Its
/// handle is a short upright bar, as GNOME's sliders draw it.
pub fn slider(id: &'static str, share: f32, fill: Hsla, look: SliderLook, bounds: Rc<Cell<Bounds<Pixels>>>) -> Stateful<Div> {
    let (track, thickness, height, handle) = match look {
        SliderLook::Glass => (white(0.25), 4., 20., Some(white(1.))),
        SliderLook::Surface { track } => (track, 3., 16., None),
    };
    let line = div()
        .relative()
        .w_full()
        .h(px(thickness))
        .rounded(px(thickness / 2.))
        .bg(track)
        .child(div().h_full().w(relative(share)).rounded(px(thickness / 2.)).bg(fill))
        .children(handle.map(|color| {
            div().absolute().top(px((thickness - 14.) / 2.)).left(relative(share)).ml(px(-2.)).w(px(4.)).h(px(14.)).rounded(px(2.)).bg(color).shadow_md()
        }));
    div()
        .id(id)
        .relative()
        .h(px(height))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(gpui::canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {}).absolute().inset_0())
        .child(line)
}

/// Where on a slider `x` falls, from 0 at its left to 1 at its right.
pub fn slider_share(bounds: Bounds<Pixels>, x: Pixels) -> Option<f32> {
    (bounds.size.width > px(0.)).then(|| ((x - bounds.left()) / bounds.size.width).clamp(0., 1.))
}

/// What the pointer did on a slider.
pub enum SliderPointer {
    Down,
    Move { held: bool },
    Up,
}

/// A drag on a slider, which moves it only when the press began on it:
/// a press elsewhere that wanders over it does not.
#[derive(Default)]
pub struct SliderDrag(bool);

impl SliderDrag {
    /// Whether `pointer` sets the slider to where it is.
    pub fn follow(&mut self, pointer: SliderPointer) -> bool {
        match pointer {
            SliderPointer::Down => self.0 = true,
            SliderPointer::Move { held: false } | SliderPointer::Up => self.0 = false,
            SliderPointer::Move { held: true } => {}
        }
        self.0
    }
}

/// `slider` with its press, drag and release sent to `on` with the pointer's x.
pub fn draggable<V: 'static>(slider: Stateful<Div>, cx: &mut Context<V>, on: fn(&mut V, Pixels, SliderPointer, &mut Context<V>)) -> Stateful<Div> {
    slider
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| on(this, event.position.x, SliderPointer::Down, cx)))
        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            on(this, event.position.x, SliderPointer::Move { held: event.pressed_button == Some(MouseButton::Left) }, cx)
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(move |this, event: &MouseUpEvent, _, cx| on(this, event.position.x, SliderPointer::Up, cx)))
        .on_mouse_up_out(MouseButton::Left, cx.listener(move |this, event: &MouseUpEvent, _, cx| on(this, event.position.x, SliderPointer::Up, cx)))
}

/// A wheel turn or swipe over a volume control, as a step up or down: a
/// twentieth a notch, as GNOME's volume steps.
pub fn wheel_step(event: &ScrollWheelEvent) -> f32 {
    let delta = event.delta.pixel_delta(px(20.));
    let along = if f32::from(delta.y).abs() >= f32::from(delta.x).abs() { delta.y } else { -delta.x };
    (f32::from(along) / 20.).clamp(-1., 1.) * 0.05
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_press_on_the_slider_drags_it() {
        let mut gesture = SliderDrag::default();
        assert!(!gesture.follow(SliderPointer::Move { held: true }), "a press elsewhere wandered over the slider");
        assert!(gesture.follow(SliderPointer::Down));
        assert!(gesture.follow(SliderPointer::Move { held: true }));
        assert!(!gesture.follow(SliderPointer::Up));
        assert!(!gesture.follow(SliderPointer::Move { held: true }));
        gesture.follow(SliderPointer::Down);
        assert!(!gesture.follow(SliderPointer::Move { held: false }), "released outside the window");
        assert!(!gesture.follow(SliderPointer::Move { held: true }));
    }

    #[test]
    fn a_slider_reads_where_it_is_pressed() {
        let bounds = Bounds::new(gpui::point(px(100.), px(0.)), gpui::size(px(200.), px(20.)));
        assert_eq!(slider_share(bounds, px(150.)), Some(0.25));
        assert_eq!(slider_share(bounds, px(50.)), Some(0.));
        assert_eq!(slider_share(bounds, px(400.)), Some(1.));
        assert_eq!(slider_share(Bounds::default(), px(10.)), None);
    }
}
