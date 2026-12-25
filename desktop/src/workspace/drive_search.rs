//! Google Drive's own search in a pane: the first page whenever the text or
//! a filter changes, the next page as the list shows its last rows, and a
//! spinner only once a search has taken a moment. An older search stops
//! asking Google, and its answers are dropped. Every request goes to
//! Google, none to a BoxBox server.

use gpui::Context;

use crate::api::drive::search::{Filters, Kind, Modified, Owner, Scope, Within};
use crate::pane::{ArrangedPage, Search, AHEAD, SPINNER_DELAY};

use super::{PaneTarget, Workspace};

/// One filter under the search box, each with its own menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterMenu {
    Scope,
    Within,
    Kind,
    Modified,
    Owner,
}

/// A filter as its chip shows it.
pub(crate) struct Chip {
    pub menu: FilterMenu,
    pub label: &'static str,
    /// The filters once × takes this one off; none while it narrows nothing.
    pub cleared: Option<Filters>,
    /// Whether there is anything else to choose.
    pub choices: bool,
}

/// The chips for `filters`; `folder` says whether the search can keep to
/// the folder it started in.
pub(crate) fn chips(filters: Filters, folder: bool) -> [Chip; 5] {
    let cleared = |narrows: bool, cleared: Filters| narrows.then_some(cleared);
    let defaults = Filters::default();
    [
        Chip { menu: FilterMenu::Scope, label: filters.scope.label(), cleared: cleared(filters.scope != defaults.scope, Filters { scope: defaults.scope, ..filters }), choices: folder },
        Chip { menu: FilterMenu::Within, label: filters.within.label(), cleared: cleared(filters.within != defaults.within, Filters { within: defaults.within, ..filters }), choices: true },
        Chip { menu: FilterMenu::Kind, label: filters.kind.map_or("Any type", Kind::label), cleared: cleared(filters.kind.is_some(), Filters { kind: None, ..filters }), choices: true },
        Chip { menu: FilterMenu::Modified, label: filters.modified.map_or("Any time", Modified::chip), cleared: cleared(filters.modified.is_some(), Filters { modified: None, ..filters }), choices: true },
        Chip { menu: FilterMenu::Owner, label: filters.owner.label(), cleared: cleared(filters.owner != defaults.owner, Filters { owner: defaults.owner, ..filters }), choices: true },
    ]
}

/// A filter menu's rows: each choice's words, the filters it makes, and
/// whether it is the one chosen.
pub(crate) fn choices(menu: FilterMenu, filters: Filters, folder: bool) -> Vec<(&'static str, Filters, bool)> {
    match menu {
        FilterMenu::Scope => Scope::OPTIONS
            .into_iter()
            .filter(|scope| folder || *scope == Scope::Everywhere)
            .map(|scope| (scope.label(), Filters { scope, ..filters }, filters.scope == scope))
            .collect(),
        FilterMenu::Within => Within::OPTIONS.into_iter().map(|within| (within.label(), Filters { within, ..filters }, filters.within == within)).collect(),
        FilterMenu::Kind => std::iter::once(None)
            .chain(Kind::OPTIONS.map(Some))
            .map(|kind| (kind.map_or("Any type", Kind::label), Filters { kind, ..filters }, filters.kind == kind))
            .collect(),
        FilterMenu::Modified => std::iter::once(None)
            .chain(Modified::OPTIONS.map(Some))
            .map(|modified| (modified.map_or("Any time", Modified::label), Filters { modified, ..filters }, filters.modified == modified))
            .collect(),
        FilterMenu::Owner => Owner::OPTIONS.into_iter().map(|owner| (owner.label(), Filters { owner, ..filters }, filters.owner == owner)).collect(),
    }
}

impl Workspace {
    /// Sends the first page of a pane's Drive search.
    pub(crate) fn run_drive_search(&mut self, pane_id: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_mut_by_id(pane_id) else { return };
        let Some((generation, text, run)) = pane.begin_search() else { return };
        let (api, path, filters, now, view) = (pane.api.clone(), pane.path.clone(), pane.filters, pane.searched_at, pane.search_view());
        let journey = crate::profile::journey("search: complete", || text.clone());
        self.draw_after_spinner_delay(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.search_page(&path, &text, &filters, now, None, &run).map(|results| ArrangedPage::new(results, view)) })
                .await;
            this.update(cx, |this, cx| {
                let Some(changed) = this.pane_mut_by_id(pane_id).and_then(|pane| pane.finish_first_page(generation, result, view)) else { return };
                if changed {
                    this.resort(PaneTarget(pane_id), cx);
                }
                crate::profile::ready(journey);
                this.fill_results(pane_id, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Asks for the next page once the rows before `shown` are on screen and
    /// the end of the results is near, as rows ask for their thumbnails.
    pub(crate) fn request_more_results(&mut self, target: PaneTarget, shown: usize, cx: &mut Context<Self>) {
        if self.pane_by_id(target.0).is_some_and(|pane| shown + AHEAD >= pane.items.len()) {
            self.send_more(target, cx);
        }
    }

    fn send_more(&mut self, target: PaneTarget, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_mut_by_id(target.0) else { return };
        let Some((generation, next, run)) = pane.begin_more() else { return };
        let text = crate::search::active_query(&pane.search_input).unwrap_or_default().to_string();
        let (api, path, filters, now, view) = (pane.api.clone(), pane.path.clone(), pane.filters, pane.searched_at, pane.search_view());
        self.draw_after_spinner_delay(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.search_page(&path, &text, &filters, now, Some(&next), &run).map(|results| ArrangedPage::new(results, view)) })
                .await;
            this.update(cx, |this, cx| {
                let Some(resort) = this.pane_mut_by_id(target.0).and_then(|pane| pane.finish_more(generation, result, view)) else { return };
                if resort {
                    this.resort(target, cx);
                }
                this.fill_results(target.0, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A page whose results are all hidden leaves no rows to reach the end
    /// of, so the next page is asked for at once, while the pane lets it.
    fn fill_results(&mut self, pane_id: usize, cx: &mut Context<Self>) {
        if self.pane_by_id(pane_id).is_some_and(|pane| pane.items.is_empty()) {
            self.send_more(PaneTarget(pane_id), cx);
        }
    }

    /// Asks for the next page once the search stopped asking on its own.
    pub(crate) fn load_more_results(&mut self, target: PaneTarget, cx: &mut Context<Self>) {
        if self.pane_mut_by_id(target.0).is_some_and(|pane| pane.resume_more()) {
            self.send_more(target, cx);
        }
        cx.notify();
    }

    /// Draws again once a search has run long enough to show its spinner.
    fn draw_after_spinner_delay(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SPINNER_DELAY).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    /// Searches again at once with `filters`.
    pub(crate) fn choose_filters(&mut self, target: PaneTarget, filters: Filters, cx: &mut Context<Self>) {
        if self.pane_mut_by_id(target.0).is_some_and(|pane| pane.set_filters(filters)) {
            self.run_search(target.0, cx);
        }
        cx.notify();
    }

    /// Asks again for what failed: the search, or its next page.
    pub(crate) fn retry_search(&mut self, target: PaneTarget, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_mut_by_id(target.0) else { return };
        if pane.retry_more() {
            self.send_more(target, cx);
        } else if matches!(pane.search, Search::Failed(_)) {
            self.run_search(target.0, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_says_what_it_keeps_and_a_narrowing_one_comes_off() {
        let plain = chips(Filters::default(), true);
        assert_eq!(plain.iter().map(|chip| chip.label).collect::<Vec<_>>(), ["All of Google Drive", "Names and contents", "Any type", "Any time", "Any owner"]);
        assert!(plain.iter().all(|chip| chip.cleared.is_none()), "nothing to take off");
        let narrow = Filters { scope: Scope::ThisFolder, within: Within::Names, kind: Some(Kind::Pdfs), modified: Some(Modified::Week), owner: Owner::Me };
        let chips = chips(narrow, true);
        assert_eq!(chips.iter().map(|chip| chip.label).collect::<Vec<_>>(), ["This folder only (not subfolders)", "Names only", "PDFs", "Modified in the last 7 days", "Owned by me"]);
        assert_eq!(chips[2].cleared, Some(Filters { kind: None, ..narrow }), "× takes off its own filter only");
        assert_eq!(chips[0].cleared, Some(Filters { scope: Scope::Everywhere, ..narrow }));
    }

    #[test]
    fn a_menu_checks_the_current_choice_and_offers_a_folder_only_inside_one() {
        let filters = Filters { kind: Some(Kind::Images), ..Filters::default() };
        let kinds = choices(FilterMenu::Kind, filters, true);
        assert_eq!(kinds.len(), 9);
        assert_eq!(kinds.iter().filter(|(_, _, checked)| *checked).map(|(label, _, _)| *label).collect::<Vec<_>>(), ["Images"]);
        assert_eq!(kinds[0], ("Any type", Filters::default(), false));
        let scopes = |folder| choices(FilterMenu::Scope, Filters::default(), folder).into_iter().map(|(label, _, _)| label).collect::<Vec<_>>();
        assert_eq!(scopes(true), ["All of Google Drive", "This folder only (not subfolders)"]);
        assert_eq!(scopes(false), ["All of Google Drive"]);
        assert!(!chips(Filters::default(), false)[0].choices);
        assert_eq!(choices(FilterMenu::Modified, Filters::default(), true)[0], ("Any time", Filters::default(), true));
    }
}
