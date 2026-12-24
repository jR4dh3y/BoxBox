//! What a folder holds, drawn inside its tile as Windows shows a folder's
//! contents: when subfolders exist alongside files, the first slot shows a
//! subfolder and the remaining slots show files (pictures and videos first).
//! An empty folder stays plain.
//!
//! Read on the thumbnail threads and cached by the folder's modified time, which
//! changes when an entry is added to it or removed from it. Editing a picture in
//! place does not change it, so a folder listed again reads its preview again,
//! showing the one it has until then.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui::Context;

use super::favorites::FavoriteProvider;
use super::operations::PaneTarget;
use super::thumbnails::has_inline_thumbnail;
use super::Workspace;
use crate::api::{Api, FileInfo};

/// The items drawn inside a folder.
pub(crate) const SHOWN: usize = 3;
/// The entries read to choose them, so a huge folder costs no more than a small one.
const SCANNED: usize = 64;
/// More folders than a screen of tiles shows; past it the cache starts again.
const CAPACITY: usize = 1024;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct PeekKey {
    provider: FavoriteProvider,
    path: String,
    mod_time: Option<i64>,
    show_hidden: bool,
}

#[derive(Default)]
pub(crate) struct FolderPeeks {
    peeks: HashMap<PeekKey, Vec<FileInfo>>,
    pending: HashSet<PeekKey>,
    /// Read since a listing last loaded.
    fresh: HashSet<PeekKey>,
}

impl FolderPeeks {
    pub fn clear(&mut self) {
        self.peeks.clear();
        self.pending.clear();
        self.fresh.clear();
    }

    /// A listing loaded: the previews it shows are read again when drawn.
    pub fn revalidate(&mut self) {
        self.fresh.clear();
    }
}

/// The same items, unchanged since read.
fn same(a: &[FileInfo], b: &[FileInfo]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.path == b.path && a.is_dir == b.is_dir && a.mod_time == b.mod_time && a.size == b.size)
}

fn sort_dir_names(dirs: &mut [String]) {
    dirs.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
}

fn sort_file_names(files: &mut [String]) {
    files.sort_by(|a, b| {
        (!has_inline_thumbnail(a))
            .cmp(&!has_inline_thumbnail(b))
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
            .then_with(|| a.cmp(b))
    });
}

/// Picks up to `SHOWN` preview items: reserves the first slot for a subfolder
/// when any exist, fills the rest with files, and tops up with more subfolders
/// if fewer files are available.
fn fill_preview_slots<T>(mut dirs: impl Iterator<Item = T>, files: impl Iterator<Item = T>) -> Vec<T> {
    let mut selected = Vec::with_capacity(SHOWN);
    selected.extend(dirs.next());
    selected.extend(files.take(SHOWN - selected.len()));
    if selected.len() < SHOWN {
        selected.extend(dirs.take(SHOWN - selected.len()));
    }
    selected
}

/// Up to `SHOWN` items of `folder`: a subfolder first when present, then files
/// with pictures and videos first, then by name, leaving out hidden ones as
/// the folder's listing does.
fn read(api: &Api, folder: &str, show_hidden: bool) -> Result<Vec<FileInfo>> {
    let real = api.local_path(folder)?.context("not a local folder")?;
    #[cfg(unix)]
    let listed = if show_hidden { Default::default() } else { crate::local::hidden_list::names(&real) };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(real)?.flatten().take(SCANNED) {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        #[cfg(unix)]
        if listed.contains(&name) {
            continue;
        }
        let is_dir = match entry.file_type() {
            Ok(ft) if ft.is_dir() => true,
            Ok(ft) if ft.is_symlink() => api
                .stat(&format!("{folder}/{name}"))
                .is_ok_and(|item| item.is_dir),
            _ => false,
        };
        if is_dir {
            dirs.push(name);
        } else {
            files.push(name);
        }
    }
    sort_dir_names(&mut dirs);
    sort_file_names(&mut files);
    let stat_visible = |name: String| {
        api.stat(&format!("{folder}/{name}"))
            .ok()
            .filter(|item| show_hidden || !item.is_hidden())
    };
    let dir_items = dirs.into_iter().filter_map(stat_visible).filter(|item| item.is_dir);
    let file_items = files.into_iter().filter_map(stat_visible);
    Ok(fill_preview_slots(dir_items, file_items))
}

impl Workspace {
    /// Previews draw on BoxBox's folder; the desktop's icon theme keeps its own folders.
    pub(crate) fn folder_previews_shown(&self) -> bool {
        self.preferences.folder_previews && self.preferences.file_icons != super::IconStyle::System
    }

    fn peek_key(&self, api: &Api, folder: &FileInfo) -> PeekKey {
        PeekKey {
            provider: FavoriteProvider::for_api(api),
            path: folder.path.clone(),
            mod_time: folder.mod_time,
            show_hidden: self.preferences.show_hidden_files,
        }
    }

    /// The items to draw inside `folder`'s tile, once they are read; empty for an empty folder.
    pub(crate) fn folder_peek(&self, api: &Api, folder: &FileInfo) -> Option<&[FileInfo]> {
        self.folder_peeks.peeks.get(&self.peek_key(api, folder)).map(Vec::as_slice)
    }

    /// Reads what a local folder holds, unless it is known or being read, and asks
    /// for the thumbnails of what it shows.
    pub(crate) fn request_folder_peek(&mut self, target: PaneTarget, folder: &FileInfo, cx: &mut Context<Self>) {
        if !self.folder_previews_shown() {
            return;
        }
        let Some(api) = self.pane_by_id(target.0).map(|pane| pane.api.clone()).filter(|api| api.is_local() && folder.is_dir) else { return };
        let key = self.peek_key(&api, folder);
        if let Some(items) = self.folder_peeks.peeks.get(&key).cloned() {
            let icon_size = self.grid_metrics().peek_icon();
            for item in items {
                if !item.is_dir {
                    self.request_thumbnail(target, item.clone(), cx);
                }
                if item.is_dir || self.thumbnail(&api, &item).is_none() {
                    self.request_item_icon(&api, &item, icon_size, cx);
                }
            }
            if self.folder_peeks.fresh.contains(&key) {
                return;
            }
        }
        if !self.folder_peeks.pending.insert(key.clone()) {
            return;
        }
        let (path, show_hidden, reader) = (folder.path.clone(), key.show_hidden, Arc::clone(&api));
        let read = crate::thumbnail_queue::render(move || read(&reader, &path, show_hidden));
        cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |this, cx| {
                // A cleared cache no longer waits for it.
                if !this.folder_peeks.pending.remove(&key) {
                    return;
                }
                let peeks = &mut this.folder_peeks;
                match result {
                    Some(Ok(items)) => {
                        peeks.fresh.insert(key.clone());
                        if peeks.peeks.get(&key).is_some_and(|known| same(known, &items)) {
                            return;
                        }
                        if peeks.peeks.len() >= CAPACITY {
                            peeks.peeks.clear();
                            peeks.fresh.clear();
                        }
                        peeks.peeks.insert(key, items);
                        cx.notify();
                    }
                    // Unreadable: drawn as a plain folder, or as it last was.
                    Some(Err(_)) => {
                        peeks.fresh.insert(key.clone());
                        peeks.peeks.entry(key).or_default();
                    }
                    // Dropped from the queue: asked again when drawn.
                    None => {}
                }
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(dirs: &[&str], files: &[&str]) -> Vec<String> {
        let mut dirs: Vec<String> = dirs.iter().map(|s| (*s).to_string()).collect();
        let mut files: Vec<String> = files.iter().map(|s| (*s).to_string()).collect();
        sort_dir_names(&mut dirs);
        sort_file_names(&mut files);
        fill_preview_slots(dirs.into_iter(), files.into_iter())
    }

    #[test]
    fn reserves_first_slot_for_subfolder_then_fills_with_files() {
        assert_eq!(
            pick(&["zeta", "Alpha"], &["notes.md", "photo.png", "clip.mp4", "a.txt"]),
            vec!["Alpha", "clip.mp4", "photo.png"]
        );
    }

    #[test]
    fn fills_remaining_slots_with_extra_subfolders_when_files_are_scarce() {
        assert_eq!(
            pick(&["c_dir", "a_dir", "b_dir"], &["readme.md"]),
            vec!["a_dir", "readme.md", "b_dir"]
        );
    }

    #[test]
    fn shows_only_files_pictures_first_when_no_subfolders_exist() {
        assert_eq!(
            pick(&[], &["readme.md", "z.jpg", "b.png", "a.txt"]),
            vec!["b.png", "z.jpg", "a.txt"]
        );
    }

    #[test]
    fn shows_only_subfolders_sorted_by_name_when_no_files_exist() {
        assert_eq!(
            pick(&["docs", "Assets", "src", "tests"], &[]),
            vec!["Assets", "docs", "src"]
        );
    }

    #[test]
    fn empty_folder_produces_no_preview_slots() {
        assert!(pick(&[], &[]).is_empty());
    }

    #[test]
    fn read_picks_visible_subfolder_first_and_then_files() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("boxbox-folder-peek-{}-{stamp}", std::process::id()));
        let folder = root.join("project");
        std::fs::create_dir_all(folder.join("sub_b")).unwrap();
        std::fs::create_dir_all(folder.join("sub_a")).unwrap();
        std::fs::create_dir_all(folder.join(".hidden_dir")).unwrap();
        std::fs::write(folder.join("notes.md"), b"# Notes").unwrap();
        std::fs::write(folder.join("cover.png"), b"png").unwrap();
        std::fs::write(folder.join(".secret.png"), b"png").unwrap();

        let api = Api::local_with_root(root.clone()).unwrap();
        let names = |show_hidden: bool| -> Vec<(String, bool)> {
            read(&api, "home/project", show_hidden)
                .unwrap()
                .into_iter()
                .map(|item| (item.name, item.is_dir))
                .collect()
        };

        assert_eq!(
            names(false),
            vec![
                ("sub_a".to_string(), true),
                ("cover.png".to_string(), false),
                ("notes.md".to_string(), false),
            ]
        );
        assert_eq!(
            names(true),
            vec![
                (".hidden_dir".to_string(), true),
                (".secret.png".to_string(), false),
                ("cover.png".to_string(), false),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn read_does_not_reserve_subfolder_slot_for_external_dir_symlink() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir().join(format!("boxbox-folder-peek-symlink-{}-{stamp}", std::process::id()));
        let outside = base.join("outside");
        let root = base.join("mount");
        let folder = root.join("project");
        let inside_target = root.join("inside_target");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&inside_target).unwrap();
        std::fs::create_dir_all(folder.join("sub_b")).unwrap();
        std::fs::write(folder.join("cover.png"), b"png").unwrap();
        std::fs::write(folder.join("notes.md"), b"# Notes").unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("aaa_external")).unwrap();

        let api = Api::local_with_root(root.clone()).unwrap();
        let names = || -> Vec<(String, bool)> {
            read(&api, "home/project", false)
                .unwrap()
                .into_iter()
                .map(|item| (item.name, item.is_dir))
                .collect()
        };

        assert_eq!(
            names(),
            vec![
                ("sub_b".to_string(), true),
                ("cover.png".to_string(), false),
                ("aaa_external".to_string(), false),
            ]
        );

        std::os::unix::fs::symlink(&inside_target, folder.join("aaa_internal")).unwrap();
        assert_eq!(
            names(),
            vec![
                ("aaa_internal".to_string(), true),
                ("cover.png".to_string(), false),
                ("aaa_external".to_string(), false),
            ]
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
