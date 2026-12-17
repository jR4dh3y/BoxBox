//! What Quick Look shows for a file, worked out and loaded off the UI thread:
//! the file itself where the app can draw its type, else the system's
//! thumbnail of it, else its icon.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context as _, Result};

use super::pdf::Document;
use super::picture::{self, Picture};
use super::player::Player;
use super::text::{self, Text};
use crate::api::{Api, FileInfo};
use crate::format::Kind;

/// Files on a server are copied here to be shown; past this they are not.
const REMOTE_LIMIT: u64 = 256 << 20;
/// The edge asked of a system thumbnailer drawing a picture the app cannot read.
#[cfg(target_os = "linux")]
const SYSTEM_DRAWING_EDGE: u32 = 1024;
const POSTER_EDGE: u32 = 512;

/// The item a preview shows, the pane it follows and where it is in the pane.
#[derive(Clone)]
pub(crate) struct Subject {
    pub(crate) pane: usize,
    pub(crate) index: usize,
    pub(crate) api: Arc<Api>,
    pub(crate) item: FileInfo,
}

impl Subject {
    /// The same file, unchanged: a new listing of it keeps the preview.
    pub(crate) fn same(&self, other: &Subject) -> bool {
        Arc::ptr_eq(&self.api, &other.api) && self.item.path == other.item.path && self.item.mod_time == other.item.mod_time && self.item.size == other.item.size
    }
}

/// A picture to show, and its frosted copy for behind the controls.
pub(crate) struct Shown {
    pub(crate) picture: Picture,
    pub(crate) ambient: image::RgbaImage,
}

impl Shown {
    pub(crate) fn new(picture: Picture) -> Self {
        let ambient = picture::ambient(picture.frames[0].buffer());
        Self { picture, ambient }
    }
}

pub(crate) enum Loaded {
    Picture(Shown),
    Text(Text),
    /// The document and its first page.
    Pdf(Document, image::Frame),
    /// Audio has no frames; its poster is its cover or waveform.
    Media(Player, Option<Shown>),
    Folder,
    /// No preview of the file itself: its thumbnail when the system has one, and why.
    Other { poster: Option<Shown>, note: Option<String> },
}

/// A server file's private copy, removed with the preview that shows it.
pub(crate) struct Staged(PathBuf);

impl Drop for Staged {
    /// Off the thread that let it go, which may be the UI's.
    fn drop(&mut self) {
        let folder = std::mem::take(&mut self.0);
        std::thread::spawn(move || {
            let _ = std::fs::remove_dir_all(folder);
        });
    }
}

pub(crate) struct Load {
    pub(crate) loaded: Loaded,
    pub(crate) _staged: Option<Staged>,
}

/// How a preview loads: the width its first PDF page is drawn at, the
/// largest picture it keeps, and the device pixels video frames are scaled to fit.
#[derive(Clone, Copy)]
pub(crate) struct Room {
    pub(crate) page_width: u32,
    /// Pictures are scaled down to fit this many pixels each way.
    pub(crate) picture_edge: u32,
    pub(crate) video: (u32, u32),
}

/// Reads and decodes `subject`.
pub(crate) fn load(subject: &Subject, room: Room) -> Load {
    let _span = crate::profile::span("quick look").with(|| subject.item.path.clone());
    let item = &subject.item;
    if item.is_dir {
        return Load { loaded: Loaded::Folder, _staged: None };
    }
    let (path, staged) = match file(&subject.api, item) {
        Ok(found) => found,
        Err(error) => return Load { loaded: Loaded::Other { poster: poster(subject), note: Some(format!("{error:#}")) }, _staged: None },
    };
    // A pipe or device named like a file would block the read, or never end.
    if !std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
        return Load { loaded: Loaded::Other { poster: None, note: Some("This is not a regular file.".into()) }, _staged: staged };
    }
    let loaded = match kind(&item.name, &path) {
        Kind::Image => match picture::decode(&path, room.picture_edge) {
            Ok(picture) => Loaded::Picture(Shown::new(picture)),
            Err(error) => {
                log::debug!("quick look decodes {} itself: {error:#}", path.display());
                match system_picture(&path) {
                    Some(picture) => Loaded::Picture(Shown::new(picture)),
                    None => Loaded::Other { poster: poster(subject), note: None },
                }
            }
        },
        Kind::Pdf => match Document::open(&path).and_then(|document| document.pages().render(0, room.page_width).map(|page| (document, page))) {
            Ok((document, page)) => Loaded::Pdf(document, page),
            Err(error) => Loaded::Other { poster: poster(subject), note: Some(format!("{error:#}")) },
        },
        kind @ (Kind::Video | Kind::Audio) => match Player::open(&path, room.video) {
            Ok(player) => Loaded::Media(player, (kind == Kind::Audio).then(|| poster(subject)).flatten()),
            Err(error) => Loaded::Other { poster: poster(subject), note: Some(format!("{error:#}")) },
        },
        kind => match textual(kind, &path).map(|known| text::read(&path, known, super::syntax::Language::of(&item.name))) {
            Some(Ok(Some(text))) => Loaded::Text(text),
            Some(Err(error)) => Loaded::Other { poster: None, note: Some(format!("{error:#}")) },
            Some(Ok(None)) | None => Loaded::Other { poster: poster(subject), note: None },
        },
    };
    Load { loaded, _staged: staged }
}

/// What the file is: by its name, and for a name the app does not know, by
/// its MIME type, so HEIF and camera RAW reach the system's thumbnailer.
fn kind(name: &str, path: &Path) -> Kind {
    match Kind::of(name, false) {
        Kind::Other if crate::local::mime::from_name(path).is_some_and(|mime| mime.starts_with("image/")) => Kind::Image,
        kind => kind,
    }
}

/// Whether to try the file as text, and whether its type says it is text.
fn textual(kind: Kind, path: &Path) -> Option<bool> {
    match kind {
        Kind::Text | Kind::Code | Kind::Script | Kind::Config | Kind::Web | Kind::Data | Kind::Diff => Some(true),
        Kind::Other => Some(crate::local::mime::from_name(path).is_some_and(|mime| crate::local::mime::is_a(&mime, "text/plain"))),
        _ => None,
    }
}

/// The file on this computer, or a private copy of a server's file.
fn file(api: &Api, item: &FileInfo) -> Result<(PathBuf, Option<Staged>)> {
    if let Some(path) = api.local_path(&item.path)? {
        return Ok((path, None));
    }
    if item.size > REMOTE_LIMIT {
        bail!("This file is too large to preview from the server. Open it to download it.");
    }
    // The listing's size may be stale; the copy stops at the limit too.
    let path = crate::media::prepare_file_at_most(api, item, Some(REMOTE_LIMIT))?;
    let staged = path.parent().map(|folder| Staged(folder.to_path_buf()));
    Ok((path, staged))
}

/// Opens `path` for reading only if what it opens is a regular file. The
/// check is on the opened handle, so a file swapped for a pipe or device
/// after an earlier look is refused rather than read; on Linux the open
/// itself does not wait for a pipe's writer.
pub(crate) fn open_regular(path: &Path) -> Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path).with_context(|| format!("cannot open {}", path.display()))?;
    if !file.metadata()?.is_file() {
        bail!("This is not a regular file.");
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd as _;
        // Reads of a regular file then block as usual.
        // SAFETY: an open descriptor this function owns; F_GETFL and F_SETFL take no pointers.
        unsafe {
            let flags = libc::fcntl(file.as_raw_fd(), libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK);
            }
        }
    }
    Ok(file)
}

/// The thumbnail the grid would show, larger.
fn poster(subject: &Subject) -> Option<Shown> {
    crate::media::thumbnail(&subject.api, &subject.item, POSTER_EDGE, POSTER_EDGE)
        .and_then(|png| picture::from_encoded(&png))
        .map(Shown::new)
        .map_err(|error| log::debug!("no quick look poster for {}: {error:#}", subject.item.path))
        .ok()
}

/// HEIF, AVIF, camera RAW and the like, drawn by the thumbnailer the system has for them.
#[cfg(target_os = "linux")]
fn system_picture(path: &Path) -> Option<Picture> {
    crate::local::thumbnails::system_drawing(path, SYSTEM_DRAWING_EDGE)
        .and_then(|bytes| picture::from_encoded(&bytes))
        .map_err(|error| log::debug!("no system drawing of {}: {error:#}", path.display()))
        .ok()
}

#[cfg(not(target_os = "linux"))]
fn system_picture(_: &Path) -> Option<Picture> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_refused_without_waiting_for_a_writer() {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}-pipe.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let refused = open_regular(&path).err().map(|error| format!("{error:#}"));
        std::fs::remove_file(&path).unwrap();
        assert!(refused.is_some_and(|error| error.contains("not a regular file")));
        let file = std::env::temp_dir().join(format!("boxbox-quick-look-{}-plain.txt", std::process::id()));
        std::fs::write(&file, "plain").unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut open_regular(&file).unwrap(), &mut text).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(text, "plain");
    }
}
