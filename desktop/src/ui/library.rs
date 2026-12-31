use gpui::{div, img, prelude::*, px, AnyElement, Context, FontWeight, ObjectFit, Window};

use super::{icon, TextScale};
use crate::components::TextField;
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::pane::Page;
use crate::theme::*;
use crate::workspace::confirm::Confirm;
use crate::workspace::library::LibraryAction;
use crate::workspace::operations::PaneTarget;
use crate::workspace::pages::{Card, Cards};
use crate::workspace::Workspace;

impl Workspace {
    pub(crate) fn render_library(&self, target: PaneTarget, cards: &Cards, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let width = self.pane_width(target, window) - 48.;
        let columns = if width >= 1184. {
            3
        } else if width >= 784. {
            2
        } else {
            1
        };
        let card_width = (width + 12.) / columns as f32 - 12.;
        let mut page = div().id("library").size_full().overflow_y_scroll().p(px(24.)).text_13();
        for (title, smart, items) in [
            ("Smart folders", true, &cards.smart_folders),
            ("Collections", false, &cards.collections),
        ] {
            let new = Button::new(title)
                .label("New")
                .icon("plus")
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if smart {
                        let Some(pane) = this.pane_by_id(target.0) else { return };
                        let words = cx.new(|cx| TextField::new("Search words", cx));
                        this.library_dialog(target, LibraryAction::NewSmart(pane.api.clone(), words), window, cx);
                    } else {
                        this.choose_collection(target, Vec::new(), window, cx);
                    }
                }));
            page = page
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .mb(px(8.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(new),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(12.))
                        .mb(px(20.))
                        .children(items.iter().map(|card| self.library_card(target, card, card_width, cx))),
                );
        }
        page.into_any_element()
    }

    fn library_card(&self, target: PaneTarget, card: &Card, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(pane) = self.pane_by_id(target.0) else {
            return div().into_any_element();
        };
        let api = pane.api.clone();
        let saved = card.saved.clone();
        let cover = div()
            .size(px(66.))
            .flex_none()
            .flex()
            .flex_wrap()
            .gap(px(2.))
            .rounded(px(4.))
            .overflow_hidden()
            .children((0..4).map(|i| {
                let cell = div().size(px(32.)).flex().items_center().justify_center().bg(c(SURFACE_SECONDARY));
                let Some((file, _)) = card.cover.get(i) else { return cell };
                match self.thumbnail(&api, file) {
                    Some(image) => cell.child(img(image).size_full().object_fit(ObjectFit::Cover)),
                    None => cell.child(icon(self.glyph_style(&api, file).glyph, 16., c(TEXT_SECONDARY))),
                }
            }));
        let id = saved.id().to_owned();
        let count = card.count;
        let open = div()
            .id(gpui::SharedString::from(format!("open-{id}")))
            .flex_1()
            .min_w_0()
            .flex()
            .gap(px(12.))
            .items_center()
            .cursor_pointer()
            .child(cover)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(saved.name().to_owned()))
                    .child(
                        div()
                            .text_xs_tw()
                            .text_color(c(TEXT_SECONDARY))
                            .child(format!("{count} item{}", if count == 1 { "" } else { "s" })),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_page(target, api.clone(), Page::Saved(saved.clone()), cx)));
        let (saved, api) = (card.saved.clone(), pane.api.clone());
        let rename = Button::new(gpui::SharedString::from(format!("rename-{id}")))
            .icon("pencil")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.library_dialog(target, LibraryAction::Rename(api.clone(), saved.clone()), window, cx)
            }));
        let (saved, api) = (card.saved.clone(), pane.api.clone());
        let delete = Button::new(gpui::SharedString::from(format!("delete-{id}")))
            .icon("trash-2")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .on_click(cx.listener(move |this, _, _, cx| {
                let (saved, api) = (saved.clone(), api.clone());
                this.ask(
                    Confirm::new(
                        format!("Delete {}?", saved.name()),
                        "The files will stay in their folders.",
                        "Delete",
                        move |this, cx| this.change_saved(api, saved, None, cx),
                    ),
                    cx,
                );
            }));
        div()
            .w(px(width))
            .flex()
            .items_center()
            .p(px(12.))
            .rounded(px(4.))
            .border_1()
            .border_color(c(BORDER_PRIMARY))
            .hover(|style| style.bg(c(SURFACE_SECONDARY)))
            .child(open)
            .child(rename)
            .child(delete)
            .into_any_element()
    }
}
