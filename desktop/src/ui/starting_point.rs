//! Add location dialog.

use gpui::{div, img, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, SharedString};

use super::{icon, TextScale};
use crate::components::{motion, Modal, ModalSize};
use crate::theme::*;
use crate::workspace::starting_point::Choice;
use crate::workspace::Workspace;

impl Workspace {
    fn starting_choice(&self, choice: Choice, highlighted: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, logo, title) = match choice {
            Choice::Server => ("starting-server", img("logos/boxbox.png").size(px(32.)), "Pair a BoxBox server"),
            Choice::GoogleDrive => ("starting-google", img("logos/google-drive.png").size(px(28.)), "Connect Google Drive"),
            Choice::Bucket => ("starting-bucket", img("logos/amazon-s3.png").size(px(28.)), "S3-compatible storage"),
        };
        let row = div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(10.))
            .cursor_pointer()
            .text_sm_tw()
            .font_weight(if highlighted { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(c(if highlighted { WHITE } else { TEXT_PRIMARY }))
            .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().child(logo))
            .child(div().flex_1().child(title))
            .child(icon("chevron-right", 16., c(if highlighted { TEXT_PRIMARY } else { TEXT_MUTED })))
            .on_click(cx.listener(move |this, _, window, cx| this.choose_starting_point(choice, window, cx)));
        motion::interact(SharedString::from(format!("{id}-feedback")), row)
            .selected(highlighted.then(|| self.selection_color()))
            .fill(alpha(WHITE, 0.08))
            .rounded(12.)
    }

    pub(crate) fn render_starting_point(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = self.starting_point else { return div().into_any_element() };
        let choices = self.starting_choices().into_iter().map(|choice| self.starting_choice(choice, open.highlighted == Some(choice), cx));
        let list = div()
            .flex()
            .flex_col()
            .flex_none()
            .rounded(px(16.))
            .bg(c(SURFACE_PRIMARY))
            .p(px(4.))
            .children(choices);
        div()
            .id("starting-point")
            .debug_selector(|| "starting-point".into())
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .size(ModalSize::Sm)
                    .settings_title("Add location")
                    .close_selector("starting-close")
                    .on_close(cx.listener(|this, _, window, cx| this.close_starting_point(window, cx)))
                    .body(list),
            )
            .into_any_element()
    }
}
