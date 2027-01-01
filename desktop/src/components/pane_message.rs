//! Empty and failed listings in the browser and file chooser.
use gpui::{div, prelude::*, px, Div, SharedString};

use super::Type;
use crate::{theme::*, ui::icon};

pub fn pane_message(glyph: &'static str, message: impl Into<SharedString>) -> Div {
    let color = if glyph == "alert-triangle" { DANGER } else { ACCENT };
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .px(px(16.))
        .child(
            div().flex_none().size(px(56.)).flex().items_center().justify_center().rounded(px(16.)).bg(alpha(color, 0.1)).child(icon(
                glyph,
                26.,
                c(color),
            )),
        )
        .child(div().w_full().max_w(px(416.)).type_13().text_center().text_color(c(TEXT_SECONDARY)).child(message.into()))
}
