//! `BrowseDialogs.svelte`: the name dialog for new folders, new files and rename.

use gpui::{div, prelude::*, px, Context};

use crate::components::{Button, Input, Modal};
use crate::theme::*;
use crate::workspace::library::LibraryAction;
use crate::workspace::operations::{DialogKind, OperationDialog};
use crate::workspace::Workspace;

impl Workspace {
    pub(crate) fn render_operation_dialog(&self, window: &gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(dialog) = &self.operation_dialog else {
            return div().into_any_element();
        };
        let busy = self.operation_status.is_busy();
        let error = self.dialog_error.clone();
        let field = self.dialog_field.clone();
        let focused = field.read(cx).is_focused(window);
        div()
            .id("operation-overlay")
            .absolute()
            .inset_0()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title(dialog.title())
                    .on_close(cx.listener(|this, _, window, cx| this.close_dialog(window, cx)))
                    .when_some(
                        match &dialog.kind {
                            DialogKind::Library(LibraryAction::Collect(_, _, choices)) if !choices.is_empty() => Some(choices),
                            _ => None,
                        },
                        |modal, choices| {
                            modal.body(
                                div()
                                    .id("collection-list")
                                    .max_h(px(220.))
                                    .overflow_y_scroll()
                                    .mb(px(8.))
                                    .flex()
                                    .flex_col()
                                    .children(choices.iter().enumerate().map(|(i, collection)| {
                                        let chosen = collection.clone();
                                        Button::new(("collect", i))
                                            .label(collection.name.clone())
                                            .variant(crate::components::ButtonVariant::Ghost)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Some(OperationDialog {
                                                    kind: DialogKind::Library(LibraryAction::Collect(api, paths, _)),
                                                    ..
                                                }) = this.operation_dialog.take()
                                                {
                                                    this.add_to_collection(api, Some(chosen.clone()), None, paths, cx);
                                                    this.focus_handle.focus(window, cx);
                                                }
                                            }))
                                    })),
                            )
                        },
                    )
                    .body(Input::new("").focused(focused).invalid(error.is_some()).editor(field))
                    .when_some(
                        match &dialog.kind {
                            DialogKind::Library(LibraryAction::NewSmart(_, field)) => Some(field),
                            _ => None,
                        },
                        |modal, words| {
                            modal.body(
                                div()
                                    .mt(px(8.))
                                    .child(Input::new("").focused(words.read(cx).is_focused(window)).editor(words.clone())),
                            )
                        },
                    )
                    .when_some(error, |modal, error| {
                        modal.body(div().mt(px(8.)).text_size(px(12.)).text_color(c(DANGER)).child(error))
                    })
                    .footer(
                        Button::new("operation-confirm")
                            .label(dialog.confirm_label())
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.on_dialog_field(&crate::components::InputEvent::Submit, window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}
