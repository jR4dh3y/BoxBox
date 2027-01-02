//! The bulk rename dialog (variant C, "Name pattern"): one field where text
//! and tokens sit together, the buttons that insert tokens, the options of
//! the tokens in use, a preview of every new name with its problem as a
//! coloured word, and the problem count beside Cancel and Rename N.

use gpui::{
    anchored, deferred, div, point, prelude::*, px, uniform_list, AnchoredPositionMode, AnyElement, Context, Entity, SharedString,
    Window,
};

use crate::components::{
    Button, ButtonSize, ButtonVariant, ContextMenu, Input, MenuItem, Modal, ModalSize, TextField, Toggle, Tooltip, Type,
};
use crate::rename::pattern::{Case, DateFormat, DateSource, DateToken, Token};
use crate::rename::preview::Tone;
use crate::rename::Batch;
use crate::theme::*;
use crate::workspace::bulk_rename::{Menu, Stage};
use crate::workspace::Workspace;

const ROW: f32 = 28.;
/// Rows the preview shows before it scrolls.
const ROWS: usize = 9;

fn tone(tone: Tone) -> u32 {
    match tone {
        Tone::Danger => DANGER,
        Tone::Warning => WARNING,
    }
}

impl Workspace {
    /// A small field with its label, for the Number token's options.
    fn rename_option(
        &self,
        label: &'static str,
        field: &Entity<TextField>,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let focused = field.read(cx).is_focused(window);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().type_xs().text_color(c(TEXT_SECONDARY)).child(label))
            .child(div().w(px(width)).child(Input::new("").focused(focused).editor(field.clone())))
    }

    fn rename_menu(&self, menu: Menu, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = &self.bulk_rename else {
            return div().into_any_element();
        };
        let items: Vec<MenuItem> = match menu {
            Menu::Date => {
                let insert = |id: &'static str, label: &'static str, source: DateSource| {
                    MenuItem::action(id, label).on_select(cx.listener(move |this, _, window, cx| {
                        this.insert_rename_token(
                            Token::Date(DateToken {
                                source,
                                format: DateFormat::default(),
                            }),
                            window,
                            cx,
                        );
                    }))
                };
                let sample = chrono::NaiveDate::from_ymd_opt(2026, 12, 26)
                    .and_then(|day| day.and_hms_opt(14, 3, 11))
                    .unwrap_or_default();
                let mut items = vec![
                    insert("rename-date-taken", "Date taken", DateSource::Taken),
                    insert("rename-date-modified", "Date modified", DateSource::Modified),
                    MenuItem::Separator,
                ];
                items.extend(DateFormat::ALL.into_iter().enumerate().map(|(index, format)| {
                    let item = MenuItem::action(SharedString::from(format!("rename-date-format-{index}")), format.write(sample));
                    let item = if format == state.date_format { item.icon("check") } else { item };
                    item.on_select(cx.listener(move |this, _, _, cx| this.set_rename_date_format(format, cx)))
                }));
                items
            }
            Menu::Case => Case::OPTIONS
                .iter()
                .enumerate()
                .map(|(index, (case, label))| {
                    let case = *case;
                    let item = MenuItem::action(SharedString::from(format!("rename-case-{index}")), *label);
                    let item = if case == state.case { item.icon("check") } else { item };
                    item.on_select(cx.listener(move |this, _, _, cx| this.set_rename_case(case, cx)))
                })
                .collect(),
        };
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Local)
                .position(point(px(0.), px(30.)))
                .snap_to_window()
                .child(
                    div()
                        .id("rename-menu")
                        .occlude()
                        .min_w(px(180.))
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            if let Some(state) = this.bulk_rename.as_mut() {
                                state.menu = None;
                            }
                            cx.notify();
                        }))
                        .child(ContextMenu::new(items)),
                ),
        )
        .with_priority(3)
        .into_any_element()
    }

    pub(crate) fn render_bulk_rename(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = &self.bulk_rename else {
            return div().into_any_element();
        };
        let renaming = state.stage == Stage::Renaming;
        let count = state.preview.renames();
        let pattern_focused = state.fields.pattern.read(cx).is_focused(window);
        let token_button = |id: &'static str, label: &'static str, glyph: &'static str, token: Token, cx: &mut Context<Self>| {
            Button::new(id)
                .label(label)
                .icon(glyph)
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .on_click(cx.listener(move |this, _, window, cx| this.insert_rename_token(token, window, cx)))
        };
        let menu_button = |id: &'static str, label: String, glyph: &'static str, menu: Menu, cx: &mut Context<Self>| {
            div()
                .relative()
                .child(
                    Button::new(id)
                        .label(label)
                        .icon(glyph)
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_rename_menu(menu, cx))),
                )
                .when(state.menu == Some(menu), |slot| {
                    slot.child(div().absolute().top_0().left_0().child(self.rename_menu(menu, cx)))
                })
        };
        let case_label = match state.case {
            Case::Keep => "Case".to_string(),
            case => case.label().to_string(),
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(token_button("rename-number", "Number", "hash", Token::Number(state.numbering), cx))
            .child(menu_button("rename-date", "Date".into(), "calendar", Menu::Date, cx))
            .child(token_button("rename-old-name", "Old name", "pencil", Token::OldName, cx))
            .child(
                Button::new("rename-replace")
                    .label("Find and replace")
                    .icon("replace")
                    .variant(if state.replacing {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_rename_replace(window, cx))),
            )
            .child(menu_button("rename-case", case_label, "case-sensitive", Menu::Case, cx));
        let numbering = state.has_number().then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(16.))
                .child(self.rename_option("Start at", &state.fields.start, 72., window, cx))
                .child(self.rename_option("Step", &state.fields.step, 56., window, cx))
                .child(self.rename_option("Digits", &state.fields.digits, 56., window, cx))
        });
        let replacing = state.replacing.then(|| {
            let workspace = cx.entity().downgrade();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new("")
                            .focused(state.fields.find.read(cx).is_focused(window))
                            .editor(state.fields.find.clone()),
                    ),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new("")
                            .focused(state.fields.with.read(cx).is_focused(window))
                            .editor(state.fields.with.clone()),
                    ),
                )
                .child(
                    div()
                        .flex_none()
                        .type_xs()
                        .text_color(c(TEXT_SECONDARY))
                        .child("Regular expression"),
                )
                .child(Toggle::new("rename-regex", state.regex).on_change(move |on, _, _, cx| {
                    workspace.update(cx, |this, cx| this.toggle_rename_regex(on, cx)).ok();
                }))
        });
        let one_by_one = (state.batch == Batch::OneByOne).then(|| {
            div()
                .type_xs()
                .text_color(c(TEXT_MUTED))
                .child("This bucket renames one item at a time. If one fails, those before it keep their new names.")
        });
        let rows = state.preview.rows.len();
        let header = div()
            .flex()
            .gap(px(12.))
            .px(px(8.))
            .pb(px(4.))
            .border_b_1()
            .border_color(c(BORDER_SECONDARY))
            .type_11()
            .text_color(c(TEXT_SECONDARY))
            .child(div().flex_1().min_w_0().child("Name"))
            .child(div().flex_1().min_w_0().child("New name"))
            .child(div().w(px(110.)));
        let list = uniform_list(
            "rename-preview",
            rows,
            cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                let Some(state) = &this.bulk_rename else { return Vec::new() };
                range
                    .filter_map(|index| {
                        let row = state.preview.rows.get(index)?;
                        let changed = row.new != row.old;
                        let problem = row.problem.as_ref().map(|problem| {
                            let word = div().text_color(c(tone(problem.tone()))).child(problem.word());
                            match problem.reason() {
                                Some(reason) => {
                                    let reason = SharedString::from(reason.to_string());
                                    word.id(("rename-reason", index)).tooltip(Tooltip::text(reason)).into_any_element()
                                }
                                None => word.into_any_element(),
                            }
                        });
                        Some(
                            div()
                                .id(("rename-row", index))
                                .debug_selector(move || format!("rename-row-{index}"))
                                .h(px(ROW))
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .px(px(8.))
                                .type_xs()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(c(TEXT_SECONDARY))
                                        .child(row.old.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(c(if changed { TEXT_PRIMARY } else { TEXT_MUTED }))
                                        .child(row.new.clone()),
                                )
                                .child(div().w(px(110.)).flex().justify_end().truncate().children(problem)),
                        )
                    })
                    .collect()
            }),
        )
        .h(px(ROW * rows.clamp(1, ROWS) as f32));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .debug_selector(|| "rename-pattern".into())
                    .child(Input::new("").focused(pattern_focused).editor(state.fields.pattern.clone())),
            )
            .child(buttons)
            .children(numbering)
            .children(replacing)
            .children(one_by_one)
            .child(div().flex().flex_col().child(header).child(list));
        let summary = match &state.stage {
            Stage::Failed(message) => Some((message.clone(), DANGER)),
            _ => state.preview.summary().map(|(text, kind)| (text, tone(kind))),
        };
        div()
            .id("bulk-rename-overlay")
            .absolute()
            .inset_0()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Modal::new()
                    .title(format!("Rename {} items", state.count()))
                    .size(ModalSize::Xl)
                    .close_selector("close-bulk-rename")
                    .on_close(cx.listener(|this, _, window, cx| this.close_bulk_rename(window, cx)))
                    .body(body)
                    .footer(
                        div()
                            .mr_auto()
                            .min_w_0()
                            .truncate()
                            .type_xs()
                            .when_some(summary, |line, (text, color)| line.text_color(c(color)).child(text)),
                    )
                    .footer(
                        Button::new("rename-cancel")
                            .label("Cancel")
                            .variant(ButtonVariant::Secondary)
                            .disabled(renaming)
                            .on_click(cx.listener(|this, _, window, cx| this.close_bulk_rename(window, cx))),
                    )
                    .footer(
                        Button::new("rename-confirm")
                            .label(if renaming {
                                "Renaming…".to_string()
                            } else {
                                format!("Rename {count}")
                            })
                            .disabled(renaming || count == 0)
                            .on_click(cx.listener(|this, _, window, cx| this.run_bulk_rename(window, cx))),
                    ),
            )
            .into_any_element()
    }
}
