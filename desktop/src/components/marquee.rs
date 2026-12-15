//! A one-line label cut with an ellipsis that, while the pointer rests on it
//! and only when it is cut, scrolls sideways to show the rest, as macOS's
//! Finder and music players scroll a long title.

use std::time::Instant;

use gpui::{div, prelude::*, px, AnyElement, Font, SharedString, TextRun, Window};

use super::Ellipsis as _;

/// The pointer rests this long before the label moves.
const PAUSE: f32 = 0.6;
/// Pixels a second.
const SPEED: f32 = 36.;
/// Between the end of the text and its next start.
const GAP: f32 = 40.;

/// `text` in `width` pixels of `font` at `size`; it scrolls while `hovered`
/// says since when the pointer rests on it. Line breaks, which a Linux file
/// name can hold, show as `⏎`, so the label stays one line.
pub fn marquee(text: SharedString, font: Font, size: f32, width: f32, hovered: Option<Instant>, window: &mut Window) -> AnyElement {
    let text = one_line(text);
    let label = div().w(px(width)).ellipsis().child(text.clone());
    let Some(since) = hovered else { return label.into_any_element() };
    let run = TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    let length = f32::from(window.text_system().shape_line(text.clone(), px(size), &[run], None).width);
    if length <= width {
        return label.into_any_element();
    }
    window.request_animation_frame();
    let offset = ((since.elapsed().as_secs_f32() - PAUSE).max(0.) * SPEED) % (length + GAP);
    div()
        .relative()
        .w(px(width))
        .h(px(size * 1.4))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(-offset))
                .flex()
                .whitespace_nowrap()
                .child(div().flex_none().w(px(length + GAP)).child(text.clone()))
                .child(div().flex_none().child(text)),
        )
        .into_any_element()
}

fn one_line(text: SharedString) -> SharedString {
    if !text.contains(['\n', '\r']) {
        return text;
    }
    text.replace("\r\n", "⏎").replace(['\n', '\r'], "⏎").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_show_as_one_line() {
        assert_eq!(one_line("a\nb\r\nc\rd".into()).as_ref(), "a⏎b⏎c⏎d");
        assert_eq!(one_line("plain".into()).as_ref(), "plain");
    }
}
