//! Searching local folders by name: a breadth-first walk, so near results come
//! first, that reports its best matches while it runs and stops when told to.

#[cfg(not(target_os = "linux"))]
use std::collections::VecDeque;
#[cfg(any(test, not(target_os = "linux")))]
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};

use super::{skip_search_directory, LocalFiles, Mount};
use crate::api::FileInfo;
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
}

impl LocalFiles {
    /// Keeps the best matches, inspects those not yet inspected, and returns them.
    /// An entry gone since it was read is dropped.
    fn best_items(&self, mount: &Mount, found: &mut Vec<Found>) -> Vec<FileInfo> {
        best_by(found, |found| &found.hit);
        found.retain_mut(|found| {
            if !found.inspected {
                let Ok(item) = self.info_for_path(mount, &found.parent, &found.real) else { return false };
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
    /// hidden folders are entered only when hidden files are shown.
    pub fn search(&self, request: &Request, progress: &mut dyn FnMut(Vec<FileInfo>)) -> Result<Vec<FileInfo>> {
        let (mount, start) = self.resolve_directory(request.path)?;
        #[cfg(target_os = "linux")]
        {
            return self.search_linux(&mount, start, request, progress);
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut hits: Vec<Found> = Vec::new();
            let mut pending = VecDeque::from([(start.clone(), request.path.to_owned(), 0usize)]);
            let (mut reported, mut unreported) = (Instant::now(), false);
            let mut lower_scratch = String::with_capacity(128);
            let mut chars_scratch = Vec::new();
            while let Some((directory, virtual_directory, depth)) = pending.pop_front() {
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
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else { continue };
                    if !request.hidden && name.starts_with('.') {
                        continue;
                    }
                    #[cfg(windows)]
                    if !request.hidden && entry.metadata().is_ok_and(|metadata| super::hidden_attribute(&metadata)) {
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
                        let item = FileInfo { name: name.to_owned(), path: virtual_path.clone(), size: 0, is_dir: is_folder, hidden: false, mod_time: None };
                        hits.push(Found { hit: Hit { item, rank, depth }, real: path.clone(), parent: virtual_directory.clone(), inspected: false });
                        unreported = true;
                    }
                    if is_folder && !skip_search_directory(&mount, &path) {
                        pending.push_back((path, virtual_path, depth + 1));
                    }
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

    #[cfg(target_os = "linux")]
    fn search_linux(
        &self,
        mount: &Mount,
        start: PathBuf,
        request: &Request,
        progress: &mut dyn FnMut(Vec<FileInfo>),
    ) -> Result<Vec<FileInfo>> {
        use std::ffi::CString;
        use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
        use std::os::unix::ffi::OsStrExt as _;

        fn scan_one_dir(
            mount: &Mount,
            directory: &std::path::Path,
            virtual_directory: &str,
            depth: usize,
            request: &Request,
            buf: &mut [u64],
            lower_scratch: &mut String,
            chars_scratch: &mut Vec<char>,
            hits_out: &mut Vec<Found>,
            next_dirs: &mut Vec<(PathBuf, String, usize)>,
        ) -> std::io::Result<()> {
            let Ok(c_dir) = CString::new(directory.as_os_str().as_bytes()) else {
                return Ok(());
            };
            // SAFETY: `c_dir` is NUL-terminated.
            let raw_fd = unsafe {
                libc::open(
                    c_dir.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
                )
            };
            if raw_fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: `raw_fd` is owned exclusively here.
            let dir_fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
            let fd = dir_fd.as_raw_fd();

            loop {
                if request.cancel.load(Ordering::Relaxed) {
                    break;
                }
                // SAFETY: `fd` is open and `buf` is writable for `buf.len() * 8` bytes.
                let n = unsafe {
                    libc::syscall(
                        libc::SYS_getdents64,
                        fd,
                        buf.as_mut_ptr(),
                        buf.len() * std::mem::size_of::<u64>(),
                    )
                };
                if n <= 0 {
                    break;
                }
                // SAFETY: kernel wrote `n` bytes into `buf`.
                let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n as usize) };
                let mut pos = 0usize;
                while pos + 19 <= bytes.len() {
                    let reclen = u16::from_ne_bytes([bytes[pos + 16], bytes[pos + 17]]) as usize;
                    if reclen < 19 || pos + reclen > bytes.len() {
                        break;
                    }
                    let d_type = bytes[pos + 18];
                    let name_slice = &bytes[pos + 19..pos + reclen];
                    let nul = name_slice.iter().position(|&b| b == 0).unwrap_or(name_slice.len());
                    let raw_name = &name_slice[..nul];
                    pos += reclen;
                    if raw_name == b"." || raw_name == b".." || raw_name.is_empty() {
                        continue;
                    }
                    if !request.hidden && raw_name[0] == b'.' {
                        continue;
                    }
                    let Ok(name) = std::str::from_utf8(raw_name) else {
                        continue;
                    };
                    let is_folder = match d_type {
                        libc::DT_DIR => true,
                        libc::DT_UNKNOWN => {
                            let mut st: libc::stat = unsafe { std::mem::zeroed() };
                            let rc = unsafe {
                                libc::fstatat(
                                    fd,
                                    name_slice.as_ptr().cast::<libc::c_char>(),
                                    &mut st,
                                    libc::AT_SYMLINK_NOFOLLOW,
                                )
                            };
                            rc == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFDIR
                        }
                        _ => false,
                    };
                    let rank = request.query.rank_with_scratch(name, lower_scratch, chars_scratch);
                    if rank.is_none() && !is_folder {
                        continue;
                    }
                    let path = directory.join(name);
                    let mut virtual_path = String::with_capacity(virtual_directory.len() + 1 + name.len());
                    virtual_path.push_str(virtual_directory);
                    virtual_path.push('/');
                    virtual_path.push_str(name);
                    if let Some(rank) = rank {
                        let item = FileInfo {
                            name: name.to_owned(),
                            path: virtual_path.clone(),
                            size: 0,
                            is_dir: is_folder,
                            hidden: false,
                            mod_time: None,
                        };
                        hits_out.push(Found {
                            hit: Hit { item, rank, depth },
                            real: path.clone(),
                            parent: virtual_directory.to_owned(),
                            inspected: false,
                        });
                    }
                    if is_folder && !skip_search_directory(mount, &path) {
                        next_dirs.push((path, virtual_path, depth + 1));
                    }
                }
            }
            Ok(())
        }

        let mut hits: Vec<Found> = Vec::new();
        let mut frontier: Vec<(PathBuf, String, usize)> = vec![(start.clone(), request.path.to_owned(), 0)];
        let (mut reported, mut unreported) = (Instant::now(), false);
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4));
        let mut buf = vec![0u64; 8192];
        let mut lower_scratch = String::with_capacity(128);
        let mut chars_scratch = Vec::new();

        while !frontier.is_empty() && !request.cancel.load(Ordering::Relaxed) {
            let mut next_frontier: Vec<(PathBuf, String, usize)> = Vec::new();
            if frontier.len() >= 8 && threads >= 2 {
                let batch_limit = frontier.len().min(64);
                let batch: Vec<_> = frontier.drain(..batch_limit).collect();
                let chunk = batch.len().div_ceil(threads);
                let results: Vec<(Vec<Found>, Vec<(PathBuf, String, usize)>)> = std::thread::scope(|scope| {
                    let workers: Vec<_> = batch
                        .chunks(chunk)
                        .map(|part| {
                            scope.spawn(move || {
                                let mut w_buf = vec![0u64; 8192];
                                let mut w_lower = String::with_capacity(128);
                                let mut w_chars = Vec::new();
                                let mut w_hits = Vec::new();
                                let mut w_next = Vec::new();
                                for (dir, vdir, depth) in part {
                                    if request.cancel.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    let _ = scan_one_dir(
                                        mount,
                                        dir,
                                        vdir,
                                        *depth,
                                        request,
                                        &mut w_buf,
                                        &mut w_lower,
                                        &mut w_chars,
                                        &mut w_hits,
                                        &mut w_next,
                                    );
                                }
                                (w_hits, w_next)
                            })
                        })
                        .collect();
                    workers.into_iter().filter_map(|w| w.join().ok()).collect()
                });
                for (w_hits, w_next) in results {
                    if !w_hits.is_empty() {
                        unreported = true;
                        hits.extend(w_hits);
                    }
                    next_frontier.extend(w_next);
                }
                if !frontier.is_empty() {
                    frontier.extend(next_frontier);
                } else {
                    frontier = next_frontier;
                }
            } else {
                let mut rest = Vec::new();
                for (dir, vdir, depth) in frontier.drain(..) {
                    if request.cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let before = hits.len();
                    if let Err(error) = scan_one_dir(
                        mount,
                        &dir,
                        &vdir,
                        depth,
                        request,
                        &mut buf,
                        &mut lower_scratch,
                        &mut chars_scratch,
                        &mut hits,
                        &mut rest,
                    ) {
                        if dir == start {
                            return Err(error).with_context(|| format!("cannot search {}", request.path));
                        }
                    }
                    if hits.len() > before {
                        unreported = true;
                    }
                    if hits.len() > LIMIT * 2 {
                        prune_by(&mut hits, |found| &found.hit);
                    }
                    if unreported && reported.elapsed() >= REPORT_EVERY {
                        progress(self.best_items(mount, &mut hits));
                        (reported, unreported) = (Instant::now(), false);
                    }
                }
                frontier = rest;
            }
            if hits.len() > LIMIT * 2 {
                prune_by(&mut hits, |found| &found.hit);
            }
            if unreported && reported.elapsed() >= REPORT_EVERY {
                progress(self.best_items(mount, &mut hits));
                (reported, unreported) = (Instant::now(), false);
            }
        }
        Ok(self.best_items(mount, &mut hits))
    }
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
