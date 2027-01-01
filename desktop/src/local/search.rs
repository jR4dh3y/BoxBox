//! Searching local folders by name: a breadth-first walk, so near results come
//! first, that reports its best matches while it runs and stops when told to.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};

use super::{skip_search_directory, LocalFiles, Mount};
use crate::api::{FileInfo, Hidden};
use crate::search::{best_by, prune_by, Hit, Request, LIMIT};

/// How often the matches so far are shown while the walk goes on.
const REPORT_EVERY: Duration = Duration::from_millis(150);

/// A matching name. Ranking needs only the name and the depth, so the entry is
/// inspected once it is among the best: "file1" in a folder of 20,000 matched
/// 11,111 names, and inspecting each took most of the search.
struct Found {
    /// Until `inspected`, holds the name, path and folder flag only.
    hit: Hit,
    real: PathBuf,
    parent: String,
    inspected: bool,
    /// How it is hidden beyond what inspecting the entry alone tells: inside a
    /// hidden folder, or named in its folder's `.hidden`.
    mark: Hidden,
}

/// A folder to search, with whether a hidden folder holds it.
type Pending = (PathBuf, String, usize, bool);

impl LocalFiles {
    /// Keeps the best matches, inspects those not yet inspected, and returns them.
    /// An entry gone since it was read is dropped.
    fn best_items(&self, mount: &Mount, found: &mut Vec<Found>) -> Vec<FileInfo> {
        best_by(found, |found| &found.hit);
        found.retain_mut(|found| {
            if !found.inspected {
                let Ok(mut item) = self.info_for_path(mount, &found.parent, &found.real) else { return false };
                if found.mark != Hidden::No {
                    item.hidden = found.mark;
                }
                (found.hit.item, found.inspected) = (item, true);
            }
            true
        });
        found.iter().map(|found| found.hit.item.clone()).collect()
    }

    /// The best matches below `request.path`, best first. `progress` receives the
    /// matches so far, in the same order, while the walk runs.
    ///
    /// Names are matched from the directory entry alone; only the best are inspected.
    /// Linked folders are not entered, which also keeps the walk free of loops, and
    /// hidden folders are entered only when hidden files are shown. Then what they
    /// hold is marked `Hidden::Inside`.
    pub fn search(&self, request: &Request, progress: &mut dyn FnMut(Vec<FileInfo>)) -> Result<Vec<FileInfo>> {
        let (mount, start) = self.resolve_directory(request.path)?;
        let mut hits: Vec<Found> = Vec::new();
        let mut pending: VecDeque<Pending> = VecDeque::from([(start.clone(), request.path.to_owned(), 0usize, false)]);
        let (mut reported, mut unreported) = (Instant::now(), false);
        let mut lower_scratch = String::with_capacity(128);
        let mut chars_scratch = Vec::new();
        while let Some((directory, virtual_directory, depth, inside)) = pending.pop_front() {
            if request.cancel.load(Ordering::Relaxed) {
                break;
            }
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) if directory == start => {
                    return Err(error).with_context(|| format!("cannot search {}", request.path));
                }
                // A folder this user cannot read hides its contents, not the search.
                Err(_) => continue,
            };
            // What this folder adds, which its `.hidden` applies to once the folder is read:
            // the file may come after the names it lists.
            #[cfg(unix)]
            let (first_hit, first_folder, mut has_list) = (hits.len(), pending.len(), false);
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                #[cfg(unix)]
                {
                    has_list |= name == super::hidden_list::NAME;
                }
                // On Windows the folder listing already holds the attributes.
                #[cfg(windows)]
                let hidden = name.starts_with('.') || entry.metadata().is_ok_and(|metadata| super::hidden_attribute(&metadata) != Hidden::No);
                #[cfg(not(windows))]
                let hidden = name.starts_with('.');
                if !request.hidden && hidden {
                    continue;
                }
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                let rank = request.query.rank_with_scratch(name, &mut lower_scratch, &mut chars_scratch);
                if rank.is_none() && !is_folder {
                    continue;
                }
                let path = entry.path();
                let mut virtual_path = String::with_capacity(virtual_directory.len() + 1 + name.len());
                virtual_path.push_str(&virtual_directory);
                virtual_path.push('/');
                virtual_path.push_str(name);
                if let Some(rank) = rank {
                    let item = FileInfo { name: name.to_owned(), path: virtual_path.clone(), size: 0, is_dir: is_folder, hidden: Hidden::No, mod_time: None };
                    let mark = if inside { Hidden::Inside } else { Hidden::No };
                    hits.push(Found { hit: Hit { item, rank, depth }, real: path.clone(), parent: virtual_directory.clone(), inspected: false, mark });
                    unreported = true;
                }
                if is_folder && !skip_search_directory(&mount, &path) {
                    pending.push_back((path, virtual_path, depth + 1, inside || hidden));
                }
            }
            #[cfg(unix)]
            if has_list {
                apply_hidden_list(&directory, request.hidden, &mut hits, first_hit, &mut pending, first_folder);
            }
            // Past the limit only better matches matter; keep memory bounded in O(N).
            if hits.len() > LIMIT * 2 {
                prune_by(&mut hits, |found| &found.hit);
            }
            if unreported && reported.elapsed() >= REPORT_EVERY {
                progress(self.best_items(&mount, &mut hits));
                (reported, unreported) = (Instant::now(), false);
            }
        }
        Ok(self.best_items(&mount, &mut hits))
    }
}

/// Applies `directory`'s `.hidden` to the matches and folders it added, from
/// `first_hit` and `first_folder` on: leaves out what it names unless hidden
/// files are shown, and marks it otherwise.
#[cfg(unix)]
fn apply_hidden_list(directory: &std::path::Path, shown: bool, hits: &mut Vec<Found>, first_hit: usize, pending: &mut VecDeque<Pending>, first_folder: usize) {
    let listed = super::hidden_list::names(directory);
    if listed.is_empty() {
        return;
    }
    let named = |virtual_path: &str| virtual_path.rsplit_once('/').is_some_and(|(_, name)| listed.contains(name));
    if shown {
        for found in &mut hits[first_hit..] {
            if found.mark == Hidden::No && listed.contains(&found.hit.item.name) {
                found.mark = Hidden::Marked;
            }
        }
        for (_, virtual_path, _, inside) in pending.range_mut(first_folder..) {
            *inside |= named(virtual_path);
        }
        return;
    }
    let kept: Vec<Found> = hits.drain(first_hit..).filter(|found| !listed.contains(&found.hit.item.name)).collect();
    hits.extend(kept);
    let kept: Vec<Pending> = pending.drain(first_folder..).filter(|(_, virtual_path, ..)| !named(virtual_path)).collect();
    pending.extend(kept);
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::search::Query;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str, files: &[&str]) -> (Self, LocalFiles) {
            let root = std::env::temp_dir().join(format!("boxbox-search-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "x").unwrap();
            }
            let local = LocalFiles::with_root(root.clone()).unwrap();
            (Self(root), local)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn find(local: &LocalFiles, path: &str, query: &str, hidden: bool) -> Vec<String> {
        let (query, cancel) = (Query::parse(query), AtomicBool::new(false));
        let request = Request { path, query: &query, hidden, cancel: &cancel };
        local.search(&request, &mut |_| {}).unwrap().into_iter().map(|item| item.path).collect()
    }

    #[test]
    fn nested_matches_come_best_then_nearest() {
        let (_fixture, local) = Fixture::new("rank", &["deep/a/b/notes.txt", "my notes.md", "notes/readme.md", "other/keynotes.pdf", "plain.txt"]);
        assert_eq!(find(&local, "home", "notes", false), ["home/notes", "home/deep/a/b/notes.txt", "home/my notes.md", "home/other/keynotes.pdf"]);
        assert_eq!(find(&local, "home/deep", "NOTES", false), ["home/deep/a/b/notes.txt"]);
        assert_eq!(find(&local, "home", "*.md", false), ["home/my notes.md", "home/notes/readme.md"]);
        assert!(find(&local, "home", "missing", false).is_empty());
    }

    #[test]
    fn hidden_folders_are_searched_only_when_shown() {
        let (_fixture, local) = Fixture::new("hidden", &[".cache/report.tmp", ".report", "docs/report.pdf"]);
        assert_eq!(find(&local, "home", "report", false), ["home/docs/report.pdf"]);
        // Exact names lead, by name when equally deep; `.report` only holds the word.
        assert_eq!(find(&local, "home", "report", true), ["home/docs/report.pdf", "home/.cache/report.tmp", "home/.report"]);
    }

    #[test]
    fn what_a_folders_hidden_list_names_is_hidden_from_search_too() {
        let (fixture, local) = Fixture::new("listed", &["kept/report.tmp", "docs/report.pdf", "docs/report.txt"]);
        fs::write(fixture.0.join(".hidden"), "kept\n").unwrap();
        fs::write(fixture.0.join("docs/.hidden"), "report.txt\n").unwrap();
        assert_eq!(find(&local, "home", "report", false), ["home/docs/report.pdf"]);
        let (query, cancel) = (Query::parse("report"), AtomicBool::new(false));
        let request = Request { path: "home", query: &query, hidden: true, cancel: &cancel };
        let found = local.search(&request, &mut |_| {}).unwrap();
        let marked: Vec<&str> = found.iter().filter(|item| item.can_unhide()).map(|item| item.path.as_str()).collect();
        assert_eq!(marked, ["home/docs/report.txt"]);
        assert_eq!(found.len(), 3);
        // What a hidden folder holds hides with it, and Unhide leaves it alone.
        let held = found.iter().find(|item| item.path == "home/kept/report.tmp").unwrap();
        assert_eq!(held.hidden, Hidden::Inside);
    }

    #[test]
    fn what_a_dot_folder_holds_is_marked_when_shown() {
        let (_fixture, local) = Fixture::new("inside", &[".cache/deep/report.tmp", "docs/report.pdf"]);
        let (query, cancel) = (Query::parse("report"), AtomicBool::new(false));
        let request = Request { path: "home", query: &query, hidden: true, cancel: &cancel };
        let found = local.search(&request, &mut |_| {}).unwrap();
        let marks: Vec<(&str, Hidden)> = found.iter().map(|item| (item.path.as_str(), item.hidden)).collect();
        assert_eq!(marks, [("home/docs/report.pdf", Hidden::No), ("home/.cache/deep/report.tmp", Hidden::Inside)]);
    }

    #[test]
    fn a_linked_folder_is_found_but_not_entered() {
        let (fixture, local) = Fixture::new("links", &["real/target.txt"]);
        std::os::unix::fs::symlink(fixture.0.join("real"), fixture.0.join("real-link")).unwrap();
        std::os::unix::fs::symlink(&fixture.0, fixture.0.join("real/loop")).unwrap();
        assert_eq!(find(&local, "home", "target", false), ["home/real/target.txt"]);
        assert_eq!(find(&local, "home", "real", false), ["home/real", "home/real-link"]);
    }

    #[test]
    fn results_carry_what_a_listing_gives() {
        let (fixture, local) = Fixture::new("details", &["real/notes.txt"]);
        std::os::unix::fs::symlink(fixture.0.join("real"), fixture.0.join("notes-link")).unwrap();
        let (query, cancel) = (Query::parse("notes"), AtomicBool::new(false));
        let request = Request { path: "home", query: &query, hidden: false, cancel: &cancel };
        let found = local.search(&request, &mut |_| {}).unwrap();
        let listed = local.list("home/real").unwrap();
        let file = found.iter().find(|item| item.path == "home/real/notes.txt").unwrap();
        assert_eq!((file.size, file.is_dir, file.mod_time), (listed[0].size, false, listed[0].mod_time));
        assert!(file.mod_time.is_some());
        assert!(found.iter().find(|item| item.path == "home/notes-link").unwrap().is_dir);
    }

    #[test]
    fn a_cancelled_search_stops_and_a_missing_folder_fails() {
        let (_fixture, local) = Fixture::new("cancel", &["a/one.txt", "a/b/one.txt"]);
        let (query, cancel) = (Query::parse("one"), AtomicBool::new(true));
        let request = Request { path: "home", query: &query, hidden: false, cancel: &cancel };
        assert!(local.search(&request, &mut |_| {}).unwrap().is_empty());
        let request = Request { path: "home/nowhere", cancel: &AtomicBool::new(false), ..request };
        assert!(local.search(&request, &mut |_| {}).is_err());
    }
}
