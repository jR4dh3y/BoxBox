//! This computer's answers to the catalog's questions: the gallery's photos
//! and videos and a smart folder's files, from the system's index where it
//! reads the folders and from a walk elsewhere; a collection's files as
//! they are now; and what bulk rename checks of each file.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::LocalFiles;
use crate::api::FileInfo;
use crate::catalog::{FolderState, Item, Kind, LibraryFolder, Query};
use crate::rename::preview::Content;

/// The most entries a walk reads for the gallery or a smart folder.
const WALK_LIMIT: usize = 200_000;

impl LocalFiles {
    /// The folders the gallery keeps to: what the system's index reads,
    /// where BoxBox shows it, else the Pictures and Videos folders.
    pub fn library_folders(&self) -> Vec<LibraryFolder> {
        let ready = |path: String, name: String| LibraryFolder { path, name, state: FolderState::Ready };
        #[cfg(any(target_os = "linux", windows))]
        if let Ok(roots) = super::index::roots() {
            let indexing = matches!(super::index::state(), super::index::State::Running { indexing: true });
            let folders: Vec<LibraryFolder> = roots
                .iter()
                .filter_map(|real| {
                    let path = self.virtual_path(real)?;
                    let name = real.file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
                    let mut folder = ready(path, name);
                    if indexing {
                        folder.state = FolderState::Indexing { seen: 0 };
                    }
                    Some(folder)
                })
                .collect();
            if !folders.is_empty() {
                return folders;
            }
        }
        ["pictures", "videos"]
            .iter()
            .filter(|place| self.mounts.iter().any(|mount| mount.point.name == **place))
            .map(|place| {
                let label = self.mounts.iter().find(|mount| mount.point.name == *place).map(|mount| mount.point.display_name().to_string()).unwrap_or_default();
                ready((*place).to_string(), label)
            })
            .collect()
    }

    /// The files `query` names, newest first by the date the gallery groups by.
    pub fn catalog_query(&self, query: &Query) -> Result<Vec<Item>> {
        let scope: Vec<String> = match query.scope.is_empty() {
            true => self.library_folders().into_iter().map(|folder| folder.path).collect(),
            false => query.scope.clone(),
        };
        let scoped = Query { scope: scope.clone(), ..query.clone() };
        let today = chrono::Local::now().date_naive();
        let mut seen = HashSet::new();
        let mut items: Vec<Item> = Vec::new();
        let has_text = !scoped.text.trim().is_empty();
        if has_text {
            // Reuse local search so saved searches keep content-only index matches
            // alongside filename matches, then apply the remaining smart-folder filters.
            let search_query = crate::search::Query::parse(&scoped.text);
            let cancel = std::sync::atomic::AtomicBool::new(false);
            for folder in &scope {
                let request = crate::search::Request { path: folder, query: &search_query, hidden: scoped.include_hidden, cancel: &cancel };
                let Ok((found, _)) = self.search(&request, &mut |_| {}) else { continue };
                items.extend(found.into_iter().filter(|file| !file.is_dir).map(Item::of_file).filter(|item| scoped.holds_filters(item, today) && seen.insert(item.file.path.clone())));
            }
        } else {
            for folder in &scope {
                let Ok((_, real)) = self.resolve_directory(folder) else { continue };
                let found = match self.indexed(&real, &scoped) {
                    Some(found) => found,
                    None => self.walk_media(folder, &real, &scoped),
                };
                items.extend(found.into_iter().filter(|item| scoped.holds(item, today) && seen.insert(item.file.path.clone())));
            }
        }
        items.sort_by(|left, right| right.date.cmp(&left.date).then_with(|| left.file.path.cmp(&right.file.path)));
        Ok(items)
    }

    /// Photos and videos the index read below `real`, with their capture
    /// dates; `None` where it does not hold the folder or the query asks
    /// for other kinds.
    #[cfg(any(target_os = "linux", windows))]
    fn indexed(&self, real: &Path, query: &Query) -> Option<Vec<Item>> {
        let media_only = !query.kinds.is_empty() && query.kinds.iter().all(|kind| matches!(kind, Kind::Image | Kind::Video));
        if !media_only || query.include_hidden || !super::index::covers(real) {
            return None;
        }
        let found = super::index::media(&[real.to_path_buf()], &query.kinds).map_err(|error| log::debug!("the index listed no media: {error:#}")).ok()?;
        Some(
            found
                .into_iter()
                .filter_map(|media| {
                    let file = self.entry_at(&media.real)?;
                    let mut item = Item::of_file(file);
                    item.kind = media.kind;
                    item.taken = media.taken;
                    item.date = media.taken.or(item.date);
                    (item.width, item.height, item.duration_ms) = (media.width, media.height, media.duration_ms);
                    Some(item)
                })
                .collect(),
        )
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn indexed(&self, _: &Path, _: &Query) -> Option<Vec<Item>> {
        None
    }

    /// The listed entry at the real path `real`, as BoxBox shows it.
    fn entry_at(&self, real: &Path) -> Option<FileInfo> {
        let path = self.virtual_entry_path(real)?;
        let item = self.stat(&path).ok()?;
        (!item.is_dir).then_some(item)
    }

    /// Files below `folder` whose names say they are of the query's kinds,
    /// dated by their modified time; hidden folders only when asked, linked
    /// folders never.
    fn walk_media(&self, folder: &str, real: &Path, query: &Query) -> Vec<Item> {
        let mut items = Vec::new();
        let mut pending: VecDeque<(PathBuf, String)> = VecDeque::from([(real.to_path_buf(), folder.to_string())]);
        let mut read = 0;
        while let Some((directory, virtual_directory)) = pending.pop_front() {
            let Ok(entries) = std::fs::read_dir(&directory) else { continue };
            #[cfg(unix)]
            let listed = super::hidden_list::names(&directory);
            for entry in entries.flatten() {
                read += 1;
                if read > WALK_LIMIT {
                    return items;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
                #[cfg(unix)]
                let hidden = name.starts_with('.') || listed.contains(&name);
                #[cfg(not(unix))]
                let hidden = name.starts_with('.');
                if hidden && !query.include_hidden {
                    continue;
                }
                let Ok(kind) = entry.file_type() else { continue };
                let path = format!("{virtual_directory}/{name}");
                if kind.is_dir() {
                    pending.push_back((entry.path(), path));
                    continue;
                }
                let guessed = Kind::of_name(&name, false);
                if !query.kinds.is_empty() && !query.kinds.contains(&guessed) {
                    continue;
                }
                if let Ok(item) = self.stat(&path) {
                    items.push(Item::of_file(item));
                }
            }
        }
        items
    }

    /// The items at `paths` as they are now, and the paths that are gone.
    pub fn items_at(&self, paths: &[String]) -> (Vec<Item>, Vec<String>) {
        let mut missing = Vec::new();
        let items = paths
            .iter()
            .filter_map(|path| match self.stat(path) {
                Ok(item) => Some(Item::of_file(item)),
                Err(_) => {
                    missing.push(path.clone());
                    None
                }
            })
            .collect();
        (items, missing)
    }

    /// What each file's first bytes are, where they say.
    pub fn content_types(&self, paths: &[String]) -> HashMap<String, Content> {
        paths
            .iter()
            .filter_map(|path| {
                let real = self.local_path(path).ok()?;
                let kind = super::sniff::sniff_file(&real)?;
                Some((path.clone(), Content { name: kind.name.to_string(), extensions: kind.extensions.iter().map(|extension| extension.to_string()).collect() }))
            })
            .collect()
    }

    /// When each photo or video was taken, read from the files.
    pub fn capture_dates(&self, paths: &[String]) -> HashMap<String, chrono::NaiveDateTime> {
        paths.iter().filter_map(|path| Some((path.clone(), super::capture::taken(&self.local_path(path).ok()?)?))).collect()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;
    use crate::catalog::DateRange;

    struct Fixture(PathBuf);

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(name: &str, files: &[&str]) -> (Fixture, LocalFiles) {
        let root = std::env::temp_dir().join(format!("boxbox-library-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"\xff\xd8\xff\xe0").unwrap();
        }
        let local = LocalFiles::with_root(root.clone()).unwrap();
        (Fixture(root), local)
    }

    #[test]
    fn a_walk_lists_media_by_name_and_keeps_out_hidden_folders() {
        let (_fixture, local) = fixture("walk", &["Pictures/a.jpg", "Pictures/trip/b.mp4", "Pictures/notes.txt", "Pictures/.thumbs/c.jpg"]);
        let query = Query::media(&[Kind::Image, Kind::Video], vec!["home/Pictures".into()]);
        let items = local.catalog_query(&query).unwrap();
        let mut paths: Vec<&str> = items.iter().map(|item| item.file.path.as_str()).collect();
        paths.sort();
        assert_eq!(paths, ["home/Pictures/a.jpg", "home/Pictures/trip/b.mp4"]);
        assert!(items.iter().all(|item| item.date.is_some()), "dated by their modified time");
        let photos = Query::media(&[Kind::Image], vec!["home/Pictures".into()]);
        assert_eq!(local.catalog_query(&photos).unwrap().len(), 1);
        let long_ago = Query { date: Some(DateRange::Between { from: None, to: chrono::NaiveDate::from_ymd_opt(2000, 1, 1) }), ..query };
        assert!(local.catalog_query(&long_ago).unwrap().is_empty());
    }

    #[test]
    fn a_collection_reads_what_is_still_there_and_rename_checks_contents() {
        let (_fixture, local) = fixture("items", &["a.png"]);
        let (items, missing) = local.items_at(&["home/a.png".into(), "home/gone.jpg".into()]);
        assert_eq!(items.len(), 1);
        assert_eq!(missing, ["home/gone.jpg"]);
        let contents = local.content_types(&["home/a.png".into()]);
        assert_eq!(contents["home/a.png"].name, "a JPEG image");
        assert!(crate::local::sniff::mismatched("a.png", &contents["home/a.png"].extensions));
    }
}
