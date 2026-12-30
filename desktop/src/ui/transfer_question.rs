//! What a running transfer asks: a name already taken, an item that failed,
//! a shortcut to a folder, an item that cannot be copied, or too little space. Rows put the label left and the value right; the choices
//! are the footer's buttons, and the ✕ cancels the transfer. Into Google
//! Drive, where two items can share a name, Rename is Keep both.

use gpui::{div, prelude::*, px, AnyElement, Context, MouseButton};

use crate::components::{Button, ButtonVariant, Modal, Toggle, Type};
use crate::format::{file_size, full_date};
use crate::theme::*;
use crate::api::Replace;
use crate::transfer::{Answer, KeepBoth, Question, Side};
use crate::workspace::transfers::Asked;
use crate::workspace::Workspace;

fn row(label: &'static str, value: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_h(px(30.))
        .child(div().flex_none().text_color(c(TEXT_SECONDARY)).child(label))
        .child(div().min_w_0().flex().justify_end().text_color(c(TEXT_PRIMARY)).child(value))
}

fn describe(side: &Side) -> String {
    match (side.is_dir, side.size) {
        (true, _) => format!("Folder · {}", full_date(side.mod_time)),
        (false, Some(size)) => format!("{} · {}", file_size(size), full_date(side.mod_time)),
        (false, None) => format!("Converted by Google · {}", full_date(side.mod_time)),
    }
}

impl Workspace {
    fn answer_button(&self, id: &'static str, label: &'static str, answer: Answer, primary: bool, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .label(label)
            .variant(if primary { ButtonVariant::Primary } else { ButtonVariant::Secondary })
            .on_click(cx.listener(move |this, _, _, cx| this.answer_transfer(answer, cx)))
    }

    pub(crate) fn render_transfer_question(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(pending) = self.transfer_question() else { return div().into_any_element() };
        let (title, mut rows, buttons): (String, Vec<gpui::Div>, Vec<Button>) = match &pending.question {
            Question::Conflict { name, existing, incoming, keep_both, replace, .. } => {
                let folders = existing.is_dir && incoming.is_dir;
                let (keep_label, keep_row) = match keep_both {
                    KeepBoth::Rename(rename_to) => ("Rename", row("Rename makes", div().min_w_0().truncate().child(rename_to.clone()))),
                    KeepBoth::SameName => ("Keep both", row("Keep both adds", div().min_w_0().truncate().child(format!("a second “{name}”")))),
                };
                let mut buttons = vec![
                    self.answer_button("transfer-skip", "Skip", Answer::Skip, false, cx),
                    self.answer_button("transfer-rename", keep_label, Answer::Rename, !folders && replace.is_none(), cx),
                ];
                if replace.is_some() {
                    buttons.push(self.answer_button("transfer-replace", "Replace", Answer::Replace, !folders, cx));
                }
                if folders {
                    buttons.push(self.answer_button("transfer-merge", "Merge", Answer::Merge, true, cx));
                }
                let mut rows = vec![row("Already there", describe(existing)), row("Coming in", describe(incoming)), keep_row];
                if *replace == Some(Replace::NewVersion) {
                    rows.push(row("Replace keeps", "the old one in its version history"));
                }
                (format!("“{name}” is already in {}", pending.folder), rows, buttons)
            }
            Question::Failed { name, error } => (
                format!("Could not transfer “{name}”"),
                vec![div().pb(px(6.)).text_color(c(TEXT_SECONDARY)).child(error.clone())],
                vec![
                    self.answer_button("transfer-skip", "Skip", Answer::Skip, false, cx),
                    self.answer_button("transfer-retry", "Retry", Answer::Retry, true, cx),
                ],
            ),
            Question::Shortcut { name, target } => (
                format!("“{name}” is a shortcut to a folder"),
                vec![div().pb(px(6.)).text_color(c(TEXT_SECONDARY)).child(match target {
                    Some(target) => format!("Copying it copies the folder “{target}” and everything in it."),
                    None => "Copying it copies the folder it leads to and everything in it.".to_string(),
                })],
                vec![
                    self.answer_button("transfer-skip", "Skip", Answer::Skip, false, cx),
                    self.answer_button("transfer-follow", "Copy the Folder", Answer::Follow, true, cx),
                ],
            ),
            Question::Unavailable { name, reason } => (
                format!("“{name}” cannot be copied"),
                vec![div().pb(px(6.)).text_color(c(TEXT_SECONDARY)).child(reason.clone())],
                vec![self.answer_button("transfer-skip", "Skip", Answer::Skip, true, cx)],
            ),
            Question::NoSpace { needed, free } => (
                "Not enough space".to_string(),
                vec![row("Needed", file_size(*needed)), row("Free", file_size(*free))],
                vec![self.answer_button("transfer-continue", "Transfer anyway", Answer::Continue, true, cx)],
            ),
        };
        if pending.more {
            let workspace = cx.entity().downgrade();
            rows.push(row(
                "Do this for the rest",
                div().debug_selector(|| "transfer-apply-all".into()).child(Toggle::new("transfer-apply-all", pending.apply_all).on_change(move |on, _, _, cx| {
                    workspace
                        .update(cx, |this, cx| {
                            if let Some(Asked::Transfer(pending)) = this.questions.front_mut() {
                                pending.apply_all = on;
                            }
                            cx.notify();
                        })
                        .ok();
                })),
            ));
        }
        div()
            .id("transfer-question")
            .debug_selector(|| "transfer-question".into())
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title(title)
                    .on_close(cx.listener(|this, _, _, cx| this.answer_transfer(Answer::Cancel, cx)))
                    .body(div().flex().flex_col().type_13().children(rows))
                    .footer(div().flex().gap(px(8.)).children(buttons)),
            )
            .into_any_element()
    }
}
