//! One tab's browse state: location, history, listing, sort, view and selection.
//! Mirrors `lib/browse/location.svelte.ts` and `selection.svelte.ts`.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Modifiers, Pixels, Point, UniformListScrollHandle};

use crate::api::drive::search::{Filters, Results, Scope};
use crate::api::{Api, DriveStats, FileInfo, MountPoint};
use crate::google::Refused;
use crate::search;
use crate::sort::{sort_files, Sort};

/// How long a provider's own search runs before it shows that it is
/// running, so a quick answer does not flash a spinner.
pub const SPINNER_DELAY: Duration = Duration::from_millis(150);

use crate::workspace::library::Saved;
use crate::workspace::pages::{PageData, GalleryView};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Gallery,
    Library,
    Saved(Saved),
}

impl Page {
    pub fn title(&self) -> String {
        match self {
            Self::Gallery => "Gallery",
            Self::Library => "Library",
            Self::Saved(saved) => saved.name(),
        }.to_string()
    }
}

/// A folder in a pane's history, on the provider that holds it: a tab moves
/// between this computer and paired servers.
#[derive(Clone)]
pub struct Place {
    pub(crate) page: Option<Page>,
    pub api: Arc<Api>,
    pub path: String,
    /// How the folder looked when the pane left it; not part of what the place is.
    pub view: ViewMemo,
}

/// A folder's selection, cursor and scroll position, kept in history so Back and
/// Forward return to them, as other file managers do.
#[derive(Clone, Default, Debug)]
pub struct ViewMemo {
    selected: HashSet<String>,
    active: Option<String>,
    list_offset: Point<Pixels>,
    grid_offset: Point<Pixels>,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.api, &other.api) && self.path == other.path && self.page == other.page
    }
}

/// What `Pane::navigate_to` did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Moved {
    /// The place was already open.
    No,
    Within,
    /// To another provider, whose drives the pane must load.
    Across,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// Ranked search results keep the provider's order.
    pub sort: Option<Sort>,
    pub show_hidden_files: bool,
}

/// Drops hidden entries unless shown, then sorts unless the entries are ranked.
/// Runs off the UI thread.
pub fn arrange(items: Vec<FileInfo>, view: View) -> Vec<FileInfo> {
    let mut items: Vec<FileInfo> =
        items.into_iter().filter(|item| view.show_hidden_files || !item.is_hidden()).collect();
    if let Some(sort) = view.sort {
        sort_files(&mut items, sort);
    }
    items
}

pub struct SortJob {
    folder: Arc<Vec<FileInfo>>,
    folder_sort: Sort,
    search: Option<(Arc<Vec<FileInfo>>, Sort)>,
}

impl SortJob {
    /// Sorted copies of both lists.
    pub fn run(&self) -> (Vec<FileInfo>, Option<Vec<FileInfo>>) {
        let sorted = |items: &Vec<FileInfo>, sort| {
            let mut items = items.clone();
            sort_files(&mut items, sort);
            items
        };
        (
            sorted(&self.folder, self.folder_sort),
            self.search.as_ref().map(|(items, sort)| sorted(items, *sort)),
        )
    }
}

/// How a keyboard move treats the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Select only the item moved to.
    Select,
    /// Shift: select from the anchor to it.
    Extend,
    /// Ctrl: move the cursor and keep the selection.
    Focus,
}

#[derive(Clone)]
pub enum Load<T> {
    Loading,
    Loaded(T),
    Failed(String),
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ViewMode {
    List,
    Grid,
}

impl ViewMode {
    pub const OPTIONS: [(Self, &'static str); 2] = [(Self::List, "List"), (Self::Grid, "Grid")];
}

pub enum Listing {
    /// The root shows drives, which the workspace loads; no directory request.
    Root,
    Loading,
    Loaded,
    Failed(String),
}

/// Whether `Pane::items` hold the folder or the results of a name search below it.
pub enum Search {
    Off,
    Loading,
    Done,
    Failed(String),
    /// The provider stopped accepting this computer's sign-in; the reason
    /// says to sign in again.
    SignedOut(String),
}

/// How far the results of a provider's own search go, a page at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum More {
    /// Every result is in, or the search does not page.
    None,
    /// The provider has more after `next`, asked for when the list shows its end.
    Ready { next: String },
    /// The provider has more after `next`, but BoxBox stopped asking for
    /// pages on its own; the person asks. `hidden` says whether the search
    /// kept results out of sight in hidden folders.
    Paused { next: String, hidden: bool },
    Loading { next: String, since: Instant },
    Failed { next: String, error: String },
}

impl More {
    /// What the list says beside Load more results once it is `Paused`.
    pub fn paused_note(&self) -> Option<&'static str> {
        match self {
            Self::Paused { hidden: true, .. } => Some("Some results are in hidden folders. Show hidden files to see them, or load more."),
            Self::Paused { hidden: false, .. } => Some("Google Drive has more results."),
            Self::None | Self::Ready { .. } | Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }
}

/// How many rows before the end of the results the next page is asked for.
pub(crate) const AHEAD: usize = 20;
/// Pages in a row a provider's own search asks for while the end of the
/// results stays in view, before the person is asked.
pub(crate) const AUTO_PAGES: usize = 3;

/// A page of a provider's own search as the pane takes it, `arrange`d off
/// the UI thread: the results to show, how many hidden files kept out of
/// sight, and where the next page starts.
pub struct ArrangedPage {
    pub items: Vec<FileInfo>,
    pub hidden: usize,
    pub next: Option<String>,
}

impl ArrangedPage {
    pub fn new(results: Results, view: View) -> Self {
        let found = results.items.len();
        let items = arrange(results.items, view);
        Self { hidden: found - items.len(), items, next: results.next }
    }
}

pub struct Pane {
    pub(crate) page: Option<Page>,
    pub(crate) page_data: PageData,
    pub(crate) gallery: GalleryView,
    pub id: usize,
    /// Virtual path; "" is the Overview.
    pub path: String,
    /// Provider identity and operations for this pane; another pane may use another provider.
    pub(crate) api: std::sync::Arc<Api>,
    pub(crate) roots: Load<Vec<MountPoint>>,
    pub(crate) drives: Load<Vec<DriveStats>>,
    back: Vec<Place>,
    forward: Vec<Place>,
    pub listing: Listing,
    /// Whether the open folder takes new entries, renames and deletions.
    pub writable: bool,
    /// Where the open folder is on this computer, for a local provider.
    pub real_path: Option<std::path::PathBuf>,
    /// Visible entries in display order (hidden files removed, then sorted): the folder, or the
    /// search results while a search is on. Shared, so sorting can run on a
    /// background thread without copying on the UI thread.
    pub items: Arc<Vec<FileInfo>>,
    pub search_input: String,
    pub search: Search,
    /// Results stay in the search's own order, best match first, until a column is
    /// clicked; then they sort like a folder.
    search_sort: Option<Sort>,
    /// The search in flight, which stopping ends: a walk, or a provider's
    /// own search and the pages it has still to send.
    search_run: Option<Arc<search::Run>>,
    /// The folder's entries while `items` hold search results.
    folder_items: Arc<Vec<FileInfo>>,
    /// Why each search result matched, and how far the answer reaches.
    pub(crate) media_scroll: gpui::ScrollHandle,
    pub(crate) results: Option<crate::catalog::results::Results>,
    pub found: Arc<crate::catalog::search::Found>,
    pub sort: Sort,
    pub view_mode: ViewMode,
    pub show_hidden_files: bool,
    pub drive_view_mode: ViewMode,
    pub selected: HashSet<String>,
    anchor: Option<usize>,
    pub active: Option<usize>,
    /// Bumped per request, so a late response for an old folder is ignored.
    pub generation: u64,
    /// A folder listing was asked for and has not arrived.
    pub busy: bool,
    /// The provider's drive list was asked for and has not arrived.
    pub drives_busy: bool,
    /// Bumped per input change and request, so a late search response is ignored.
    pub search_generation: u64,
    /// A provider's own search filters, kept until the pane opens another folder.
    pub(crate) filters: Filters,
    pub more: More,
    /// Pages in a row that left the end of the results in view, whose next
    /// page was asked for without the person scrolling to it.
    pulled: usize,
    /// Whether this search kept any result out of sight in a hidden folder.
    hid_results: bool,
    /// When the search on its way was asked for.
    search_since: Instant,
    /// The moment a provider's own search counts dates back from, the same
    /// for each of its pages.
    pub(crate) searched_at: chrono::DateTime<chrono::Local>,
    pub list_scroll: UniformListScrollHandle,
    pub grid_scroll: UniformListScrollHandle,
    /// A history entry's view, put back when its listing arrives.
    restore: Option<ViewMemo>,
    /// The share links of the provider they were read from, for the share
    /// columns, and the read that brought them.
    shares: Option<(std::sync::Arc<Api>, u64, std::sync::Arc<crate::share_status::ShareStatuses>)>,
}

impl Pane {
    #[cfg(test)]
    pub fn new(
        id: usize,
        path: String,
        show_hidden_files: bool,
        sort: Sort,
        view_mode: ViewMode,
    ) -> Self {
        Self::with_api(
            id,
            path,
            std::sync::Arc::new(Api::local().expect("local API initialization failed")),
            show_hidden_files,
            sort,
            view_mode,
        )
    }

    pub(crate) fn with_api(
        id: usize,
        path: String,
        api: std::sync::Arc<Api>,
        show_hidden_files: bool,
        sort: Sort,
        view_mode: ViewMode,
    ) -> Self {
        Self {
            id,
            page: None,
            page_data: PageData::None,
            gallery: GalleryView::default(),
            listing: if path.is_empty() {
                Listing::Root
            } else {
                Listing::Loading
            },
            path,
            api,
            writable: true,
            real_path: None,
            roots: Load::Loading,
            drives: Load::Loading,
            back: Vec::new(),
            forward: Vec::new(),
            items: Arc::default(),
            search_input: String::new(),
            search: Search::Off,
            search_sort: None,
            search_run: None,
            folder_items: Arc::default(),
            media_scroll: gpui::ScrollHandle::new(),
            results: None,
            found: Arc::default(),
            sort,
            view_mode,
            show_hidden_files,
            drive_view_mode: ViewMode::Grid,
            selected: HashSet::new(),
            anchor: None,
            active: None,
            generation: 0,
            busy: false,
            drives_busy: false,
            search_generation: 0,
            filters: Filters::default(),
            more: More::None,
            pulled: 0,
            hid_results: false,
            search_since: Instant::now(),
            searched_at: chrono::Local::now(),
            list_scroll: UniformListScrollHandle::new(),
            grid_scroll: UniformListScrollHandle::new(),
            restore: None,
            shares: None,
        }
    }

    /// A new pane at this one's place, as a new tab opens: the same folder,
    /// listing, drives and view, shown at once while the caller reads them again
    /// behind it. History, selection and search stay with this pane.
    pub(crate) fn duplicate(&self, id: usize) -> Self {
        let mut pane = Self::with_api(id, self.path.clone(), self.api.clone(), self.show_hidden_files, self.sort, self.view_mode);
        pane.drive_view_mode = self.drive_view_mode;
        pane.roots = self.roots.clone();
        pane.drives = self.drives.clone();
        pane.writable = self.writable;
        pane.real_path = self.real_path.clone();
        // While searching, `items` are the results; the copy shows the folder from
        // its top. Otherwise it keeps this pane's scroll, so the screen holds still.
        pane.items = if self.is_searching() { self.folder_items.clone() } else { self.items.clone() };
        if !self.is_searching() {
            let memo = self.view_memo();
            pane.set_scroll(memo.list_offset, memo.grid_offset);
        }
        pane.listing = match self.listing {
            Listing::Root => Listing::Root,
            Listing::Loaded => Listing::Loaded,
            // Not shown yet, or failed: the copy reads it like any folder.
            Listing::Loading | Listing::Failed(_) => Listing::Loading,
        };
        pane
    }

    pub fn is_at_root(&self) -> bool {
        self.path.is_empty() && self.page.is_none()
    }

    /// An item's share links, when they were read from the pane's own provider.
    pub fn share_status(&self, path: &str) -> Option<&crate::share_status::ShareStatus> {
        let (api, _, statuses) = self.shares.as_ref()?;
        if !std::sync::Arc::ptr_eq(api, &self.api) {
            return None;
        }
        statuses.get(path)
    }

    /// Keeps `read`'s links unless a later read of the same provider already
    /// arrived, so a slow old read cannot bring back a revoked link.
    pub(crate) fn set_shares(&mut self, api: std::sync::Arc<Api>, read: u64, statuses: std::sync::Arc<crate::share_status::ShareStatuses>) -> bool {
        if self.shares.as_ref().is_some_and(|(known, newest, _)| std::sync::Arc::ptr_eq(known, &api) && *newest > read) {
            return false;
        }
        self.shares = Some((api, read, statuses));
        true
    }

    /// Whether this pane is still on `api` and showing `read`'s share snapshot.
    pub(crate) fn has_shares_read(&self, api: &std::sync::Arc<Api>, read: u64) -> bool {
        self.shares
            .as_ref()
            .is_some_and(|(known, newest, _)| std::sync::Arc::ptr_eq(&self.api, api) && std::sync::Arc::ptr_eq(known, api) && *newest == read)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Returns false when `path` is already open.
    #[cfg(test)]
    pub fn navigate(&mut self, path: String) -> bool {
        self.navigate_to(self.api.clone(), path) != Moved::No
    }

    pub fn place(&self) -> Place {
        Place { page: self.page.clone(), api: self.api.clone(), path: self.path.clone(), view: ViewMemo::default() }
    }

    fn view_memo(&self) -> ViewMemo {
        let offset = |handle: &UniformListScrollHandle| handle.0.borrow().base_handle.offset();
        ViewMemo {
            selected: self.selected.clone(),
            active: self.active.and_then(|index| self.items.get(index)).map(|item| item.path.clone()),
            list_offset: offset(&self.list_scroll),
            grid_offset: offset(&self.grid_scroll),
        }
    }

    /// Puts back a folder's selection, cursor and scroll position once its
    /// entries are in; an entry gone since is left out.
    fn restore_view(&mut self, memo: ViewMemo) {
        self.selected = memo.selected.into_iter().filter(|path| self.index_of(path).is_some()).collect();
        self.active = memo.active.and_then(|path| self.index_of(&path));
        self.anchor = self.active;
        self.set_scroll(memo.list_offset, memo.grid_offset);
    }

    fn set_scroll(&self, list: Point<Pixels>, grid: Point<Pixels>) {
        self.list_scroll.0.borrow().base_handle.set_offset(list);
        self.grid_scroll.0.borrow().base_handle.set_offset(grid);
    }

    /// Opens `path` on `api`, which may be another provider than the current one.
    pub fn navigate_to(&mut self, api: Arc<Api>, path: String) -> Moved {
        self.go(Place { page: None, api, path, view: ViewMemo::default() })
    }

    pub(crate) fn open_page(&mut self, api: Arc<Api>, page: Page) -> Moved {
        self.go(Place { page: Some(page), api, path: String::new(), view: ViewMemo::default() })
    }

    fn go(&mut self, place: Place) -> Moved {
        if place == self.place() {
            return Moved::No;
        }
        let previous = self.enter(place);
        self.back.push(previous);
        self.forward.clear();
        self.moved_from(&self.back.last().expect("just pushed").api.clone())
    }

    /// Makes `place` current and returns the place it replaces.
    fn enter(&mut self, place: Place) -> Place {
        let view = self.view_memo();
        let previous = Place { page: std::mem::replace(&mut self.page, place.page), api: std::mem::replace(&mut self.api, place.api), path: std::mem::replace(&mut self.path, place.path), view };
        self.page_data = PageData::None;
        if !Arc::ptr_eq(&self.api, &previous.api) {
            self.gallery = GalleryView::default();
        }
        self.reset();
        self.writable = self.page.is_none();
        // A folder opens at its top; `travel` puts one from history back.
        self.set_scroll(Point::default(), Point::default());
        self.restore = None;
        previous
    }

    fn moved_from(&mut self, previous: &Arc<Api>) -> Moved {
        if Arc::ptr_eq(previous, &self.api) {
            return Moved::Within;
        }
        self.roots = Load::Loading;
        self.drives = Load::Loading;
        Moved::Across
    }

    /// Places Back would go to, nearest first, and the same for Forward.
    pub fn history(&self) -> (Vec<Place>, Vec<Place>) {
        (self.back.iter().rev().cloned().collect(), self.forward.iter().rev().cloned().collect())
    }

    /// Drops `missing` places from both histories, then moves `steps` places back or
    /// forward.
    pub fn travel(&mut self, back: bool, steps: usize, missing: &[Place]) -> Moved {
        self.back.retain(|place| !missing.contains(place));
        self.forward.retain(|place| !missing.contains(place));
        let from = if back { &mut self.back } else { &mut self.forward };
        if steps == 0 || from.len() < steps {
            return Moved::No;
        }
        let mut skipped = Vec::with_capacity(steps);
        for _ in 1..steps {
            skipped.push(from.pop().expect("checked above"));
        }
        let mut destination = from.pop().expect("checked above");
        let view = std::mem::take(&mut destination.view);
        let previous = self.enter(destination);
        // Where it was, once its entries load: an empty list cannot hold a scroll position.
        self.restore = Some(view);
        let to = if back { &mut self.forward } else { &mut self.back };
        to.push(previous.clone());
        to.extend(skipped);
        self.moved_from(&previous.api)
    }

    /// Drops the places `gone` picks from both histories, as for a provider
    /// that was disconnected.
    pub fn forget_places(&mut self, gone: impl Fn(&Place) -> bool) {
        self.back.retain(|place| !gone(place));
        self.forward.retain(|place| !gone(place));
    }

    /// Shows the Overview in place of the folder the pane started on, keeping no
    /// history: for a remembered start folder that is gone.
    pub fn start_on_overview(&mut self) {
        self.path.clear();
        self.page = None;
        self.page_data = PageData::None;
        self.reset();
    }

    fn reset(&mut self) {
        self.found = Arc::default();
        self.results = None;
        self.media_scroll.set_offset(Point::default());
        self.items = Arc::default();
        self.folder_items = Arc::default();
        self.search_input.clear();
        self.search = Search::Off;
        self.search_sort = None;
        self.filters = Filters::default();
        // A search still in flight is for the old folder.
        self.invalidate_search();
        self.clear_selection();
        self.listing = if self.is_at_root() {
            Listing::Root
        } else {
            Listing::Loading
        };
    }

    pub fn begin_load(&mut self) -> u64 {
        self.generation += 1;
        self.busy = !self.is_at_root();
        if !self.is_at_root() && self.items.is_empty() {
            self.listing = Listing::Loading;
        }
        self.generation
    }

    /// Takes entries `arrange`d off the UI thread. Returns whether the view changed while
    /// they were prepared, so the caller should sort again.
    pub fn finish_load(&mut self, result: anyhow::Result<Vec<FileInfo>>, view: View) -> bool {
        self.busy = false;
        match result {
            Ok(items) => {
                if self.is_searching() {
                    self.folder_items = Arc::new(items);
                } else {
                    self.replace_items(items);
                    if let Some(memo) = self.restore.take() {
                        self.restore_view(memo);
                    }
                }
                self.listing = Listing::Loaded;
                view != self.view()
            }
            Err(error) => {
                self.listing = Listing::Failed(format!("{error:#}"));
                false
            }
        }
    }

    /// Whether anything this pane asked for is still out: its listing, its
    /// drives, or a search.
    pub fn loading(&self) -> bool {
        self.busy || self.drives_busy || matches!(self.search, Search::Loading)
    }

    /// What `arrange` needs for a folder listing, read on the UI thread before work
    /// is sent off it.
    pub fn view(&self) -> View {
        View { sort: Some(self.sort), show_hidden_files: self.show_hidden_files }
    }

    /// The same for search results, which may keep the search's order.
    pub fn search_view(&self) -> View {
        View { sort: self.search_sort, ..self.view() }
    }

    /// The current entries and how to sort them, for `apply_sort`.
    pub fn sort_job(&self) -> SortJob {
        SortJob {
            folder: if self.is_searching() { self.folder_items.clone() } else { self.items.clone() },
            folder_sort: self.sort,
            search: self.search_sort.map(|sort| (self.items.clone(), sort)),
        }
    }

    pub fn display_sort(&self) -> Option<Sort> {
        if self.is_searching() { self.search_sort } else { Some(self.sort) }
    }

    /// Makes any search in flight stale and stops its walk.
    fn invalidate_search(&mut self) {
        self.search_generation += 1;
        self.more = More::None;
        if let Some(run) = self.search_run.take() {
            run.stop();
        }
    }

    /// A new batch of hits can supersede the search sort while the folder sort is still current.
    pub fn apply_sort(&mut self, job: &SortJob, folder: Vec<FileInfo>, search: Option<Vec<FileInfo>>) -> bool {
        let searching = self.is_searching();
        let folder_items = if searching { &self.folder_items } else { &self.items };
        let folder_current = job.folder_sort == self.sort && Arc::ptr_eq(&job.folder, folder_items);
        if folder_current {
            if searching {
                self.folder_items = Arc::new(folder);
            } else {
                self.replace_sorted_items(folder);
            }
        }
        if let Some((search, (items, sort))) = search.zip(job.search.as_ref()) {
            if self.search_sort == Some(*sort) && Arc::ptr_eq(items, &self.items) {
                self.replace_sorted_items(search);
                return true;
            }
        }
        folder_current
    }

    /// Swaps in new entries, keeping the selection, anchor and active row by path.
    fn replace_items(&mut self, items: Vec<FileInfo>) {
        self.replace_sorted_items(items);
        if !self.selected.is_empty() {
            let paths: HashSet<&str> = self.items.iter().map(|item| item.path.as_str()).collect();
            self.selected.retain(|path| paths.contains(path.as_str()));
        }
    }

    /// A reorder preserves the selected paths, but the cursor and range anchor are row indices.
    fn replace_sorted_items(&mut self, items: Vec<FileInfo>) {
        let path_at = |index: Option<usize>| -> Option<String> {
            index
                .and_then(|i| self.items.get(i))
                .map(|item| item.path.clone())
        };
        let (anchor, active) = (path_at(self.anchor), path_at(self.active));
        self.items = Arc::new(items);
        self.anchor = anchor.and_then(|path| self.index_of(&path));
        self.active = active.and_then(|path| self.index_of(&path));
    }

    /// Whether rows say which folder each item is in: search results and Recent,
    /// whose items come from many folders.
    pub fn shows_locations(&self) -> bool {
        self.page.is_some() || self.is_searching() || self.path == crate::local::RECENT
    }

    /// The muted words beside an item's name: where a search result is, then
    /// what tells it apart from others with its name in its folder. None when
    /// a row shows neither.
    pub fn item_note(&self, item: &FileInfo) -> Option<String> {
        let hint = self.api.twin(&item.path).map(|twin| twin.hint(item));
        if !self.shows_locations() {
            return hint;
        }
        let location = self.api.result_location(&self.path, &item.path);
        Some(match hint {
            Some(hint) if !location.is_empty() => format!("{location} · {hint}"),
            Some(hint) => hint,
            None => location,
        })
    }

    pub fn is_searching(&self) -> bool {
        !matches!(self.search, Search::Off)
    }

    /// Applies new field text. Returns whether a (debounced) request should follow.
    pub fn set_search_input(&mut self, input: String) -> bool {
        if input == self.search_input {
            return false;
        }
        self.search_input = input;
        // Whatever search was pending or running is for the old text.
        self.invalidate_search();
        if search::active_query(&self.search_input).is_some() {
            if !self.is_searching() {
                self.folder_items = std::mem::take(&mut self.items);
                self.clear_selection();
            }
            self.search = Search::Loading;
            self.search_since = Instant::now();
            true
        } else {
            self.end_search();
            false
        }
    }

    pub fn clear_search(&mut self) {
        self.search_input.clear();
        self.invalidate_search();
        self.end_search();
    }

    fn end_search(&mut self) {
        self.results = None;
        self.media_scroll.set_offset(Point::default());
        self.found = Arc::default();
        if self.is_searching() {
            self.search = Search::Off;
            self.search_sort = None;
            self.items = std::mem::take(&mut self.folder_items);
            self.clear_selection();
        }
    }

    /// The query, request generation and run for a search about to be sent.
    pub fn begin_search(&mut self) -> Option<(u64, String, Arc<search::Run>)> {
        let query = search::active_query(&self.search_input)?.to_string();
        self.invalidate_search();
        self.results = None;
        self.media_scroll.set_offset(Point::default());
        self.search = Search::Loading;
        self.search_since = Instant::now();
        self.searched_at = chrono::Local::now();
        let run = Arc::new(search::Run::default());
        self.search_run = Some(run.clone());
        Some((self.search_generation, query, run))
    }

    /// Shows the matches found so far while the search goes on. Returns whether the
    /// view changed while they were prepared, like `finish_search`.
    pub fn show_partial_search(&mut self, items: Vec<FileInfo>, view: View) -> bool {
        self.replace_items(items);
        view != self.search_view()
    }

    pub(crate) fn show_tab(&mut self, tab:crate::catalog::results::Tab) {
        let Some(results)=self.results.as_mut() else {return};
        results.tab=tab;
        self.items=results.groups[tab as usize].clone();
        self.clear_selection();
        self.set_scroll(Point::default(), Point::default());
    }

    /// Like `finish_search`, with why each result matched.
    pub fn finish_found(&mut self, result: anyhow::Result<(Vec<FileInfo>, crate::catalog::search::Found)>, view: View) -> bool {
        let (result, found) = match result {
            Ok((items, found)) => (Ok(items), found),
            Err(error) => (Err(error), crate::catalog::search::Found::default()),
        };
        self.found = Arc::new(found);
        self.finish_search(result, view)
    }

    /// Like `finish_load`, for search results.
    pub fn finish_search(&mut self, result: anyhow::Result<Vec<FileInfo>>, view: View) -> bool {
        self.search_run = None;
        match result {
            Ok(items) => {
                self.replace_items(items);
                self.search = Search::Done;
                view != self.search_view()
            }
            Err(error) => {
                self.items = Arc::default();
                self.clear_selection();
                self.search = Search::Failed(format!("{error:#}"));
                false
            }
        }
    }

    /// Applies new filters for a provider's own search. Returns whether the
    /// search should be sent again at once.
    pub(crate) fn set_filters(&mut self, filters: Filters) -> bool {
        if filters == self.filters {
            return false;
        }
        self.filters = filters;
        if !self.is_searching() {
            return false;
        }
        // The results shown stay until the new ones come, as while typing.
        self.invalidate_search();
        self.results = None;
        self.media_scroll.set_offset(Point::default());
        self.search = Search::Loading;
        self.search_since = Instant::now();
        true
    }

    /// Like `finish_search`, for the first page of a provider's own search
    /// asked for as `generation`, with where the next page starts. None when a
    /// later search made it stale, else whether the view changed meanwhile.
    pub fn finish_first_page(&mut self, generation: u64, result: anyhow::Result<ArrangedPage>, view: View) -> Option<bool> {
        if generation != self.search_generation {
            return None;
        }
        let (result, hidden, next) = match result {
            Ok(page) => (Ok(page.items), page.hidden, page.next),
            Err(error) => match error.downcast::<Refused>() {
                Ok(Refused(reason)) => {
                    self.signed_out(reason);
                    return Some(false);
                }
                Err(error) => (Err(error), 0, None),
            },
        };
        let run = self.search_run.take();
        let changed = self.finish_search(result, view);
        self.pulled = 0;
        self.hid_results = false;
        self.more = match next {
            Some(next) => {
                // Its next pages go on with it, and stop with it.
                self.search_run = run;
                self.following(self.items.len(), hidden, next)
            }
            None => More::None,
        };
        Some(changed)
    }

    /// What comes after a page that brought `added` rows to show and kept
    /// `hidden` out of sight, when the provider has more after `next`. A page
    /// that leaves the end of the results in view has its next asked for
    /// without the person scrolling, a few times in a row and while the
    /// search's budget lasts; then the person is asked.
    fn following(&mut self, added: usize, hidden: usize, next: String) -> More {
        self.hid_results |= hidden > 0;
        if added >= AHEAD {
            self.pulled = 0;
            return More::Ready { next };
        }
        self.pulled += 1;
        if self.pulled <= AUTO_PAGES && self.search_run.as_ref().is_some_and(|run| run.spend(1) == 1) {
            More::Ready { next }
        } else {
            More::Paused { next, hidden: self.hid_results }
        }
    }

    /// The search, page and run to ask for next, when the provider has more.
    pub fn begin_more(&mut self) -> Option<(u64, String, Arc<search::Run>)> {
        let (Search::Done, More::Ready { next }, Some(run)) = (&self.search, &self.more, &self.search_run) else { return None };
        let (next, run) = (next.clone(), run.clone());
        self.more = More::Loading { next: next.clone(), since: Instant::now() };
        Some((self.search_generation, next, run))
    }

    /// Adds a page asked for as `generation` after the results, leaving out
    /// any already shown. None when a later search made it stale, else
    /// whether the results need sorting again.
    pub fn finish_more(&mut self, generation: u64, result: anyhow::Result<ArrangedPage>, view: View) -> Option<bool> {
        let More::Loading { next, .. } = &self.more else { return None };
        let next = next.clone();
        if generation != self.search_generation {
            return None;
        }
        match result {
            Ok(page) => {
                let drive = matches!(self.api.identity(), crate::api::ProviderId::GoogleDrive { .. });
                let key = |item: &FileInfo| -> String {
                    if drive { item.path.rsplit('/').next().unwrap_or(item.path.as_str()).to_string() } else { item.path.clone() }
                };
                let mut shown: HashSet<String> = self.items.iter().map(&key).collect();
                let fresh: Vec<FileInfo> = page.items.into_iter().filter(|item| shown.insert(key(item))).collect();
                let added = fresh.len();
                let items = self.items.iter().cloned().chain(fresh).collect();
                self.replace_items(items);
                self.more = match page.next {
                    Some(next) => self.following(added, page.hidden, next),
                    None => More::None,
                };
                // A page arrives in the provider's order, after rows a column click sorted.
                Some(view != self.search_view() || self.search_sort.is_some())
            }
            Err(error) => {
                match error.downcast::<Refused>() {
                    Ok(Refused(reason)) => self.signed_out(reason),
                    Err(error) => self.more = More::Failed { next, error: format!("{error:#}") },
                }
                Some(false)
            }
        }
    }

    /// Google refused the account's sign-in while it searched: nothing it
    /// found can be trusted to open, and signing in again is what helps.
    fn signed_out(&mut self, reason: String) {
        self.search_run = None;
        self.items = Arc::default();
        self.clear_selection();
        self.more = More::None;
        self.search = Search::SignedOut(reason);
    }

    /// Lets a page that failed be asked for again.
    pub fn retry_more(&mut self) -> bool {
        let More::Failed { next, .. } = &self.more else { return false };
        self.more = More::Ready { next: next.clone() };
        true
    }

    /// Lets the next page be asked for once the search stopped asking on
    /// its own, as the person asked for it.
    pub fn resume_more(&mut self) -> bool {
        let More::Paused { next, .. } = &self.more else { return false };
        self.more = More::Ready { next: next.clone() };
        self.pulled = 0;
        true
    }

    /// Whether the search field shows a search running. A provider's own
    /// search shows it only after `SPINNER_DELAY`.
    pub fn search_spinner(&self, now: Instant) -> bool {
        match (&self.search, &self.more) {
            (Search::Loading, _) => !self.api.capabilities().filters || now >= self.search_since + SPINNER_DELAY,
            // Until a result shows, the wait is the whole search's.
            (_, More::Loading { .. }) if self.items.is_empty() => now >= self.search_since + SPINNER_DELAY,
            (_, More::Loading { since, .. }) => now >= *since + SPINNER_DELAY,
            _ => false,
        }
    }

    /// What replaces an empty list: an icon and its message.
    pub fn placeholder(&self) -> Option<(&'static str, String)> {
        if !self.items.is_empty() {
            return None;
        }
        if self.api.capabilities().filters && self.is_searching() {
            return self.drive_placeholder();
        }
        match &self.search {
            Search::Off if matches!(self.listing, Listing::Loaded) => {
                Some(("folder-open", "This folder is empty".into()))
            }
            Search::Off => None,
            Search::Loading => Some(("search", "Searching...".into())),
            Search::Done => Some((
                "search",
                format!(
                    "No matches for \"{}\" in this folder",
                    search::active_query(&self.search_input).unwrap_or_default()
                ),
            )),
            Search::Failed(error) | Search::SignedOut(error) => Some(("search", error.clone())),
        }
    }

    /// `placeholder` while Google Drive is searched.
    fn drive_placeholder(&self) -> Option<(&'static str, String)> {
        let query = search::active_query(&self.search_input).unwrap_or_default();
        let searching = || (Instant::now() >= self.search_since + SPINNER_DELAY).then(|| ("search", String::from("Searching Google Drive…")));
        match (&self.search, &self.more) {
            (Search::Off, _) => None,
            (Search::Loading, _) => searching(),
            // Every result so far is hidden; the next page may have one to show.
            (Search::Done, More::Ready { .. } | More::Loading { .. }) => searching(),
            (Search::Done, paused @ More::Paused { .. }) => paused.paused_note().map(|note| ("search", note.to_string())),
            (Search::Done, More::Failed { error, .. }) | (Search::Failed(error), _) => Some(("search", format!("Could not search Google Drive: {error}"))),
            (Search::Done, More::None) => Some(("search", match self.filters.scope {
                Scope::Everywhere => format!("Nothing in Google Drive matches “{query}”"),
                Scope::ThisFolder => format!("Nothing directly in this folder matches “{query}”"),
            })),
            (Search::SignedOut(reason), _) => Some(("search", reason.clone())),
        }
    }

    fn index_of(&self, path: &str) -> Option<usize> {
        self.items.iter().position(|item| item.path == path)
    }

    pub fn apply_preferences(
        &mut self,
        show_hidden_files: bool,
        sort: Sort,
        view_mode: ViewMode,
    ) -> bool {
        let hidden_changed = self.show_hidden_files != show_hidden_files;
        self.show_hidden_files = show_hidden_files;
        if sort != self.sort {
            self.set_sort(sort);
        }
        // The Overview keeps its own view: a setting saved there must not flip it.
        self.view_mode = view_mode;
        hidden_changed
    }

    /// Records the sort; the workspace re-sorts the entries off the UI thread.
    pub fn set_sort(&mut self, sort: Sort) {
        self.sort = sort;
        if !self.is_searching() {
            self.anchor = None;
            self.active = None;
        }
    }

    pub fn set_search_sort(&mut self, sort: Sort) {
        self.search_sort = Some(sort);
        self.anchor = None;
        self.active = None;
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        if self.is_at_root() {
            self.drive_view_mode = mode;
        } else {
            self.view_mode = mode;
        }
    }

    pub fn current_view_mode(&self) -> ViewMode {
        if self.is_at_root() {
            self.drive_view_mode
        } else {
            self.view_mode
        }
    }

    pub fn is_selected(&self, path: &str) -> bool {
        self.selected.contains(path)
    }

    /// The index `delta` items from the keyboard cursor, clamped to the list. With no
    /// cursor, Down starts at the first item and Up at the last.
    pub fn cursor_step(&self, delta: isize) -> Option<usize> {
        let last = self.items.len().checked_sub(1)?;
        Some(match self.active.filter(|&index| index <= last) {
            Some(index) => (index as isize + delta).clamp(0, last as isize) as usize,
            None if delta < 0 => last,
            None => 0,
        })
    }

    /// Puts the keyboard cursor on `index`: selecting only it, extending the selection
    /// from the anchor to it, or leaving the selection as it is.
    pub fn move_cursor(&mut self, index: usize, how: Move) {
        let Some(item) = self.items.get(index) else { return };
        match how {
            Move::Select => {
                self.selected.clear();
                self.selected.insert(item.path.clone());
                self.anchor = Some(index);
            }
            Move::Extend => {
                let anchor = self.anchor.or(self.active).filter(|&anchor| anchor < self.items.len()).unwrap_or(index);
                let (start, end) = if anchor <= index { (anchor, index) } else { (index, anchor) };
                self.selected.clear();
                self.selected.extend(self.items[start..=end].iter().map(|item| item.path.clone()));
                self.anchor = Some(anchor);
            }
            Move::Focus => {}
        }
        self.active = Some(index);
    }

    /// Ctrl+Space: selects or deselects the item under the keyboard cursor.
    pub fn toggle_active(&mut self) {
        let Some(index) = self.active else { return };
        let Some(path) = self.items.get(index).map(|item| item.path.clone()) else { return };
        if !self.selected.remove(&path) {
            self.selected.insert(path);
        }
        self.anchor = Some(index);
    }

    /// The first item whose name starts with `prefix`, ignoring case, looking from
    /// `from` and wrapping around.
    pub fn find_prefix(&self, prefix: &str, from: usize) -> Option<usize> {
        let prefix = prefix.to_lowercase();
        let count = self.items.len();
        (0..count).map(|offset| (from + offset) % count).find(|&index| self.items[index].name.to_lowercase().starts_with(&prefix))
    }

    pub fn active_item(&self) -> Option<FileInfo> {
        self.active.and_then(|index| self.items.get(index)).cloned()
    }

    /// Click selection: plain replaces, Ctrl toggles, Shift extends from the anchor.
    pub fn click(&mut self, index: usize, modifiers: Modifiers) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        let path = item.path.clone();
        if modifiers.shift {
            let anchor = self
                .anchor
                .filter(|&a| a < self.items.len())
                .unwrap_or(index);
            let (start, end) = if anchor <= index {
                (anchor, index)
            } else {
                (index, anchor)
            };
            if !(modifiers.control || modifiers.platform) {
                self.selected.clear();
            }
            self.selected
                .extend(self.items[start..=end].iter().map(|item| item.path.clone()));
        } else if modifiers.control || modifiers.platform {
            if !self.selected.remove(&path) {
                self.selected.insert(path);
            }
            self.anchor = Some(index);
        } else {
            self.selected.clear();
            self.selected.insert(path);
            self.anchor = Some(index);
        }
        self.active = Some(index);
    }

    /// Dragging a selected item carries the whole selection; any other item goes alone.
    pub fn selected_items(&self) -> Vec<FileInfo> {
        self.items
            .iter()
            .filter(|item| self.selected.contains(&item.path))
            .cloned()
            .collect()
    }

    pub fn drag_items(&self, index: usize) -> Vec<FileInfo> {
        match self.items.get(index) {
            Some(item) if self.is_selected(&item.path) => self
                .items
                .iter()
                .filter(|item| self.is_selected(&item.path))
                .cloned()
                .collect(),
            Some(item) => vec![item.clone()],
            None => Vec::new(),
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.items.iter().map(|item| item.path.clone()).collect();
    }

    /// Selects what was not selected, and only that.
    pub fn invert_selection(&mut self) {
        self.selected = self.items.iter().map(|item| item.path.clone()).filter(|path| !self.selected.contains(path)).collect();
    }

    /// Selects the entries whose names match, in place of the selection, which
    /// stays as it was when nothing matches. Returns how many matched.
    pub fn select_matching(&mut self, matches: impl Fn(&str) -> bool) -> usize {
        let matched: HashSet<String> = self.items.iter().filter(|item| matches(&item.name)).map(|item| item.path.clone()).collect();
        let count = matched.len();
        if count > 0 {
            self.selected = matched;
        }
        count
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.active = None;
    }

    /// Combined size of selected files; folders count as 0.
    pub fn selected_bytes(&self) -> u64 {
        self.items
            .iter()
            .filter(|item| !item.is_dir && self.selected.contains(&item.path))
            .map(|item| item.size)
            .sum()
    }
}

/// A closed tab or split leaves its search: it stops.
impl Drop for Pane {
    fn drop(&mut self) {
        if let Some(run) = self.search_run.take() {
            run.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the workspace does: arrange off the UI thread, then apply.
    fn load(pane: &mut Pane, items: Vec<FileInfo>) {
        let view = pane.view();
        assert!(!pane.finish_load(Ok(arrange(items, view)), view));
    }

    fn found(pane: &mut Pane, items: Vec<FileInfo>) {
        let view = pane.search_view();
        assert!(!pane.finish_search(Ok(arrange(items, view)), view));
    }

    #[test]
    fn a_sort_is_dropped_when_entries_change_first() {
        let mut pane = Pane::new(0, "d".into(), false, Sort::default(), ViewMode::List);
        load(&mut pane, ["b", "a"].map(file).to_vec());
        pane.set_sort(Sort { field: crate::sort::SortField::Name, dir: crate::sort::SortDir::Asc });
        let job = pane.sort_job();
        let (items, folder_items) = job.run();
        load(&mut pane, ["c", "a"].map(file).to_vec());
        assert!(!pane.apply_sort(&job, items, folder_items));

        let job = pane.sort_job();
        let (items, folder_items) = job.run();
        assert!(pane.apply_sort(&job, items, folder_items));
        let names: Vec<_> = pane.items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["a", "c"]);
    }

    fn file(name: &str) -> FileInfo {
        FileInfo {
            name: name.into(),
            path: format!("d/{name}"),
            size: 10,
            is_dir: false,
            hidden: crate::api::Hidden::No,
            mod_time: None,
        }
    }

    #[test]
    fn back_returns_to_the_selection_cursor_and_scroll_it_left() {
        let mut pane = Pane::new(0, String::new(), false, Sort::default(), ViewMode::List);
        assert!(pane.navigate("d".into()));
        load(&mut pane, vec![file("a"), file("b"), file("c")]);
        pane.click(0, Modifiers::default());
        pane.click(2, Modifiers { control: true, ..Default::default() });
        let scrolled = gpui::point(gpui::px(0.), gpui::px(-480.));
        pane.list_scroll.0.borrow().base_handle.set_offset(scrolled);
        let offset = |pane: &Pane| pane.list_scroll.0.borrow().base_handle.offset();

        // A folder opened from here starts at its top, with nothing selected.
        assert!(pane.navigate("e".into()));
        assert_eq!(offset(&pane), gpui::Point::default());
        load(&mut pane, vec![file("x")]);
        assert!(pane.selected.is_empty());

        // Back: once the entries are in, the same two are selected, the cursor is
        // on the last one clicked, and the list is where it was. "a" went meanwhile.
        assert_eq!(pane.travel(true, 1, &[]), Moved::Within);
        assert_eq!(offset(&pane), gpui::Point::default(), "an empty list cannot hold the position yet");
        load(&mut pane, vec![file("b"), file("c")]);
        assert_eq!(pane.selected, HashSet::from(["d/c".to_string()]));
        assert_eq!(pane.active.map(|index| pane.items[index].name.as_str()), Some("c"));
        assert_eq!(offset(&pane), scrolled);

        // Refreshing keeps them too.
        load(&mut pane, vec![file("b"), file("c"), file("d")]);
        assert_eq!(pane.selected, HashSet::from(["d/c".to_string()]));
    }

    #[test]
    fn history_and_selection() {
        let mut pane = Pane::new(0, String::new(), false, Sort::default(), ViewMode::List);
        assert!(pane.navigate("d".into()));
        load(&mut pane, vec![file("a"), file("b"), file("c"), file(".h")]);
        assert_eq!(pane.items.len(), 3);
        pane.click(0, Modifiers::default());
        pane.click(
            2,
            Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(pane.selected.len(), 3);
        assert_eq!(pane.selected_bytes(), 30);
        pane.click(
            1,
            Modifiers {
                control: true,
                ..Default::default()
            },
        );
        assert_eq!(pane.selected.len(), 2);
        assert_eq!(pane.travel(true, 1, &[]), Moved::Within);
        assert!(pane.is_at_root() && pane.selected.is_empty() && pane.can_go_forward());
        assert_eq!(pane.travel(false, 1, &[]), Moved::Within);
        assert_eq!(pane.path, "d");
    }

    #[test]
    fn the_keyboard_cursor_selects_extends_or_only_moves() {
        let mut pane = Pane::new(0, "d".into(), false, Sort::default(), ViewMode::List);
        load(&mut pane, ["a", "b", "c", "d", "e"].map(file).to_vec());
        assert_eq!(pane.cursor_step(1), Some(0));
        assert_eq!(pane.cursor_step(-1), Some(4));
        pane.move_cursor(1, Move::Select);
        pane.move_cursor(pane.cursor_step(2).unwrap(), Move::Focus);
        assert_eq!((pane.active, pane.selected.len()), (Some(3), 1));
        pane.toggle_active();
        assert!(pane.is_selected("d/b") && pane.is_selected("d/d"));
        pane.move_cursor(4, Move::Extend);
        let mut selected: Vec<_> = pane.selected.iter().cloned().collect();
        selected.sort();
        assert_eq!(selected, ["d/d", "d/e"]);
        assert_eq!(pane.cursor_step(10), Some(4));
        assert_eq!(pane.find_prefix("C", 0), Some(2));
        assert_eq!(pane.find_prefix("a", 1), Some(0));
        assert_eq!(pane.find_prefix("z", 0), None);
    }

    #[test]
    fn travel_skips_places_that_are_gone() {
        let mut pane = Pane::new(0, String::new(), false, Sort::default(), ViewMode::List);
        for path in ["a", "b", "c", "d"] {
            pane.navigate(path.into());
        }
        let gone = [Place { page: None, api: pane.api.clone(), path: "c".into(), view: ViewMemo::default() }];
        assert_eq!(pane.travel(true, 1, &gone), Moved::Within);
        assert_eq!(pane.path, "b");
        let paths = |places: Vec<Place>| places.into_iter().map(|place| place.path).collect::<Vec<_>>();
        let (back, forward) = pane.history();
        assert_eq!((paths(back), paths(forward)), (vec!["a".into(), String::new()], vec!["d".into()]));
        assert_eq!(pane.travel(true, 2, &[]), Moved::Within);
        assert_eq!(pane.path, "");
        assert_eq!(pane.travel(false, 3, &[]), Moved::Within);
        assert_eq!(pane.path, "d");
        assert_eq!(pane.travel(false, 1, &[]), Moved::No);
    }

    #[test]
    fn history_remembers_each_places_provider() {
        let mut pane = Pane::new(0, String::new(), false, Sort::default(), ViewMode::List);
        let home = pane.api.clone();
        let server = Arc::new(Api::new("http://nas:8080", None));
        pane.navigate("a".into());
        assert_eq!(pane.navigate_to(server.clone(), "media".into()), Moved::Across);
        assert!(Arc::ptr_eq(&pane.api, &server));
        assert!(matches!(pane.drives, Load::Loading), "the server's drives load next");
        assert_eq!(pane.navigate_to(server.clone(), "media/films".into()), Moved::Within);
        // Two steps back crosses to this computer again.
        assert_eq!(pane.travel(true, 2, &[]), Moved::Across);
        assert!(Arc::ptr_eq(&pane.api, &home));
        assert_eq!(pane.path, "a");
        assert_eq!(pane.travel(false, 1, &[]), Moved::Across);
        assert_eq!((pane.path.as_str(), Arc::ptr_eq(&pane.api, &server)), ("media", true));
    }

    #[test]
    fn an_older_share_read_does_not_replace_a_newer_one() {
        use crate::api::{SharePermissions, ShareSummary};
        let mut pane = Pane::new(0, "d".into(), false, Sort::default(), ViewMode::List);
        let shared = |links: usize| {
            let entries: Vec<ShareSummary> = (0..links)
                .map(|index| ShareSummary {
                    id: format!("id-{index}"),
                    token: format!("t-{index}"),
                    url: format!("/s/t-{index}"),
                    file_name: "a".into(),
                    path: "d/a".into(),
                    permissions: SharePermissions::default(),
                    max_upload_bytes: 0,
                    is_folder: false,
                    created_at: "2026-12-01T00:00:00Z".into(),
                    expires_at: None,
                })
                .collect();
            std::sync::Arc::new(crate::share_status::statuses(&entries, 0))
        };
        assert!(pane.set_shares(pane.api.clone(), 2, shared(2)));
        assert!(!pane.set_shares(pane.api.clone(), 1, shared(1)));
        assert_eq!(pane.share_status("d/a").map(|status| status.links), Some(2));
        assert!(pane.set_shares(pane.api.clone(), 3, std::sync::Arc::default()));
        assert!(pane.share_status("d/a").is_none());
        // Links read from another provider are not this pane's.
        assert!(pane.set_shares(std::sync::Arc::new(Api::local().unwrap()), 4, shared(1)));
        assert!(pane.share_status("d/a").is_none());
    }

    #[test]
    fn refresh_keeps_anchor_by_path() {
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let mut pane = Pane::new(0, "d".into(), false, Sort::default(), ViewMode::List);
        load(&mut pane, ["a", "b", "c", "d", "e"].map(file).to_vec());
        pane.click(4, Modifiers::default());
        load(&mut pane, vec![file("a"), file("b")]);
        pane.click(1, shift);
        assert_eq!(pane.selected.len(), 1);

        pane.click(1, Modifiers::default());
        load(&mut pane, vec![file("0"), file("a"), file("b"), file("z")]);
        pane.click(3, shift);
        let mut selected: Vec<_> = pane.selected.iter().cloned().collect();
        selected.sort();
        assert_eq!(selected, ["d/b", "d/z"]);
    }

    #[test]
    fn every_load_invalidates_older_requests() {
        let mut pane = Pane::new(0, "d".into(), false, Sort::default(), ViewMode::List);
        let pending = pane.begin_load();
        pane.travel(true, 1, &[]);
        assert!(pane.navigate(String::new()));
        assert_ne!(pane.begin_load(), pending);
        assert!(matches!(pane.listing, Listing::Root));
    }

    fn hit(path: &str) -> FileInfo {
        let name = path.rsplit('/').next().unwrap();
        FileInfo {
            path: path.into(),
            ..file(name)
        }
    }

    fn pane_in_folder() -> Pane {
        let mut pane = Pane::new(0, "d".into(), false, Sort::default(), ViewMode::List);
        load(&mut pane, ["a", "b"].map(file).to_vec());
        pane
    }

    fn names(pane: &Pane) -> Vec<&str> {
        pane.items.iter().map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn results_replace_the_folder_and_clearing_restores_it() {
        let mut pane = pane_in_folder();
        pane.click(0, Modifiers::default());
        assert!(pane.set_search_input(" ca ".into()));
        assert!(pane.items.is_empty() && pane.selected.is_empty());
        assert_eq!(pane.placeholder().unwrap().1, "Searching...");

        let (generation, query, _) = pane.begin_search().unwrap();
        assert_eq!(query, "ca");
        assert_eq!(generation, pane.search_generation);
        found(&mut pane, vec![hit("d/x/cat"), hit("d/y/car")]);
        // The search's own order, not the folder's sort.
        assert_eq!(names(&pane), ["cat", "car"]);
        assert!(pane.placeholder().is_none());
        // Results carry their own paths, so nested hits stay selectable.
        pane.click(0, Modifiers::default());
        assert!(pane.is_selected("d/x/cat"));

        pane.clear_search();
        assert!(!pane.is_searching() && pane.search_input.is_empty());
        assert_eq!(names(&pane), ["a", "b"]);
        assert!(pane.selected.is_empty());
    }

    #[test]
    fn shortening_the_text_below_the_minimum_leaves_search() {
        let mut pane = pane_in_folder();
        pane.set_search_input("ab".into());
        pane.begin_search();
        found(&mut pane, vec![hit("d/ab")]);
        assert!(!pane.set_search_input("a".into()));
        assert_eq!(names(&pane), ["a", "b"]);
        assert!(matches!(pane.search, Search::Off));
    }

    #[test]
    fn later_input_invalidates_the_request_in_flight() {
        let mut pane = pane_in_folder();
        pane.set_search_input("ca".into());
        let (stale, _, cancel) = pane.begin_search().unwrap();
        pane.set_search_input("cat".into());
        assert_ne!(stale, pane.search_generation);
        // The walk for the old text is told to stop.
        assert!(cancel.stopped());
        // The workspace drops responses whose generation no longer matches.
        let (current, query, cancel) = pane.begin_search().unwrap();
        assert!(!cancel.stopped());
        assert_eq!(query, "cat");
        assert_eq!(current, pane.search_generation);
        assert!(matches!(pane.search, Search::Loading));
    }

    #[test]
    fn results_follow_hidden_files_and_sort() {
        let mut pane = pane_in_folder();
        pane.set_search_input("ab".into());
        pane.begin_search();
        found(&mut pane, vec![hit("d/aab"), hit("d/.ab"), hit("d/b/zab")]);
        assert_eq!(pane.display_sort(), None);
        assert_eq!(names(&pane), ["aab", "zab"]);
        // A column click sorts the results like a folder.
        let search_sort = Sort {
            field: crate::sort::SortField::Name,
            dir: crate::sort::SortDir::Desc,
        };
        pane.set_search_sort(search_sort);
        let job = pane.sort_job();
        let (items, folder_items) = job.run();
        assert!(pane.apply_sort(&job, items, folder_items));
        assert_eq!(pane.display_sort(), Some(search_sort));
        assert_eq!(names(&pane), ["zab", "aab"]);
        pane.clear_search();
        assert_eq!(names(&pane), ["a", "b"]);
        // The next search is ranked again.
        pane.set_search_input("ab".into());
        assert_eq!(pane.display_sort(), None);
    }

    #[test]
    fn sorting_preserves_the_cursor_and_anchor_after_input_on_the_old_rows() {
        for searching in [false, true] {
            let mut pane = pane_in_folder();
            if searching {
                pane.set_search_input("ab".into());
                pane.begin_search();
                found(&mut pane, vec![hit("d/aab"), hit("d/bab"), hit("d/cab")]);
            } else {
                load(&mut pane, ["aab", "bab", "cab"].map(file).to_vec());
            }
            let sort = Sort { field: crate::sort::SortField::Name, dir: crate::sort::SortDir::Desc };
            if searching {
                pane.set_search_sort(sort);
            } else {
                pane.set_sort(sort);
            }
            let job = pane.sort_job();
            let (folder, search) = job.run();
            let a = pane.items.iter().position(|item| item.name == "aab").unwrap();
            let c = pane.items.iter().position(|item| item.name == "cab").unwrap();
            pane.move_cursor(a, Move::Select);
            pane.move_cursor(c, Move::Focus);

            assert!(pane.apply_sort(&job, folder, search));
            assert_eq!(names(&pane), ["cab", "bab", "aab"]);
            assert_eq!(pane.active, Some(0));
            assert_eq!(pane.anchor, Some(2));
            pane.move_cursor(1, Move::Extend);
            assert_eq!(pane.items.iter().filter(|item| pane.selected.contains(&item.path)).map(|item| item.name.as_str()).collect::<Vec<_>>(), ["bab", "aab"]);
        }
    }

    #[test]
    fn matches_show_while_the_search_runs_and_a_resort_keeps_their_rank() {
        let mut pane = pane_in_folder();
        pane.set_search_input("ab".into());
        pane.begin_search();
        let view = pane.search_view();
        assert!(!pane.show_partial_search(vec![hit("d/zab")], view));
        assert_eq!(names(&pane), ["zab"]);
        assert!(matches!(pane.search, Search::Loading));
        assert!(pane.placeholder().is_none());
        found(&mut pane, vec![hit("d/zab"), hit("d/aab")]);
        // A background sort of the folder underneath leaves the ranked results alone.
        let job = pane.sort_job();
        let (items, folder_items) = job.run();
        assert!(pane.apply_sort(&job, items, folder_items));
        assert_eq!(names(&pane), ["zab", "aab"]);
    }

    #[test]
    fn a_folder_reload_during_search_waits_behind_the_results() {
        let mut pane = pane_in_folder();
        pane.set_search_input("ab".into());
        pane.begin_search();
        found(&mut pane, vec![hit("d/ab")]);
        load(&mut pane, vec![file("a"), file("b"), file("c")]);
        assert_eq!(names(&pane), ["ab"]);
        pane.clear_search();
        assert_eq!(names(&pane), ["a", "b", "c"]);
    }

    #[test]
    fn opening_another_folder_leaves_search() {
        let mut pane = pane_in_folder();
        pane.set_search_input("ab".into());
        let (stale, _, cancel) = pane.begin_search().unwrap();
        assert!(pane.navigate("e".into()));
        assert!(cancel.stopped());
        assert!(!pane.is_searching() && pane.search_input.is_empty());
        assert_ne!(stale, pane.search_generation);
        assert!(pane.items.is_empty());
    }

    struct Offline;

    impl crate::api::drive::DriveEngine for Offline {
        fn list(&self, _: &str) -> anyhow::Result<Vec<crate::api::drive::DriveFile>> {
            anyhow::bail!("offline")
        }
        fn shared_with_me(&self) -> anyhow::Result<Vec<crate::api::drive::DriveFile>> {
            anyhow::bail!("offline")
        }
        fn search(&self, _: &crate::api::drive::search::Query, _: Option<&str>) -> anyhow::Result<crate::api::drive::search::Page> {
            anyhow::bail!("offline")
        }
        fn get(&self, _: &str) -> anyhow::Result<crate::api::drive::DriveFile> {
            anyhow::bail!("offline")
        }
        fn quota(&self) -> anyhow::Result<crate::api::drive::Quota> {
            anyhow::bail!("offline")
        }
        fn open(&self, _: &str, _: Option<&str>, _: &std::path::Path) -> anyhow::Result<crate::api::drive::Bytes> {
            anyhow::bail!("offline")
        }
        fn thumbnail(&self, _: &str, _: u32) -> anyhow::Result<Vec<u8>> {
            anyhow::bail!("offline")
        }
        fn offers(&self) -> crate::api::drive::Offers {
            crate::api::drive::Offers { thumbnails: true, search: true, upload: crate::api::Upload::No }
        }
    }

    fn drive_pane() -> Pane {
        let api = Arc::new(Api::google_drive("drive-1".into(), "ann@example.com".into(), Box::new(Offline)));
        let mut pane = Pane::with_api(0, "my-drive".into(), api, false, Sort::default(), ViewMode::List);
        load(&mut pane, vec![hit("my-drive/a")]);
        pane
    }

    fn page(paths: &[&str], next: Option<&str>) -> anyhow::Result<ArrangedPage> {
        Ok(ArrangedPage { items: paths.iter().map(|path| hit(path)).collect(), hidden: 0, next: next.map(str::to_string) })
    }

    #[test]
    fn pages_follow_on_one_at_a_time_until_the_provider_has_no_more() {
        let mut pane = drive_pane();
        pane.set_search_input("report".into());
        let (generation, _, _) = pane.begin_search().unwrap();
        let view = pane.search_view();
        assert_eq!(pane.finish_first_page(generation, page(&["my-drive/x/a", "my-drive/b"], Some("p2")), view), Some(false));
        assert_eq!(pane.more, More::Ready { next: "p2".into() });
        assert_eq!(pane.begin_more().map(|(at, next, _)| (at == generation, next)), Some((true, "p2".into())));
        assert!(pane.begin_more().is_none(), "one page at a time");
        // A result the last page already brought is not shown twice.
        assert_eq!(pane.finish_more(generation, page(&["my-drive/b", "my-drive/c"], None), view), Some(false));
        assert_eq!(pane.items.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(), ["my-drive/x/a", "my-drive/b", "my-drive/c"]);
        assert_eq!(pane.more, More::None);
        assert!(pane.begin_more().is_none());
    }

    #[test]
    fn a_page_for_an_older_search_is_dropped() {
        let mut pane = drive_pane();
        pane.set_search_input("old".into());
        let (stale, _, _) = pane.begin_search().unwrap();
        pane.set_search_input("new".into());
        let view = pane.search_view();
        assert_eq!(pane.finish_first_page(stale, page(&["my-drive/old"], None), view), None);
        assert!(pane.items.is_empty() && matches!(pane.search, Search::Loading), "still waiting for the new text");

        let (current, _, _) = pane.begin_search().unwrap();
        pane.finish_first_page(current, page(&["my-drive/new"], Some("p2")), view);
        let (asked, _, _) = pane.begin_more().unwrap();
        // A filter changes while the next page is on its way.
        assert!(pane.set_filters(Filters { scope: Scope::ThisFolder, ..Filters::default() }));
        assert_eq!(pane.more, More::None);
        assert_eq!(pane.finish_more(asked, page(&["my-drive/new-2"], None), view), None);
        assert_eq!(pane.items.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(), ["my-drive/new"], "shown until the new answer");

        let (current, _, _) = pane.begin_search().unwrap();
        pane.finish_first_page(current, page(&["my-drive/new"], Some("p2")), view);
        pane.begin_more().unwrap();
        assert_eq!(pane.finish_more(current, Err(anyhow::anyhow!("cannot reach Google")), view), Some(false));
        assert_eq!(pane.more, More::Failed { next: "p2".into(), error: "cannot reach Google".into() });
        assert!(pane.retry_more() && pane.begin_more().is_some());
    }

    #[test]
    fn filters_search_again_and_last_until_another_folder_opens() {
        let mut pane = drive_pane();
        let names_only = Filters { within: crate::api::drive::search::Within::Names, ..Filters::default() };
        assert!(!pane.set_filters(names_only), "nothing to search yet");
        pane.set_search_input("ab".into());
        pane.clear_search();
        assert_eq!(pane.filters, names_only, "clearing the text keeps them");
        pane.set_search_input("ab".into());
        assert!(!pane.set_filters(names_only));
        assert!(pane.set_filters(Filters::default()));
        pane.set_filters(names_only);
        pane.navigate("my-drive/d1".into());
        assert_eq!(pane.filters, Filters::default());
    }

    #[test]
    fn a_drive_search_shows_it_is_running_only_after_a_moment() {
        let mut local = pane_in_folder();
        local.set_search_input("ab".into());
        assert!(local.search_spinner(Instant::now()), "a name search shows it at once, as before");
        assert_eq!(local.placeholder().unwrap().1, "Searching...");

        let mut pane = drive_pane();
        pane.set_search_input("ab".into());
        let now = Instant::now();
        assert!(!pane.search_spinner(now));
        assert!(pane.placeholder().is_none());
        assert!(pane.search_spinner(now + SPINNER_DELAY));
        std::thread::sleep(SPINNER_DELAY);
        assert_eq!(pane.placeholder().unwrap().1, "Searching Google Drive…");

        let (generation, _, _) = pane.begin_search().unwrap();
        let view = pane.search_view();
        pane.finish_first_page(generation, page(&[], None), view);
        assert_eq!(pane.placeholder().unwrap().1, "Nothing in Google Drive matches “ab”");
        pane.set_filters(Filters { scope: Scope::ThisFolder, ..Filters::default() });
        let (generation, _, _) = pane.begin_search().unwrap();
        pane.finish_first_page(generation, page(&[], None), view);
        assert_eq!(pane.placeholder().unwrap().1, "Nothing directly in this folder matches “ab”");
        let (generation, _, _) = pane.begin_search().unwrap();
        pane.finish_first_page(generation, Err(anyhow::anyhow!("cannot reach Google")), view);
        assert_eq!(pane.placeholder().unwrap().1, "Could not search Google Drive: cannot reach Google");
    }

    #[test]
    fn a_search_and_its_next_pages_stop_when_it_is_replaced_or_left() {
        let changes: [fn(&mut Pane); 3] = [
            |pane| {
                pane.set_search_input("reports".into());
            },
            |pane| {
                pane.set_filters(Filters { scope: Scope::ThisFolder, ..Filters::default() });
            },
            |pane| {
                pane.navigate("my-drive/d1".into());
            },
        ];
        for change in changes {
            let mut pane = drive_pane();
            pane.set_search_input("report".into());
            let (generation, _, stop) = pane.begin_search().unwrap();
            let view = pane.search_view();
            pane.finish_first_page(generation, page(&["my-drive/a1"], Some("p2")), view);
            let (_, _, next) = pane.begin_more().unwrap();
            assert!(Arc::ptr_eq(&stop, &next) && !stop.stopped(), "one run for the search and its pages");
            change(&mut pane);
            assert!(stop.stopped(), "the old search asks for nothing more");
        }
        // As when its tab closes.
        let mut pane = drive_pane();
        pane.set_search_input("report".into());
        let (_, _, stop) = pane.begin_search().unwrap();
        drop(pane);
        assert!(stop.stopped());
    }

    #[test]
    fn a_page_of_only_hidden_results_keeps_the_search_running() {
        let mut pane = drive_pane();
        pane.set_search_input("ab".into());
        let (generation, _, _) = pane.begin_search().unwrap();
        let view = pane.search_view();
        // What the workspace does: the hidden result is arranged away before the page applies.
        let hidden = FileInfo { hidden: crate::api::Hidden::Inside, ..hit("my-drive/secret/ab") };
        pane.finish_first_page(generation, Ok(ArrangedPage::new(Results { items: vec![hidden], next: Some("p2".into()) }, view)), view);
        assert!(pane.items.is_empty() && pane.placeholder().is_none(), "no message before the spinner's moment");
        std::thread::sleep(SPINNER_DELAY);
        pane.begin_more().unwrap();
        assert!(pane.search_spinner(Instant::now()), "the wait counts from the search, not the page");
        assert_eq!(pane.placeholder().unwrap().1, "Searching Google Drive…");

        pane.finish_more(generation, Err(anyhow::anyhow!("cannot reach Google")), view);
        assert_eq!(pane.placeholder().unwrap().1, "Could not search Google Drive: cannot reach Google");
        assert!(pane.retry_more() && pane.begin_more().is_some());
        assert_eq!(pane.placeholder().unwrap().1, "Searching Google Drive…");
        pane.finish_more(generation, page(&[], None), view);
        assert_eq!(pane.placeholder().unwrap().1, "Nothing in Google Drive matches “ab”", "once there are no more pages");
    }

    /// A page of `count` results inside .secret, which hidden files keep out of sight, and one shown.
    fn hidden_page(page: usize, count: usize, shown: bool, next: Option<&str>, view: View) -> anyhow::Result<ArrangedPage> {
        let mut items: Vec<FileInfo> = (0..count).map(|index| FileInfo { hidden: crate::api::Hidden::Inside, ..hit(&format!("my-drive/secret/r{page}-{index}")) }).collect();
        if shown {
            items.push(hit(&format!("my-drive/docs/r{page}")));
        }
        Ok(ArrangedPage::new(Results { items, next: next.map(str::to_string) }, view))
    }

    #[test]
    fn pages_that_leave_the_end_in_view_follow_a_few_at_a_time_then_the_person_is_asked() {
        let mut pane = drive_pane();
        pane.set_search_input("ab".into());
        let (generation, _, run) = pane.begin_search().unwrap();
        let view = pane.search_view();
        pane.finish_first_page(generation, hidden_page(0, 5, false, Some("p1"), view), view);
        // The first page and three more are asked for without anyone scrolling.
        for page in 1..=AUTO_PAGES {
            assert_eq!(pane.more, More::Ready { next: format!("p{page}") }, "page {page}");
            pane.begin_more().unwrap();
            pane.finish_more(generation, hidden_page(page, 5, false, Some(&format!("p{}", page + 1)), view), view);
        }
        assert_eq!(pane.more, More::Paused { next: "p4".into(), hidden: true });
        assert!(pane.begin_more().is_none(), "nothing more on its own");
        assert!(pane.items.is_empty() && !pane.search_spinner(Instant::now() + SPINNER_DELAY));
        assert_eq!(pane.placeholder().unwrap().1, "Some results are in hidden folders. Show hidden files to see them, or load more.");
        assert_eq!(run.spend(search::BUDGET), search::BUDGET - AUTO_PAGES, "each page it asked for on its own came from the search's budget");

        // Load more results: the page asked for, and a few more on their own again.
        assert!(pane.resume_more());
        let (_, next, _) = pane.begin_more().unwrap();
        assert_eq!(next, "p4");
        pane.finish_more(generation, hidden_page(4, 5, true, Some("p5"), view), view);
        assert_eq!(pane.items.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(), ["my-drive/docs/r4"]);
        // Its budget is spent, so the next is the person's to ask for, shown beside the results.
        assert_eq!(pane.more, More::Paused { next: "p5".into(), hidden: true });
        assert!(pane.placeholder().is_none());
    }

    #[test]
    fn a_page_with_rows_to_scroll_through_waits_for_the_person() {
        let mut pane = drive_pane();
        pane.set_search_input("ab".into());
        let (generation, _, run) = pane.begin_search().unwrap();
        let view = pane.search_view();
        // A spent budget stops only what the search would ask for on its own.
        assert_eq!(run.spend(search::BUDGET), search::BUDGET);
        let full: Vec<String> = (0..AHEAD).map(|index| format!("my-drive/r{index}")).collect();
        let full: Vec<&str> = full.iter().map(String::as_str).collect();
        pane.finish_first_page(generation, page(&full, Some("p2")), view);
        assert_eq!(pane.more, More::Ready { next: "p2".into() }, "it comes when the list is scrolled to its end");
        pane.begin_more().unwrap();
        pane.finish_more(generation, page(&["my-drive/last"], Some("p3")), view);
        assert_eq!(pane.more, More::Paused { next: "p3".into(), hidden: false });
        assert_eq!(pane.more.paused_note(), Some("Google Drive has more results."));
    }
}
