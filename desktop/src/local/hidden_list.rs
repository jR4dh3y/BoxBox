//! A folder's `.hidden` file, whose lines name the entries file managers hide
//! without a dot: GLib reads it for Nautilus, Thunar and Nemo, KIO for Dolphin,
//! and a BoxBox server for its listings. Hide and Unhide edit it.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use anyhow::{ensure, Context as _, Result};

pub(crate) const NAME: &str = ".hidden";
/// Larger files are left alone; a full folder's names fit in it many times over.
const LIMIT: u64 = 1 << 20;

/// The names `folder`'s `.hidden` lists; none when it is missing, a link or too large.
pub(crate) fn names(folder: &Path) -> HashSet<String> {
    match read(folder) {
        Ok(Some(list)) => list.lines.into_iter().filter_map(|line| String::from_utf8(line).ok()).collect(),
        _ => HashSet::new(),
    }
}

struct List {
    /// Kept as bytes, so another app's names that are not UTF-8 survive a rewrite.
    lines: Vec<Vec<u8>>,
    mode: u32,
}

/// The file's names in order, or `None` when the folder has none. A link at its
/// name is refused rather than followed.
fn read(folder: &Path) -> Result<Option<List>> {
    let path = folder.join(NAME);
    let file = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => anyhow::bail!("{} is a link; BoxBox leaves it alone", path.display()),
        result => result.with_context(|| format!("cannot open {}", path.display()))?,
    };
    let metadata = file.metadata()?;
    ensure!(metadata.is_file() && metadata.len() <= LIMIT, "{} is not a list of names BoxBox can edit", path.display());
    let mut data = Vec::new();
    (&file).take(LIMIT + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "{} is larger than 1 MB", path.display());
    Ok(Some(List { lines: parse(&data), mode: metadata.permissions().mode() & 0o777 }))
}

/// One name per line, as GLib reads them. Blank lines name nothing, and a
/// carriage return before the line feed is dropped, so a file saved on Windows works.
fn parse(data: &[u8]) -> Vec<Vec<u8>> {
    data.split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Lists `names` in `folder`'s `.hidden`, or takes them out, keeping the other
/// lines in order. A dot name is hidden already and is not listed. The file is
/// replaced whole, so a reader never sees half of it, and removed once empty,
/// as Nautilus Hide does.
pub(crate) fn set(folder: &Path, names: &[&str], hidden: bool) -> Result<()> {
    for name in names {
        ensure!(!name.contains('\n') && !name.ends_with('\r'), "{name:?} has a line break, which .hidden cannot hold; rename it first");
    }
    let list = read(folder)?;
    let existed = list.is_some();
    let List { mut lines, mode } = list.unwrap_or(List { lines: Vec::new(), mode: 0o644 });
    let before = lines.len();
    if hidden {
        for name in names.iter().filter(|name| !name.starts_with('.')) {
            if !lines.iter().any(|line| line == name.as_bytes()) {
                lines.push(name.as_bytes().to_vec());
            }
        }
    } else {
        lines.retain(|line| !names.iter().any(|name| line == name.as_bytes()));
    }
    let path = folder.join(NAME);
    match (lines.len() == before, lines.is_empty()) {
        (true, _) => Ok(()),
        (false, true) if existed => fs::remove_file(&path).or_else(|error| if error.kind() == ErrorKind::NotFound { Ok(()) } else { Err(error) }).with_context(|| format!("cannot remove {}", path.display())),
        (false, _) => replace(folder, &lines, existed.then_some(mode)),
    }
}

fn replace(folder: &Path, lines: &[Vec<u8>], mode: Option<u32>) -> Result<()> {
    let size: usize = lines.iter().map(|line| line.len() + 1).sum();
    ensure!(size as u64 <= LIMIT, "The updated .hidden would exceed 1 MiB");
    let mut data = Vec::with_capacity(size);
    for line in lines {
        data.extend_from_slice(line);
        data.push(b'\n');
    }
    // A dot name, so the file in flight is hidden too.
    let temporary = folder.join(format!("{NAME}.boxbox-{}", std::process::id()));
    let mut file: File = OpenOptions::new().write(true).create_new(true).mode(mode.unwrap_or(0o644)).open(&temporary)?;
    let written = (|| -> std::io::Result<()> {
        file.write_all(&data)?;
        if let Some(mode) = mode {
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        file.sync_all()?;
        fs::rename(&temporary, folder.join(NAME))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written.with_context(|| format!("cannot write {}", folder.join(NAME).display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("boxbox-hidden-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn list(&self) -> Option<String> {
            fs::read_to_string(self.0.join(NAME)).ok()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hide_and_unhide_edit_the_list_and_keep_other_apps_lines() {
        let folder = Folder::new("edit");
        fs::write(folder.0.join(NAME), b"kept\r\n\n\xffbytes\nb\n").unwrap();
        fs::set_permissions(folder.0.join(NAME), fs::Permissions::from_mode(0o664)).unwrap();
        set(&folder.0, &["a", "b", ".profile"], true).unwrap();
        assert_eq!(fs::read(folder.0.join(NAME)).unwrap(), b"kept\n\xffbytes\nb\na\n");
        assert_eq!(fs::metadata(folder.0.join(NAME)).unwrap().permissions().mode() & 0o777, 0o664);
        assert_eq!(names(&folder.0), HashSet::from(["kept".to_string(), "b".to_string(), "a".to_string()]));

        set(&folder.0, &["a", "kept"], false).unwrap();
        assert_eq!(fs::read(folder.0.join(NAME)).unwrap(), b"\xffbytes\nb\n");
        // A line that is not UTF-8 names no entry BoxBox shows, so it stays.
        set(&folder.0, &["b"], false).unwrap();
        assert_eq!(fs::read(folder.0.join(NAME)).unwrap(), b"\xffbytes\n");
    }

    #[test]
    fn the_last_name_out_removes_the_file_and_nothing_to_do_writes_nothing() {
        let folder = Folder::new("empty");
        set(&folder.0, &[".profile"], true).unwrap();
        assert_eq!(folder.list(), None);
        set(&folder.0, &["a"], true).unwrap();
        assert_eq!(folder.list().as_deref(), Some("a\n"));
        set(&folder.0, &["a"], false).unwrap();
        assert_eq!(folder.list(), None);
        assert!(fs::read_dir(&folder.0).unwrap().next().is_none(), "no temporary file is left");
    }

    #[test]
    fn an_oversized_edit_leaves_the_last_valid_list_intact() {
        let folder = Folder::new("limit");
        let path = folder.0.join(NAME);
        fs::write(&path, vec![b'x'; LIMIT as usize - 3]).unwrap();
        set(&folder.0, &["a"], true).unwrap();
        let full = fs::read(&path).unwrap();
        assert_eq!(full.len() as u64, LIMIT);
        assert!(set(&folder.0, &["b"], true).is_err());
        assert_eq!(fs::read(path).unwrap(), full);
    }

    #[test]
    fn a_linked_list_is_neither_read_nor_replaced() {
        let folder = Folder::new("link");
        let target = folder.0.join("elsewhere");
        fs::write(&target, "a\n").unwrap();
        std::os::unix::fs::symlink(&target, folder.0.join(NAME)).unwrap();
        assert!(names(&folder.0).is_empty());
        assert!(set(&folder.0, &["b"], true).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "a\n");
        assert!(set(&folder.0, &["line\nbreak"], true).is_err());
    }

    #[test]
    fn a_listing_marks_what_hide_lists_and_unhide_takes_back() {
        let folder = Folder::new("local");
        fs::create_dir(folder.0.join("Documents")).unwrap();
        fs::write(folder.0.join("notes.txt"), "x").unwrap();
        let local = crate::local::LocalFiles::with_root(folder.0.clone()).unwrap();
        let marked = |local: &crate::local::LocalFiles| {
            let mut names: Vec<String> = local.list("home").unwrap().into_iter().filter(|item| item.can_unhide()).map(|item| item.name).collect();
            names.sort();
            names
        };
        local.set_hidden(&["home/notes.txt".into(), "home/Documents".into()], true).unwrap();
        assert_eq!(marked(&local), ["Documents", "notes.txt"]);
        local.set_hidden(&["home/notes.txt".into()], false).unwrap();
        assert_eq!(marked(&local), ["Documents"]);
        // A drive has no folder to be listed in.
        assert!(local.set_hidden(&["home".into()], true).is_err());
    }
}
