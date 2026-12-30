//! Dragging files out to other apps. GPUI 0.3 starts such drags only on Wayland and macOS, and
//! only with paths ready when the drag starts; a server's file is downloaded only once a target
//! asks for it. So the source side talks to the platform directly: XDND on X11,
//! `wl_data_device` on Wayland.

#[cfg(target_os = "linux")]
pub mod icon;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
#[cfg(target_os = "linux")]
use gpui::{point, Bounds, Global};
use gpui::{
    div, prelude::*, px, App, Context, DragMoveEvent, Entity, Pixels, Point,
    SharedString, WeakEntity, Window,
};

use crate::api::Api;
use crate::api::FileInfo;
use crate::components::ToastKind;
use crate::theme::*;
use crate::workspace::operations::PaneTarget;
use crate::workspace::Workspace;

/// Resolves the dragged items to real paths. It can download, so it never runs on the UI thread.
pub type Prepare = Box<dyn FnOnce() -> Result<Vec<PathBuf>> + Send>;

/// The in-window drag value: the pane and index of the row or tile, resolved to items when a
/// drag starts.
pub struct DraggedItem {
    pub pane: PaneTarget,
    pub index: usize,
}

pub struct DragPreview {
    pub label: SharedString,
    /// Where in the dragged row the pointer took hold. GPUI draws the preview at
    /// the row's corner, so this much padding puts the label beside the pointer.
    pub grip: Point<Pixels>,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().pl(self.grip.x + px(12.)).pt(self.grip.y + px(12.)).child(
            div()
                .when_some(cx.try_global::<crate::components::UiFont>(), |el, font| el.font_family(font.0.clone()))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(c(BORDER_PRIMARY))
                .bg(c(SURFACE_SECONDARY))
                .text_size(px(13.))
                .text_color(c(TEXT_PRIMARY))
                .child(self.label.clone()),
        )
    }
}

/// Makes the item at `index` of `pane` draggable within the window and out to other apps.
/// Items whose bytes the provider does not hand over have nowhere to go.
pub fn draggable<E: StatefulInteractiveElement>(
    element: E,
    pane: PaneTarget,
    index: usize,
    workspace: WeakEntity<Workspace>,
    api: Arc<Api>,
) -> E {
    if !api.capabilities().download {
        return element;
    }
    element.on_drag(
        DraggedItem { pane, index },
        move |item: &DraggedItem, grip, window: &mut Window, cx: &mut App| -> Entity<DragPreview> {
            let files = workspace.update(cx, |workspace, _| workspace.begin_drag(item.pane, item.index)).unwrap_or_default();
            let label = match files.as_slice() {
                [item] => item.name.clone(),
                items => format!("{} items", items.len()),
            };
            #[cfg(target_os = "linux")]
            {
                let scale = window.scale_factor().ceil().max(1.) as u32;
                let picture = files.first().and_then(|first| workspace.upgrade()?.read(cx).drag_picture(&api, first)).and_then(|image| icon::compose(&image, files.len(), scale));
                start(files, api.clone(), picture, workspace.clone(), cx);
            }
            #[cfg(windows)]
            {
                let _ = window;
                windows::prepare(files, api.clone(), workspace.clone(), cx);
            }
            cx.new(|_| DragPreview { label: label.into(), grip })
        },
    )
}

#[cfg(target_os = "linux")]
fn start(files: Vec<FileInfo>, api: Arc<Api>, picture: Option<icon::DragIcon>, workspace: WeakEntity<Workspace>, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if let Some(drag) = wayland_drag(cx) {
        drag.pending = None;
    }
    if files.is_empty() {
        return;
    }
    let prepare = staging(api, files, workspace, cx);
    match cx.compositor_name() {
        "X11" => {
            std::thread::spawn(move || {
                if let Err(error) = x11::drag(prepare) {
                    log::warn!("drag to another app failed: {error:#}");
                }
            });
        }
        // Held until the pointer leaves the window; see `moved`.
        "Wayland" => {
            if let Some(drag) = wayland_drag(cx) {
                drag.pending = Some((prepare, picture));
            }
        }
        name => log::info!("dragging to other apps is not implemented on {name}"),
    }
}

/// The Wayland drag source of this app, and the drag that has not left the window yet.
#[cfg(target_os = "linux")]
struct WaylandDrag {
    source: wayland::Source,
    pending: Option<(Prepare, Option<icon::DragIcon>)>,
}

#[cfg(target_os = "linux")]
impl Global for WaylandDrag {}

#[cfg(target_os = "linux")]
fn wayland_drag(cx: &mut App) -> Option<&mut WaylandDrag> {
    cx.has_global::<WaylandDrag>()
        .then(|| cx.global_mut::<WaylandDrag>())
}

/// Call once the window exists. On Wayland this starts listening for the pointer presses a drag
/// has to name.
pub fn init(window: &Window, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        match wayland::Source::connect(window) {
            Ok(source) => cx.set_global(WaylandDrag {
                source,
                pending: None,
            }),
            Err(error) => log::warn!("dragging to other apps is unavailable: {error:#}"),
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (window, cx);
}

/// Wayland keeps sending the pointer to the pressed window while the button is held, so a drag
/// stays in the window until it is handed to the compositor. That happens when it crosses the
/// window edge, and it ends the in-window drag: GPUI never sees the button come up.
pub fn moved(event: &DragMoveEvent<DraggedItem>, window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "linux")]
    {
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        if viewport.contains(&event.event.position) {
            return;
        }
        let Some(drag) = wayland_drag(cx) else {
            return;
        };
        let Some((prepare, picture)) = drag.pending.take() else {
            return;
        };
        if let Err(error) = drag.source.start(window, wayland::Payload::new(prepare), picture) {
            log::warn!("drag to another app failed: {error:#}");
        }
        cx.stop_active_drag(window);
    }
    #[cfg(windows)]
    windows::moved(event, window, cx);
}

/// Names the temporary folder of each staged drag.
const STAGE_PREFIX: &str = "boxbox-gpui-drag-";

/// Stages `files` once another app asks for them. That app cannot say what
/// failed or what was left out, so the window does.
fn staging(api: Arc<Api>, files: Vec<FileInfo>, workspace: WeakEntity<Workspace>, cx: &mut App) -> Prepare {
    let (tell, heard) = async_channel::bounded::<(ToastKind, String)>(1);
    cx.spawn(async move |cx| {
        if let Ok((kind, message)) = heard.recv().await {
            let _ = workspace.update(cx, |workspace, cx| workspace.notify(kind, message, cx));
        }
    })
    .detach();
    Box::new(move || {
        let staged = stage(&api, &files);
        let notice = match &staged {
            Ok(staged) => left_out_notice(&staged.left_out).map(|message| (ToastKind::Info, message)),
            Err(error) => Some((ToastKind::Error, format!("The drag to the other app failed: {error:#}"))),
        };
        if let Some(notice) = notice {
            let _ = tell.try_send(notice);
        }
        staged.map(|staged| staged.paths)
    })
}

/// What a drag did not copy, by name, or `None` when it copied everything.
fn left_out_notice(names: &[String]) -> Option<String> {
    let named = match names {
        [] => return None,
        [name] => format!("“{name}”"),
        [name, rest @ ..] => format!("“{name}” and {} more", rest.len()),
    };
    Some(format!("Left out {named}: shortcuts to folders and items that cannot be downloaded stay in Google Drive."))
}

/// Files ready for another app, and the names left out of them.
struct Staged {
    paths: Vec<PathBuf>,
    left_out: Vec<String>,
}

/// Remote files are staged for other apps; local files keep their original filesystem paths.
fn stage(api: &Arc<Api>, files: &[FileInfo]) -> Result<Staged> {
    if api.is_local() {
        let paths = files
            .iter()
            // The entries themselves: a dragged link is the link, not its target.
            .map(|item| {
                api.entry_path(&item.path)?
                    .context("local file has no filesystem path")
            })
            .collect::<Result<_>>()?;
        return Ok(Staged { paths, left_out: Vec::new() });
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    // Only this user may read authenticated downloads, whatever the umask.
    let dir = std::env::temp_dir().join(format!("{STAGE_PREFIX}{}-{stamp}", std::process::id()));
    let builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
    };
    builder.create(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut left_out = Vec::new();
    let paths: Result<Vec<_>> = match api.capabilities().unique_names {
        true => files.iter().map(|item| api.download(item, &dir)).collect(),
        // Each in a folder of its own, since two may share a name: Docs
        // converted, folders walked, and what gives no bytes left out.
        false => files
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let folder = dir.join(index.to_string());
                std::fs::create_dir(&folder)
                    .map_err(anyhow::Error::from)
                    .and_then(|()| crate::transfer::copy_out(api, item, &folder))
                    .map(|copied| {
                        left_out.extend(copied.left_out);
                        copied.path
                    })
                    .transpose()
            })
            .collect(),
    };
    if paths.is_err() {
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(Staged { paths: paths?, left_out })
}

/// `text/uri-list`: one percent-encoded `file://` URI per line, CRLF-terminated.
#[cfg(target_os = "linux")]
pub fn uri_list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| format!("file://{}\r\n", encode_path(path)))
        .collect()
}

#[cfg(target_os = "linux")]
fn encode_path(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().replace('\\', "/").into_bytes();
    bytes
        .into_iter()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_drag_names_what_it_left_out() {
        assert_eq!(left_out_notice(&[]), None);
        let one = left_out_notice(&["Survey".into()]).unwrap();
        assert_eq!(one, "Left out “Survey”: shortcuts to folders and items that cannot be downloaded stay in Google Drive.");
        let three = left_out_notice(&["Survey".into(), "Docs link".into(), "Old paper".into()]).unwrap();
        assert!(three.starts_with("Left out “Survey” and 2 more:"), "{three}");
    }

    #[test]
    fn a_drive_folder_is_staged_with_what_it_left_out_named() {
        use crate::api::drive::files_test::{entry, listing};
        use crate::google::fake::{FakeServer, Reply};
        let server = FakeServer::start(|request| match (request.path(), request.query("q").as_deref()) {
            ("/drive/v3/files", Some("'root' in parents and trashed = false")) => listing(&[entry("p", "Project", "application/vnd.google-apps.folder", "")]),
            ("/drive/v3/files", Some("'p' in parents and trashed = false")) => {
                listing(&[entry("n", "notes.txt", "text/plain", r#","size":"5""#), entry("f", "Survey", "application/vnd.google-apps.form", "")])
            }
            ("/drive/v3/files/n", _) => Reply::bytes("text/plain", &b"notes"[..]),
            _ => Reply::status(404, "{}"),
        });
        let (_session, drive) = crate::transfer::drive_copy_test::signed_in(&server);
        let project = drive.list("my-drive").unwrap().remove(0);
        let staged = stage(&drive, &[project]).unwrap();
        assert_eq!(staged.left_out, ["Survey"]);
        let [folder] = staged.paths.as_slice() else { panic!("one folder: {:?}", staged.paths) };
        assert_eq!(std::fs::read_to_string(folder.join("notes.txt")).unwrap(), "notes");
        std::fs::remove_dir_all(folder.parent().and_then(Path::parent).unwrap()).unwrap();
    }

    #[test]
    fn uri_list_encodes_each_path() {
        let paths = [
            PathBuf::from("/tmp/a b/été #1.txt"),
            PathBuf::from("/tmp/x.zip"),
        ];
        assert_eq!(
            uri_list(&paths),
            "file:///tmp/a%20b/%C3%A9t%C3%A9%20%231.txt\r\nfile:///tmp/x.zip\r\n"
        );
    }
}
