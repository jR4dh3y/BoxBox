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
use crate::api::{Api, FileInfo, Purpose, Representation};
use crate::format::Kind;
use crate::progress::Progress;

/// Files on a server or in Google Drive are copied here to be shown; past this they are not.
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

/// Reads and decodes `subject`. Cancelling `progress` stops a server file's
/// copy between chunks, and the load then returns without reading it.
pub(crate) fn load(subject: &Subject, room: Room, progress: &Progress) -> Load {
    progress.scope(|| read(subject, room))
}

fn read(subject: &Subject, room: Room) -> Load {
    let _span = crate::profile::span("quick look").with(|| subject.item.path.clone());
    let item = &subject.item;
    if item.is_dir {
        return Load { loaded: Loaded::Folder, _staged: None };
    }
    // Named as it is staged: a Google Doc is previewed as a PDF.
    let representation = subject.api.representation(item, Purpose::Preview);
    let name = Path::new(&representation.name);
    // One that gives no bytes says why; its page opens in Google Drive.
    if let Some(unavailable) = representation.unavailable() {
        return Load { loaded: Loaded::Other { poster: poster(subject), note: Some(unavailable.to_string()) }, _staged: None };
    }
    // A provider's file is copied only when its type can be previewed; an archive shows its poster.
    if !subject.api.is_local() && !previewable(kind(&representation, name), name) {
        return Load { loaded: Loaded::Other { poster: poster(subject), note: None }, _staged: None };
    }
    let found = file(&subject.api, item);
    // Superseded while it was copied: neither its poster nor the file is read.
    if crate::progress::check().is_err() {
        return Load { loaded: Loaded::Other { poster: None, note: None }, _staged: found.ok().and_then(|(_, staged)| staged) };
    }
    let (path, staged) = match found {
        Ok(found) => found,
        Err(error) => {
            let note = crate::api::unavailable(&error).map_or_else(|| format!("{error:#}"), |unavailable| unavailable.to_string());
            return Load { loaded: Loaded::Other { poster: poster(subject), note: Some(note) }, _staged: None };
        }
    };
    // A pipe or device named like a file would block the read, or never end.
    if !std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
        return Load { loaded: Loaded::Other { poster: None, note: Some("This is not a regular file.".into()) }, _staged: staged };
    }
    // Re-read after `file()` resolved any shortcut target and learned its real name and type.
    let representation = subject.api.representation(item, Purpose::Preview);
    let loaded = match kind(&representation, &path) {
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
        kind => match textual(kind, &path).map(|known| text::read(&path, known)) {
            Some(Ok(Some(text))) => Loaded::Text(text),
            Some(Err(error)) => Loaded::Other { poster: None, note: Some(format!("{error:#}")) },
            Some(Ok(None)) | None => Loaded::Other { poster: poster(subject), note: None },
        },
    };
    Load { loaded, _staged: staged }
}

/// What the file is: by the type its provider gives, so a shortcut named
/// `Paper` to a PDF opens as one; else by its name, and for a name the app
/// does not know, by the MIME type the name implies, so HEIF and camera RAW
/// reach the system's thumbnailer.
fn kind(representation: &Representation, path: &Path) -> Kind {
    if let Some(kind) = representation.mime_type.as_deref().and_then(drawn_as) {
        return kind;
    }
    match Kind::of(&representation.name, false) {
        Kind::Other if crate::local::mime::from_name(path).is_some_and(|mime| mime.starts_with("image/")) => Kind::Image,
        kind => kind,
    }
}

/// The kind of file a MIME type is, where it is one Quick Look draws.
pub(crate) fn drawn_as(mime_type: &str) -> Option<Kind> {
    match mime_type.split_once('/')? {
        ("application", "pdf") => Some(Kind::Pdf),
        ("image", _) => Some(Kind::Image),
        ("video", _) => Some(Kind::Video),
        ("audio", _) => Some(Kind::Audio),
        ("text", _) => Some(Kind::Text),
        _ => None,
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

/// Whether `read` has a preview for the type, as opposed to only its poster. A
/// type it does not know is tried as text, so only known other kinds are not.
fn previewable(kind: Kind, path: &Path) -> bool {
    matches!(kind, Kind::Image | Kind::Pdf | Kind::Video | Kind::Audio) || textual(kind, path).is_some()
}

/// The file on this computer, or a private copy of a provider's file.
fn file(api: &Api, item: &FileInfo) -> Result<(PathBuf, Option<Staged>)> {
    if let Some(path) = api.local_path(&item.path)? {
        return Ok((path, None));
    }
    if item.size > REMOTE_LIMIT {
        bail!("This file is too large to preview here. Open it to download it.");
    }
    // The listing's size may be stale, and a conversion's is unknown; the copy stops at the limit too.
    let path = crate::media::prepare_file_at_most(api, item, Purpose::Preview, Some(REMOTE_LIMIT))?;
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_type_a_provider_gives_picks_the_preview_before_the_name() {
        let given = |name: &str, mime_type: Option<&str>, form| Representation { name: name.into(), mime_type: mime_type.map(str::to_string), form };
        let own = crate::api::Form::Own;
        // A shortcut named `Paper` to a PDF, and a Doc converted to one.
        assert_eq!(kind(&given("Paper", Some("application/pdf"), own), Path::new("Paper")), Kind::Pdf);
        assert_eq!(kind(&given("Plan.pdf", Some("application/pdf"), crate::api::Form::Export), Path::new("Plan.pdf")), Kind::Pdf);
        assert_eq!(kind(&given("IMG_0001", Some("image/jpeg"), own), Path::new("IMG_0001")), Kind::Image);
        // A type the app does not draw leaves it to the name.
        assert_eq!(kind(&given("notes.md", Some("application/octet-stream"), own), Path::new("notes.md")), Kind::of("notes.md", false));
        // This computer's files have no given type and go by their names.
        assert_eq!(kind(&given("app.ts", None, own), Path::new("app.ts")), Kind::Code);
    }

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

    /// A server that sends `media/big.bin` slowly and never finishes. It says
    /// when the first chunk is out, and when the client has gone.
    fn endless_download() -> (String, std::sync::mpsc::Receiver<&'static str>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (events, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            while reader.read_line(&mut String::new()).is_ok_and(|read| read > 2) {}
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n", 200u64 << 20).unwrap();
            let chunk = vec![0u8; 64 << 10];
            let mut first = true;
            while stream.write_all(&chunk).is_ok() {
                if std::mem::take(&mut first) {
                    let _ = events.send("sending");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let _ = events.send("gone");
        });
        (url, received)
    }

    #[test]
    fn a_server_archive_is_not_copied_to_show_its_poster() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (requests, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = std::io::BufReader::new(stream);
                let mut line = String::new();
                let _ = std::io::BufRead::read_line(&mut reader, &mut line);
                // Recorded before the connection closes, which is when the client returns.
                let _ = requests.send(line);
                drop(reader);
            }
        });
        let item = FileInfo { name: "photos.zip".into(), path: "media/photos.zip".into(), size: 100 << 20, is_dir: false, hidden: crate::api::Hidden::No, mod_time: None };
        let subject = Subject { pane: 0, index: 0, api: Arc::new(Api::new(&url, None)), item };
        let room = Room { page_width: 600, picture_edge: 512, video: (64, 64) };
        let load = load(&subject, room, &Progress::default());
        assert!(matches!(load.loaded, Loaded::Other { note: None, .. }));
        assert!(load._staged.is_none(), "nothing was staged");
        let downloads: Vec<String> = received.try_iter().filter(|line| line.contains("/stream/download/")).collect();
        assert!(downloads.is_empty(), "only the poster was asked for: {downloads:?}");
    }

    #[test]
    fn a_cancelled_load_stops_copying_the_server_file() {
        use std::time::Duration;
        let (url, events) = endless_download();
        let item = FileInfo { name: "big.bin".into(), path: "media/big.bin".into(), size: 100 << 20, is_dir: false, hidden: crate::api::Hidden::No, mod_time: None };
        let subject = Subject { pane: 0, index: 0, api: Arc::new(Api::new(&url, None)), item };
        let room = Room { page_width: 600, picture_edge: 512, video: (64, 64) };
        let progress = Progress::default();
        let cancel = progress.clone();
        let (done, loaded) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(load(&subject, room, &progress));
        });
        assert_eq!(events.recv_timeout(Duration::from_secs(5)), Ok("sending"));
        cancel.cancel();
        // At 64 KB per 5 ms, the whole file would take about eight seconds.
        let load = loaded.recv_timeout(Duration::from_secs(5)).expect("the load stops once cancelled");
        assert!(matches!(load.loaded, Loaded::Other { poster: None, note: None }));
        assert!(load._staged.is_none(), "the partial copy's folder is removed");
        assert_eq!(events.recv_timeout(Duration::from_secs(5)), Ok("gone"), "the connection was dropped");
    }
}
