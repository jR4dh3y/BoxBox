//! `lib/components/StatusBar.svelte`.

use gpui::{div, prelude::*, px, Context};

use super::TextScale;
use crate::components::{Button, ButtonSize, ButtonVariant, ViewSwitch};
use crate::format::file_size;
use crate::pane::ViewMode;
use crate::theme::*;
use crate::workspace::operations::PaneTarget;
use crate::workspace::place_menu::Place;
use crate::workspace::Workspace;

impl Workspace {
    pub(crate) fn render_status_bar(&self, target: PaneTarget, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.pane_by_id(target.0).unwrap_or_else(|| self.pane());
        let item_count = if let crate::workspace::pages::PageData::Library(cards) = &pane.page_data {
            cards.smart_folders.len()+cards.collections.len()
        } else if let crate::workspace::pages::PageData::Gallery(data) = &pane.page_data {
            data.total()
        } else if pane.is_at_root() {
            self.storage().map_or(0, |drives| drives.len())
        } else {
            pane.items.len()
        };
        let selected = pane.selected.len();
        let text = if selected > 0 {
            let bytes = pane.selected_bytes();
            let size = if bytes > 0 {
                format!(" · {}", file_size(bytes))
            } else {
                String::new()
            };
            format!("{selected} of {item_count} selected{size}")
        } else {
            format!(
                "{item_count} item{}",
                if item_count == 1 { "" } else { "s" }
            )
        };
        let text = match &pane.page_data {
            crate::workspace::pages::PageData::Saved { missing } if *missing > 0 => format!("{text}, {missing} unavailable"),
            _ if pane.is_searching() && selected == 0 => format!("{item_count} result{}", if item_count==1 {""} else {"s"}),
            _ => text,
        };
        // A running operation's label takes the place of the counts, as file managers do.
        let text = self.operation_status.message().map(str::to_owned).unwrap_or(text);
        let mode = pane.current_view_mode();
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(c(BORDER_SECONDARY))
            .bg(self.chrome_background())
            .px(px(12.))
            .py(px(4.))
            .text_xs_tw()
            .text_color(c(TEXT_SECONDARY))
            .child(text)
            .when(pane.is_searching() && !pane.found.indexing.is_empty(), |bar| bar.child(format!("Still indexing {}",pane.found.indexing.iter().map(|path|path.rsplit('/').next().unwrap_or(path)).collect::<Vec<_>>().join(", "))))
            .when(!matches!(pane.page, Some(crate::pane::Page::Gallery | crate::pane::Page::Library)) && !pane.is_searching(), |bar| bar.child(div().flex().flex_none().items_center().gap(px(4.)).when(!pane.is_at_root() && mode == ViewMode::Grid, |controls| {
                controls.child(Button::new("grid-sort").label("Sort by").icon("chevron-down")
                    .size(ButtonSize::Sm).variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.active_pane = target;
                        this.open_place_menu(Place::Sort(target), event.position(), cx);
                    })))
            }).child(ViewSwitch::new("view", mode, {
                let view = cx.entity().downgrade();
                move |mode, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.choose_view_mode(target, mode, cx);
                        cx.notify();
                    });
                }
            }))))
    }
}
