//! The row under the toolbar while Google Drive is searched: where it looks
//! and what it keeps, as chips that open their choices. A chip that narrows
//! the search has × to take it off. The web app has no such row.

use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};

use super::TextScale;
use crate::components::{Button, ButtonSize, ButtonVariant, MenuItem};
use crate::pane::{More, Search};
use crate::theme::*;
use crate::workspace::drive_search::{choices, chips, FilterMenu};
use crate::workspace::operations::PaneTarget;
use crate::workspace::place_menu::Place;
use crate::workspace::Workspace;

fn ids(menu: FilterMenu) -> (&'static str, &'static str) {
    match menu {
        FilterMenu::Scope => ("search-filter-scope", "search-filter-scope-clear"),
        FilterMenu::Within => ("search-filter-within", "search-filter-within-clear"),
        FilterMenu::Kind => ("search-filter-kind", "search-filter-kind-clear"),
        FilterMenu::Modified => ("search-filter-modified", "search-filter-modified-clear"),
        FilterMenu::Owner => ("search-filter-owner", "search-filter-owner-clear"),
    }
}

impl Workspace {
    pub(crate) fn render_search_filters(&self, target: PaneTarget, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.pane_by_id(target.0)?;
        if self.trash_open || !pane.api.capabilities().filters || !pane.is_searching() {
            return None;
        }
        let folder = pane.api.searches_folder(&pane.path);
        let mut row = div()
            .id(("search-filters", target.0))
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .py(px(4.))
            .border_b_1()
            .border_color(c(BORDER_SECONDARY))
            .bg(self.chrome_background());
        for chip in chips(pane.filters, folder) {
            let (id, clear) = ids(chip.menu);
            let menu = chip.menu;
            let narrows = chip.cleared.is_some();
            let button = Button::new(id).label(chip.label).size(ButtonSize::Sm).variant(if narrows { ButtonVariant::Secondary } else { ButtonVariant::Ghost });
            let button = match chip.choices {
                true => button.icon("chevron-down").on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.active_pane = target;
                    this.open_place_menu(Place::SearchFilter { pane: target, menu }, event.position(), cx);
                })),
                false => button,
            };
            let mut group = div().flex().flex_none().items_center().child(button);
            if let Some(cleared) = chip.cleared {
                group = group.child(
                    Button::new(clear)
                        .icon("x")
                        .size(ButtonSize::Icon)
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(move |this, _, _, cx| this.choose_filters(target, cleared, cx))),
                );
            }
            row = row.child(group);
        }
        if let More::Failed { error, .. } = &pane.more {
            row = row.child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_xs_tw()
                    .text_color(c(TEXT_SECONDARY))
                    .child(format!("More results did not load: {error}"))
                    .child(self.retry_button("search-more-retry", target, cx)),
            );
        }
        Some(row.into_any_element())
    }

    /// Where the results of a Google Drive search that failed would be: Retry,
    /// or Sign in with Google once Google stopped accepting the account.
    pub(crate) fn search_action(&self, target: PaneTarget, cx: &mut Context<Self>) -> Option<Button> {
        let pane = self.pane_by_id(target.0)?;
        if !pane.api.capabilities().filters {
            return None;
        }
        match &pane.search {
            Search::Failed(_) => Some(self.retry_button("search-retry", target, cx)),
            Search::SignedOut(reason) => {
                let reason = reason.clone();
                Some(
                    Button::new("search-sign-in")
                        .label("Sign in with Google")
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_google_sign_in(Some(reason.clone()), cx))),
                )
            }
            Search::Off | Search::Loading | Search::Done => None,
        }
    }

    fn retry_button(&self, id: &'static str, target: PaneTarget, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .label("Retry")
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(move |this, _, _, cx| this.retry_search(target, cx)))
    }

    /// A filter's menu: its choices, the current one checked.
    pub(crate) fn search_filter_items(&self, target: PaneTarget, menu: FilterMenu, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let Some(pane) = self.pane_by_id(target.0) else { return Vec::new() };
        choices(menu, pane.filters, pane.api.searches_folder(&pane.path))
            .into_iter()
            .enumerate()
            .map(|(index, (label, filters, checked))| {
                let item = MenuItem::action((ids(menu).0, index), label).on_select(cx.listener(move |this, _, _, cx| {
                    this.place_menu = None;
                    this.choose_filters(target, filters, cx);
                }));
                if checked { item.icon("check") } else { item }
            })
            .collect()
    }
}
