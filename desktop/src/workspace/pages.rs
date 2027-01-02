//! The catalog's pages a pane shows in place of a folder: the gallery, the
//! Library's cards, and one smart folder's or collection's items. Their
//! items fill `Pane::items`, so selection, Quick Look, the item menu and
//! drags work as in a folder; what else a page read sits in `PageData`.
//! Reading runs off the UI thread; a server's further gallery pages follow
//! one after another.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use gpui::Context;

use super::library::Saved;
use super::operations::PaneTarget;
use super::Workspace;
use crate::api::{Api, FileInfo};
use crate::catalog::store::Library;
use crate::catalog::{Item, Kind, LibraryFolder, Month, Query};
use crate::pane::Page;

/// The gallery's All, Photos and Videos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MediaFilter {
    #[default]
    All,
    Photos,
    Videos,
}

impl MediaFilter {
    pub const OPTIONS: [(Self, &'static str); 3] = [(Self::All, "All"), (Self::Photos, "Photos"), (Self::Videos, "Videos")];

    pub fn kinds(self) -> &'static [Kind] {
        match self {
            Self::All => &[Kind::Image, Kind::Video],
            Self::Photos => &[Kind::Image],
            Self::Videos => &[Kind::Video],
        }
    }
}

/// What the gallery shows: which kinds, from which indexed folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GalleryView {
    pub filter: MediaFilter,
    /// One indexed folder, or all of them.
    pub scope: Option<String>,
}

impl GalleryView {
    pub fn query(&self) -> Query {
        Query::media(self.filter.kinds(), self.scope.iter().cloned().collect())
    }
}

/// A month of the gallery: its items' run in `Pane::items` and how many
/// files it holds in all, which a server counts before every page is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    pub year: i32,
    pub month: u32,
    pub start: usize,
    pub len: usize,
    pub count: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Gallery {
    pub folders: Vec<LibraryFolder>,
    pub months: Vec<Month>,
    pub groups: Vec<Group>,
    /// Each video's length, by path.
    pub durations: HashMap<String, u64>,
    /// Where the server's next page starts, while there is one.
    pub next: Option<String>,
}

impl Gallery {
    /// Groups `items`, newest first, by the month of their date; each
    /// month's count from `months` where the provider counted it.
    fn group(items: &[Item], months: &[Month]) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let (year, month) = item
                .date
                .map_or((0, 0), |date| (chrono::Datelike::year(&date), chrono::Datelike::month(&date)));
            match groups.last_mut() {
                Some(group) if group.year == year && group.month == month => group.len += 1,
                _ => groups.push(Group {
                    year,
                    month,
                    start: index,
                    len: 1,
                    count: 0,
                }),
            }
        }
        for group in &mut groups {
            group.count = months
                .iter()
                .find(|month| month.year == group.year && month.month == group.month)
                .map_or(group.len, |month| month.count.max(group.len));
        }
        groups
    }

    pub fn total(&self) -> usize {
        match self.months.is_empty() {
            true => self.groups.iter().map(|group| group.len).sum(),
            false => self.months.iter().map(|month| month.count).sum(),
        }
    }
}

/// A Library card: a smart folder or collection, its count and cover.
#[derive(Clone, Debug)]
pub(crate) struct Card {
    pub saved: Saved,
    pub count: usize,
    pub cover: Vec<(FileInfo, Kind)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Cards {
    pub smart_folders: Vec<Card>,
    pub collections: Vec<Card>,
}

#[derive(Clone, Debug, Default)]
pub(crate) enum PageData {
    #[default]
    None,
    Gallery(Arc<Gallery>),
    Library(Arc<Cards>),
    /// A collection's items that are gone or can no longer be opened.
    Saved {
        missing: usize,
    },
}

/// What a page read.
pub(crate) struct PageRead {
    pub items: Result<Vec<FileInfo>>,
    pub data: PageData,
}

fn cover(items: &[Item]) -> Vec<(FileInfo, Kind)> {
    items.iter().take(4).map(|item| (item.file.clone(), item.kind)).collect()
}

fn files(items: Vec<Item>) -> Vec<FileInfo> {
    items.into_iter().map(|item| item.file).collect()
}

/// Reads `page` of `api`. `library` is this computer's, as last saved.
fn read(api: &Api, page: &Page, gallery: &GalleryView, library: Option<&Library>) -> PageRead {
    match page {
        Page::Gallery => match read_gallery(api, gallery) {
            Ok((items, gallery)) => PageRead {
                items: Ok(items),
                data: PageData::Gallery(Arc::new(gallery)),
            },
            Err(error) => PageRead {
                items: Err(error),
                data: PageData::None,
            },
        },
        Page::Library => match read_cards(api, library) {
            Ok(cards) => PageRead {
                items: Ok(Vec::new()),
                data: PageData::Library(Arc::new(cards)),
            },
            Err(error) => PageRead {
                items: Err(error),
                data: PageData::None,
            },
        },
        Page::Saved(saved) => match read_saved(api, saved, library) {
            Ok((items, missing)) => PageRead {
                items: Ok(items),
                data: PageData::Saved { missing },
            },
            Err(error) => PageRead {
                items: Err(error),
                data: PageData::None,
            },
        },
    }
}

fn read_gallery(api: &Api, view: &GalleryView) -> Result<(Vec<FileInfo>, Gallery)> {
    let folders = api.library_folders().unwrap_or_default();
    let query = view.query();
    let page = api.catalog_query(&query, None)?;
    let months = api.timeline(&query).ok().flatten().unwrap_or_default();
    let gallery = gallery_of(&page.items, folders, months, page.next);
    Ok((files(page.items), gallery))
}

fn gallery_of(items: &[Item], folders: Vec<LibraryFolder>, months: Vec<Month>, next: Option<String>) -> Gallery {
    Gallery {
        groups: Gallery::group(items, &months),
        durations: items
            .iter()
            .filter_map(|item| Some((item.file.path.clone(), item.duration_ms?)))
            .collect(),
        folders,
        months,
        next,
    }
}

fn read_cards(api: &Api, library: Option<&Library>) -> Result<Cards> {
    if !api.is_local() {
        let smart_folders = api
            .smart_folders()?
            .into_iter()
            .map(|folder| Card {
                count: folder.count,
                cover: cover(&folder.cover),
                saved: Saved::SmartFolder {
                    id: folder.id,
                    name: folder.name,
                },
            })
            .collect();
        let collections = api
            .collections()?
            .into_iter()
            .map(|collection| Card {
                count: collection.count,
                cover: cover(&collection.cover),
                saved: Saved::Collection {
                    id: collection.id,
                    name: collection.name,
                },
            })
            .collect();
        return Ok(Cards {
            smart_folders,
            collections,
        });
    }
    let Some(library) = library else { return Ok(Cards::default()) };
    let smart_folders = library
        .smart_folders
        .iter()
        .map(|folder| {
            let items = api.catalog_query(&folder.query, None).map(|page| page.items).unwrap_or_default();
            Card {
                count: items.len(),
                cover: cover(&items),
                saved: Saved::SmartFolder {
                    id: folder.id.clone(),
                    name: folder.name.clone(),
                },
            }
        })
        .collect();
    let collections = library
        .collections
        .iter()
        .map(|collection| {
            // Newest added first, as a server's covers are.
            let newest: Vec<String> = collection.paths.iter().rev().take(8).cloned().collect();
            let (items, _) = api.items_at(&newest).unwrap_or_default();
            Card {
                count: collection.paths.len(),
                cover: cover(&items),
                saved: Saved::Collection {
                    id: collection.id.clone(),
                    name: collection.name.clone(),
                },
            }
        })
        .collect();
    Ok(Cards {
        smart_folders,
        collections,
    })
}

fn read_saved(api: &Api, saved: &Saved, library: Option<&Library>) -> Result<(Vec<FileInfo>, usize)> {
    match (saved, api.is_local()) {
        (Saved::SmartFolder { id, .. }, false) => {
            let mut items = Vec::new();
            let mut cursor: Option<String> = None;
            loop {
                let page = api.smart_folder_items(id, cursor.as_deref())?;
                items.extend(page.items);
                match page.next {
                    Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
                    Some(_) => anyhow::bail!("The server returned a repeated page."),
                    None => break,
                }
            }
            Ok((files(items), 0))
        }
        (Saved::Collection { id, .. }, false) => {
            let listed = api.collection_items(id)?;
            Ok((files(listed.items), listed.missing.len()))
        }
        (Saved::SmartFolder { id, .. }, true) => {
            let folder = library
                .and_then(|library| library.smart_folder(id))
                .ok_or_else(|| anyhow::anyhow!("This smart folder was deleted."))?;
            Ok((files(api.catalog_query(&folder.query, None)?.items), 0))
        }
        (Saved::Collection { id, .. }, true) => {
            let collection = library
                .and_then(|library| library.collection(id))
                .ok_or_else(|| anyhow::anyhow!("This collection was deleted."))?;
            let (items, missing) = api.items_at(&collection.paths)?;
            Ok((files(items), missing.len()))
        }
    }
}

impl Workspace {
    /// Opens `page` of `api`'s catalog in the pane `target`.
    pub(crate) fn open_page(&mut self, target: PaneTarget, api: Arc<Api>, page: Page, cx: &mut Context<Self>) {
        self.pending_opens.forget(target);
        self.trash_open = false;
        self.trash_error = None;
        self.settings_open = false;
        if let Some(pane) = self.pane_mut_by_id(target.0) {
            let moved = pane.open_page(api, page);
            self.after_move(target, moved, cx);
        }
        cx.notify();
    }

    /// The provider whose catalog the sidebar's Gallery and Library open: the
    /// pane's server while it is on one, else this computer.
    pub(crate) fn catalog_provider(&self) -> Arc<Api> {
        let api = self.pane().api.clone();
        if !api.is_local() && api.has_library() {
            api
        } else {
            self.home.api.clone()
        }
    }

    /// Reads the page the pane shows; called by `load_pane` with its request.
    pub(crate) fn load_page(&mut self, target: PaneTarget, generation: u64, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_by_id(target.0) else { return };
        let Some(page) = pane.page.clone() else { return };
        let (api, gallery) = (pane.api.clone(), pane.gallery.clone());
        if api.is_local() && page != Page::Gallery {
            if let super::library::LocalLibrary::Failed(error) = &self.library {
                let error = anyhow::anyhow!("{}", error);
                if let Some(pane) = self.pane_mut_by_id(target.0) {
                    pane.finish_load(Err(error), pane.view());
                }
                cx.notify();
                return;
            }
        }
        let library = if api.is_local() && page != Page::Gallery {
            self.library.get().cloned()
        } else {
            None
        };
        let view = crate::pane::View {
            sort: matches!(page, Page::Saved(_)).then_some(pane.sort),
            show_hidden_files: pane.show_hidden_files,
        };
        let journey = crate::profile::journey("open page", || page.title());
        cx.spawn(async move |this, cx| {
            let reading = page.clone();
            let read = cx
                .background_executor()
                .spawn(async move {
                    let mut result = read(&api, &reading, &gallery, library.as_ref());
                    if matches!(reading, Page::Saved(_)) {
                        result.items = result.items.map(|items| crate::pane::arrange(items, view));
                    }
                    result
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(pane) = this
                    .pane_mut_by_id(target.0)
                    .filter(|pane| pane.generation == generation && pane.page.as_ref() == Some(&page))
                else {
                    return;
                };
                pane.writable = false;
                pane.real_path = None;
                pane.page_data = read.data;
                pane.finish_load(read.items, view);
                if let PageData::Library(cards) = pane.page_data.clone() {
                    for card in cards.smart_folders.iter().chain(&cards.collections) {
                        for (file, _) in &card.cover {
                            this.request_thumbnail(target, file.clone(), cx);
                        }
                    }
                }
                crate::profile::ready(journey);
                this.load_more_gallery(target, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads a server gallery's next page after the last, until all are in.
    fn load_more_gallery(&mut self, target: PaneTarget, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_by_id(target.0) else { return };
        let PageData::Gallery(gallery) = &pane.page_data else { return };
        let Some(next) = gallery.next.clone() else { return };
        let (api, view, generation) = (pane.api.clone(), pane.gallery.clone(), pane.generation);

        cx.spawn(async move |this, cx| {
            let query = view.query();
            let page = cx
                .background_executor()
                .spawn(async move {
                    let mut page = api.catalog_query(&query, Some(&next))?;
                    page.next = page.next.filter(|cursor| cursor != &next);
                    Ok::<_, anyhow::Error>(page)
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(pane) = this
                    .pane_mut_by_id(target.0)
                    .filter(|pane| pane.generation == generation && pane.page == Some(Page::Gallery))
                else {
                    return;
                };
                let page = match page {
                    Ok(page) => page,
                    Err(error) => {
                        pane.listing = crate::pane::Listing::Failed(error.to_string());
                        cx.notify();
                        return;
                    }
                };
                let PageData::Gallery(shown) = &mut pane.page_data else { return };
                let gallery = Arc::make_mut(shown);
                gallery.next = page.next;
                for mut group in Gallery::group(&page.items, &gallery.months) {
                    group.start += pane.items.len();
                    if let Some(last) = gallery
                        .groups
                        .last_mut()
                        .filter(|last| (last.year, last.month) == (group.year, group.month))
                    {
                        last.len += group.len;
                        last.count = last.count.max(last.len);
                    } else {
                        gallery.groups.push(group);
                    }
                }
                gallery.durations.extend(
                    page.items
                        .iter()
                        .filter_map(|item| Some((item.file.path.clone(), item.duration_ms?))),
                );
                Arc::make_mut(&mut pane.items).extend(files(page.items));
                this.load_more_gallery(target, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows the gallery's new choice of kinds or folder.
    pub(crate) fn set_gallery_view(&mut self, target: PaneTarget, view: GalleryView, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_mut_by_id(target.0) else { return };
        if pane.gallery == view {
            return;
        }
        pane.gallery = view;
        self.load_pane(target, cx);
    }

    /// Reads again every page of `api`'s catalog that a pane shows, as after
    /// a change to its smart folders, collections or files.
    pub(crate) fn library_changed(&mut self, api: &Arc<Api>, cx: &mut Context<Self>) {
        let targets: Vec<PaneTarget> = self
            .tabs
            .iter()
            .chain(self.split_panes.values())
            .filter(|pane| pane.page.is_some() && Arc::ptr_eq(&pane.api, api))
            .map(|pane| PaneTarget(pane.id))
            .collect();
        for target in targets {
            self.load_pane(target, cx);
        }
    }

    /// A saved item was renamed (`rename`) or deleted: pages showing it
    /// take its new name, or go back to the Library.
    pub(crate) fn saved_changed(&mut self, api: &Arc<Api>, saved: &Saved, rename: Option<String>, cx: &mut Context<Self>) {
        let showing: Vec<PaneTarget> = self
            .tabs
            .iter()
            .chain(self.split_panes.values())
            .filter(|pane| Arc::ptr_eq(&pane.api, api) && matches!(&pane.page, Some(Page::Saved(shown)) if shown.id() == saved.id()))
            .map(|pane| PaneTarget(pane.id))
            .collect();
        for target in showing {
            match &rename {
                Some(name) => {
                    if let Some(pane) = self.pane_mut_by_id(target.0) {
                        pane.page = Some(Page::Saved(match saved {
                            Saved::SmartFolder { id, .. } => Saved::SmartFolder {
                                id: id.clone(),
                                name: name.clone(),
                            },
                            Saved::Collection { id, .. } => Saved::Collection {
                                id: id.clone(),
                                name: name.clone(),
                            },
                        }));
                    }
                }
                None => self.open_page(target, api.clone(), Page::Library, cx),
            }
        }
        self.library_changed(api, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, date: &str) -> Item {
        let file = FileInfo {
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            size: 1,
            is_dir: false,
            hidden: crate::api::Hidden::No,
            mod_time: None,
        };
        Item {
            date: crate::catalog::parse_wall_clock(date),
            ..Item::of_file(file)
        }
    }

    #[test]
    fn the_gallery_groups_runs_of_months_with_the_servers_counts() {
        let items = [
            item("a/1.jpg", "2026-12-26T14:03:11"),
            item("a/2.jpg", "2026-12-02T09:00:00"),
            item("a/3.jpg", "2026-11-30T23:59:59"),
        ];
        let months = [Month {
            year: 2026,
            month: 12,
            count: 214,
        }];
        let groups = Gallery::group(&items, &months);
        assert_eq!(
            groups,
            [
                Group {
                    year: 2026,
                    month: 12,
                    start: 0,
                    len: 2,
                    count: 214
                },
                Group {
                    year: 2026,
                    month: 11,
                    start: 2,
                    len: 1,
                    count: 1
                }
            ]
        );
        let gallery = gallery_of(&items, Vec::new(), Vec::new(), None);
        assert_eq!(gallery.total(), 3, "this computer counts what it listed");
    }

    #[test]
    fn a_filter_asks_for_its_kinds_in_its_folder() {
        let view = GalleryView {
            filter: MediaFilter::Videos,
            scope: Some("home/Videos".into()),
        };
        assert_eq!(view.query(), Query::media(&[Kind::Video], vec!["home/Videos".into()]));
        assert_eq!(GalleryView::default().query().kinds, [Kind::Image, Kind::Video]);
    }
}
