//! Add location dialog.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, SharedString};

use super::{icon, TextScale};
use crate::components::{motion, Button, ButtonVariant, Modal, ROUNDED_LG};
use crate::theme::*;
use crate::workspace::starting_point::Choice;
use crate::workspace::Workspace;

/// A choice's test selector, icon, name and what it does.
fn copy(choice: Choice) -> (&'static str, &'static str, &'static str, &'static str) {
    match choice {
        Choice::Server => ("starting-server", "server", "Pair a BoxBox server", "Access files on your home server."),
        Choice::GoogleDrive => ("starting-google", "cloud", "Connect Google Drive", "Browse, search and download directly from Google."),
        Choice::Bucket => ("starting-bucket", "database", "S3-compatible storage", "Browse and copy files in a bucket on Amazon S3, R2, B2, Wasabi or MinIO."),
    }
}

impl Workspace {
    /// One place to start from or add. The keyboard's choice has the hover's focus border.
    fn starting_choice(&self, choice: Choice, highlighted: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, glyph, title, detail) = copy(choice);
        // flex items-start gap-3 rounded-lg border border-border-primary p-3
        let row = div()
            .id(id)
            .debug_selector(move || id.to_string())
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(ROUNDED_LG))
            .border_1()
            .border_color(c(if highlighted { BORDER_FOCUS } else { BORDER_PRIMARY }))
            .cursor_pointer()
            .hover(|style| style.border_color(c(BORDER_FOCUS)))
            .child(div().pt(px(2.)).child(icon(glyph, 20., c(TEXT_SECONDARY))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_13().font_weight(FontWeight::MEDIUM).text_color(c(TEXT_PRIMARY)).child(title))
                    .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).child(detail)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.choose_starting_point(choice, window, cx)));
        // bg-surface-primary, hover:bg-surface-tertiary
        motion::interact(SharedString::from(format!("{id}-feedback")), row).base(c(SURFACE_PRIMARY)).fill(c(SURFACE_TERTIARY)).rounded(ROUNDED_LG)
    }

    pub(crate) fn render_starting_point(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = self.starting_point else { return div().into_any_element() };
        let choices = self.starting_choices().into_iter().map(|choice| self.starting_choice(choice, open.highlighted == Some(choice), cx).into_any_element()).collect::<Vec<_>>();
        let body = div().flex().flex_col().gap(px(8.)).children(choices);
        let close = Button::new("starting-close")
            .label("Close")
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|this, _, window, cx| this.close_starting_point(window, cx)));
        div()
            .id("starting-point")
            .debug_selector(|| "starting-point".into())
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title("Add location")
                    .seamless()
                    .close_selector("location-header-close")
                    .without_close_button()
                    .on_close(cx.listener(|this, _, window, cx| this.close_starting_point(window, cx)))
                    .body(body)
                    .footer(close),
            )
            .into_any_element()
    }
}
