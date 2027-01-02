//! One-field prompts. File commands share a searchable title menu.

use gpui::{div, prelude::*, px, Context, MouseButton, Window};

use super::{icon, TextScale};
use crate::components::{Button, Input, InputEvent, Modal};
use crate::theme::*;
use crate::workspace::library::LibraryAction;
use crate::workspace::operations::{DialogKind, OperationDialog};
use crate::workspace::Workspace;

impl Workspace {
    pub(crate) fn render_operation_dialog(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(dialog) = &self.operation_dialog else { return div().into_any_element() };
        let field = self.dialog_field.clone();
        let focused = field.read(cx).is_focused(window);
        let picking = matches!(dialog.kind, DialogKind::Picker(_));
        let input = Input::new("").focused(focused).invalid(!picking && self.dialog_error.is_some()).editor(field);
        let modal = Modal::new().on_close(cx.listener(|this, _, window, cx| this.close_dialog(window, cx)));
        let modal = if let DialogKind::Picker(picker) = &dialog.kind {
            let commands = self.name_commands(cx);
            let choices = div()
                .mt(px(8.))
                .p(px(4.))
                .rounded(px(8.))
                .bg(c(SURFACE_PRIMARY))
                .when(commands.is_empty(), |list| list.child(div().p(px(8.)).text_13().text_color(c(TEXT_MUTED)).child("No commands found")))
                .children(commands.into_iter().enumerate().map(|(index, command)| {
                    div()
                        .id(command.icon())
                        .debug_selector(move || command.icon().to_string())
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(9.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_13()
                        .text_color(c(TEXT_PRIMARY))
                        .when(index == picker.active, |row| row.bg(self.selection_color()))
                        .hover(|row| row.bg(c(SURFACE_ELEVATED)))
                        .child(icon(command.icon(), 16., c(TEXT_SECONDARY)))
                        .child(command.label())
                        .on_click(cx.listener(move |this, _, window, cx| this.choose_name_command(command, window, cx)))
                }));
            modal.title(dialog.title()).body(input).body(choices)
        } else {
            let modal = match dialog.kind.name_command() {
                Some(command) => modal.title(
                    div()
                        .id("name-command")
                        .debug_selector(|| "name-command".into())
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(icon(command.icon(), 17., c(TEXT_SECONDARY)))
                        .child(command.label())
                        .child(icon("chevron-down", 14., c(TEXT_MUTED)))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_name_commands(window, cx))),
                ),
                None => modal.title(dialog.title()),
            };
            let confirm = Button::new("operation-confirm")
                .label(dialog.confirm_label())
                .disabled(self.operation_status.is_busy())
                .on_click(cx.listener(|this, _, window, cx| this.on_dialog_field(&InputEvent::Submit, window, cx)));
            modal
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
                .body(div().flex().items_center().gap(px(9.)).child(div().flex_1().min_w_0().child(input)).child(confirm))
                .when_some(
                    match &dialog.kind {
                        DialogKind::Library(LibraryAction::NewSmart(_, words)) => Some(words),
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
                .when_some(self.dialog_error.clone(), |modal, error| modal.body(div().mt(px(8.)).text_xs_tw().text_color(c(DANGER)).child(error)))
        };
        div()
            .id("operation-overlay")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(Self::name_command_key))
            .child(modal)
            .into_any_element()
    }
}
