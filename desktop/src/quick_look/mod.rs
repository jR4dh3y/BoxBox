//! Quick Look: Space on a file opens a window beside the main one that shows
//! it, as macOS's Quick Look and GNOME's Sushi do. Pictures, text, PDF pages,
//! video and audio are drawn here; any other type shows the system's
//! thumbnail or its icon. The window follows the pane's cursor, so arrow keys
//! in either window step through the folder. Space or Escape closes it, and
//! Enter opens the file in its app.

mod content;
#[cfg(target_os = "linux")]
mod library;
pub(crate) mod pdf;
mod picture;
pub(crate) mod player;
mod text;
mod view;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    actions, px, size, App, AppContext as _, Bounds, Context, DisplayId, Entity, FocusHandle, KeyBinding, ListAlignment, ListState, Pixels, RenderImage, SharedString,
    Subscription, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowDecorations, WindowHandle, WindowKind, WindowOptions,
};

pub(crate) use content::Subject;
use content::{Load, Loaded};
use player::{Player, Status};

use crate::workspace::operations::PaneTarget;
use crate::workspace::Workspace;

actions!(quick_look, [Close, OpenInApp, Previous, Next, PreviousPage, NextPage]);

/// "Loading…" waits this long, so a quick load never flashes it.
const LOADING_DELAY: Duration = Duration::from_millis(150);
const WINDOW_SIZE: (f32, f32) = (960., 680.);
/// Scroll that turns one PDF page.
const PAGE_SCROLL: f32 = 160.;

pub fn bind_keys(cx: &mut App) {
    let context = Some("QuickLook");
    cx.bind_keys([
        KeyBinding::new("space", Close, context),
        KeyBinding::new("escape", Close, context),
        KeyBinding::new("enter", OpenInApp, context),
        KeyBinding::new("left", Previous, context),
        KeyBinding::new("up", Previous, context),
        KeyBinding::new("right", Next, context),
        KeyBinding::new("down", Next, context),
        KeyBinding::new("pageup", PreviousPage, context),
        KeyBinding::new("pagedown", NextPage, context),
    ]);
}

/// The look the window shares with the main one.
pub(crate) struct Style {
    pub(crate) sans: SharedString,
    pub(crate) mono: SharedString,
    pub(crate) accent: u32,
}

pub(crate) enum Content {
    Loading,
    Picture { image: Arc<RenderImage>, width: u32, height: u32 },
    Text { lines: Arc<Vec<SharedString>>, truncated: bool, list: ListState },
    Pdf(PdfView),
    Media(MediaView),
    Folder,
    Other { poster: Option<Arc<RenderImage>>, note: Option<String> },
}

pub(crate) struct PdfView {
    document: Arc<pdf::Document>,
    /// The page asked for; `image` may still be the one before it.
    page: usize,
    count: usize,
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
    /// Wheel movement not yet turned into a page.
    scrolled: f32,
}

pub(crate) struct MediaView {
    /// Taken out to be stopped off the UI thread.
    player: Option<Player>,
    frame: Option<Arc<RenderImage>>,
    poster: Option<Arc<RenderImage>>,
    status: Status,
}

pub(crate) struct QuickLook {
    /// Weak, so closing the main window frees it; this window closes with it.
    workspace: WeakEntity<Workspace>,
    main_window: WindowHandle<Workspace>,
    subject: Subject,
    content: Content,
    /// Bumped per item, so a late load for an earlier one is dropped.
    generation: u64,
    shown_at: Instant,
    _staged: Option<content::Staged>,
    focus: FocusHandle,
    style: Style,
    /// Video frames replaced but perhaps still on screen; freed a frame later.
    retired: Vec<Arc<RenderImage>>,
    /// The width PDF pages are drawn at, in device pixels.
    page_width: u32,
    /// The seek bar's bounds in the last frame, for clicks on it.
    seek_bar: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the icon shown is still being made by the workspace.
    icon_waiting: Cell<bool>,
    titled: String,
    sized: bool,
    _subscriptions: Vec<Subscription>,
}

/// Opens Quick Look for `subject` on the main window's display. Not from inside
/// an update of the workspace: the new window draws at once, reading it.
pub(crate) fn open(subject: Subject, workspace: Entity<Workspace>, main_window: WindowHandle<Workspace>, style: Style, display: Option<DisplayId>, cx: &mut App) -> Option<WindowHandle<QuickLook>> {
    let bounds = Bounds::centered(display, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some(subject.item.name.clone().into()), appears_transparent: false, traffic_light_position: None }),
        // A child of the main window, so window managers keep it above and float it.
        kind: WindowKind::Floating,
        display_id: display,
        app_id: Some("dev.radhey.BoxBox".into()),
        window_min_size: Some(size(px(320.), px(240.))),
        window_decorations: Some(WindowDecorations::Server),
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| cx.new(|cx| QuickLook::new(subject, workspace, main_window, style, window, cx))) {
        Ok(handle) => Some(handle),
        Err(error) => {
            log::warn!("Could not open Quick Look: {error:#}");
            None
        }
    }
}

impl QuickLook {
    fn new(subject: Subject, workspace: Entity<Workspace>, main_window: WindowHandle<Workspace>, style: Style, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let subscriptions = vec![
            cx.observe(&workspace, |this, workspace, cx| this.follow(workspace, cx)),
            cx.observe_release_in(&workspace, window, |_, _, window, _| window.remove_window()),
            cx.on_release(|this, cx| this.release(cx)),
        ];
        let page_width = (WINDOW_SIZE.0 * window.scale_factor()) as u32;
        let mut quick_look = Self {
            workspace: workspace.downgrade(),
            main_window,
            subject: subject.clone(),
            content: Content::Loading,
            generation: 0,
            shown_at: Instant::now(),
            _staged: None,
            focus,
            style,
            retired: Vec::new(),
            page_width,
            seek_bar: Rc::default(),
            icon_waiting: Cell::new(false),
            titled: String::new(),
            sized: false,
            _subscriptions: subscriptions,
        };
        quick_look.load(subject, cx);
        quick_look
    }

    /// What the window shows, in words, for the workspace's tests.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn shown(&self) -> String {
        let name = &self.subject.item.name;
        match &self.content {
            Content::Loading => format!("loading {name}"),
            Content::Picture { width, height, .. } => format!("picture {name}: {width}x{height}"),
            Content::Text { lines, .. } => format!("text {name}: {}", lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>().join("\n")),
            Content::Pdf(pdf) => format!("pdf {name}: {} pages", pdf.count),
            Content::Media(_) => format!("media {name}"),
            Content::Folder => format!("folder {name}"),
            Content::Other { note, .. } => format!("other {name}: {}", note.clone().unwrap_or_default()),
        }
    }

    /// The pane's cursor moved, or its folder was listed again.
    fn follow(&mut self, workspace: Entity<Workspace>, cx: &mut Context<Self>) {
        match workspace.read(cx).quick_look_subject(self.subject.pane) {
            Some(subject) if !subject.same(&self.subject) => self.show(subject, cx),
            _ if self.icon_waiting.get() => cx.notify(),
            _ => {}
        }
    }

    /// Shows another item, asking the workspace for its thumbnail and icon.
    fn show(&mut self, subject: Subject, cx: &mut Context<Self>) {
        let target = PaneTarget(subject.pane);
        self.workspace.update(cx, |workspace, cx| workspace.request_quick_look_art(target, &subject.item, cx)).ok();
        self.load(subject, cx);
    }

    fn load(&mut self, subject: Subject, cx: &mut Context<Self>) {
        self.release(cx);
        self.generation += 1;
        let generation = self.generation;
        self.subject = subject.clone();
        self.content = Content::Loading;
        self._staged = None;
        self.shown_at = Instant::now();
        let page_width = self.page_width.clamp(600, 2400);
        let loading = cx.background_executor().spawn(async move { content::load(&subject, page_width) });
        cx.spawn(async move |this, cx| {
            let load = loading.await;
            this.update(cx, |this, cx| this.loaded(generation, load, cx)).ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_DELAY).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
        cx.notify();
    }

    fn loaded(&mut self, generation: u64, load: Load, cx: &mut Context<Self>) {
        if generation != self.generation {
            if let Loaded::Media(player, _) = load.loaded {
                stop(player, cx);
            }
            return;
        }
        self._staged = load._staged;
        self.content = match load.loaded {
            Loaded::Picture(picture) => Content::Picture { image: render(picture.frames), width: picture.width, height: picture.height },
            Loaded::Text(text) => {
                let list = ListState::new(text.lines.len(), ListAlignment::Top, px(400.));
                Content::Text { lines: Arc::new(text.lines), truncated: text.truncated, list }
            }
            Loaded::Pdf(document, page) => {
                Content::Pdf(PdfView { document, page: 0, count: page.count, image: Some(render(vec![page.frame])), error: None, scrolled: 0. })
            }
            Loaded::Media(player, poster) => {
                let changes = player.changes();
                cx.spawn(async move |this, cx| {
                    while changes.recv().await.is_ok() {
                        if this.update(cx, |this, cx| this.media_changed(generation, cx)).is_err() {
                            break;
                        }
                    }
                })
                .detach();
                let status = player.status();
                Content::Media(MediaView { player: Some(player), frame: None, poster: poster.map(|poster| render(poster.frames)), status })
            }
            Loaded::Folder => Content::Folder,
            Loaded::Other { poster, note } => Content::Other { poster: poster.map(|poster| render(poster.frames)), note },
        };
        cx.notify();
    }

    fn media_changed(&mut self, generation: u64, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        let Content::Media(media) = &mut self.content else { return };
        let Some(player) = &media.player else { return };
        media.status = player.status();
        if let Some(frame) = player.take_frame() {
            if let Some(buffer) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra) {
                if let Some(old) = media.frame.replace(render(vec![image::Frame::new(buffer)])) {
                    self.retired.push(old);
                }
            }
            while self.retired.len() > 2 {
                cx.drop_image(self.retired.remove(0), None);
            }
        }
        cx.notify();
    }

    /// Frees what the preview drew and stops its player.
    fn release(&mut self, cx: &mut App) {
        let images: Vec<Arc<RenderImage>> = match &mut self.content {
            Content::Picture { image, .. } => vec![image.clone()],
            Content::Pdf(pdf) => pdf.image.take().into_iter().collect(),
            Content::Media(media) => {
                if let Some(player) = media.player.take() {
                    stop(player, cx);
                }
                media.frame.take().into_iter().chain(media.poster.take()).collect()
            }
            Content::Other { poster, .. } => poster.take().into_iter().collect(),
            Content::Loading | Content::Text { .. } | Content::Folder => Vec::new(),
        };
        for image in images.into_iter().chain(self.retired.drain(..)) {
            cx.drop_image(image, None);
        }
        self.content = Content::Loading;
    }

    fn close(&mut self, _: &Close, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        self.main_window.update(cx, |_, window, _| window.activate_window()).ok();
    }

    fn open_in_app(&mut self, _: &OpenInApp, window: &mut Window, cx: &mut Context<Self>) {
        let (target, item) = (PaneTarget(self.subject.pane), self.subject.item.clone());
        self.workspace.update(cx, |workspace, cx| workspace.activate_item(target, item, cx)).ok();
        self.close(&Close, window, cx);
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let pane = self.subject.pane;
        // The workspace moves its cursor; `follow` then shows the new item.
        self.main_window.update(cx, |workspace, window, cx| workspace.quick_look_step(pane, delta, window, cx)).ok();
    }

    fn turn_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Content::Pdf(pdf) = &mut self.content else { return };
        let page = (pdf.page as isize + delta).clamp(0, pdf.count as isize - 1) as usize;
        if page == pdf.page {
            return;
        }
        pdf.page = page;
        let (document, width, generation) = (pdf.document.clone(), self.page_width.clamp(600, 2400), self.generation);
        cx.spawn(async move |this, cx| {
            let drawn = cx.background_executor().spawn(async move { document.render(page, width) }).await;
            this.update(cx, |this, cx| this.page_drawn(generation, page, drawn, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn page_drawn(&mut self, generation: u64, page: usize, drawn: anyhow::Result<pdf::Page>, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        let Content::Pdf(pdf) = &mut self.content else { return };
        // A later turn is on its way.
        if pdf.page != page {
            return;
        }
        match drawn {
            Ok(drawn) => {
                if let Some(old) = pdf.image.replace(render(vec![drawn.frame])) {
                    cx.drop_image(old, None);
                }
                pdf.error = None;
            }
            Err(error) => pdf.error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn scroll_pages(&mut self, event: &gpui::ScrollWheelEvent, cx: &mut Context<Self>) {
        let Content::Pdf(pdf) = &mut self.content else { return };
        pdf.scrolled += f32::from(event.delta.pixel_delta(px(40.)).y);
        let delta = if pdf.scrolled <= -PAGE_SCROLL {
            1
        } else if pdf.scrolled >= PAGE_SCROLL {
            -1
        } else {
            return;
        };
        pdf.scrolled = 0.;
        self.turn_page(delta, cx);
    }

    fn player(&self) -> Option<&Player> {
        match &self.content {
            Content::Media(media) => media.player.as_ref(),
            _ => None,
        }
    }

    fn toggle_playing(&mut self, cx: &mut Context<Self>) {
        let Content::Media(media) = &self.content else { return };
        let playing = media.status.playback == player::Playback::Playing;
        if let Some(player) = self.player() {
            player.set_playing(!playing);
        }
        cx.notify();
    }

    fn toggle_muted(&mut self, cx: &mut Context<Self>) {
        let Content::Media(media) = &self.content else { return };
        let muted = media.status.muted;
        if let Some(player) = self.player() {
            player.set_muted(!muted);
        }
        cx.notify();
    }

    /// A press or drag at `x` on the seek bar.
    fn seek_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Content::Media(media) = &mut self.content else { return };
        let Some(duration) = media.status.duration else { return };
        let bar = self.seek_bar.get();
        if bar.size.width <= px(0.) {
            return;
        }
        let share = ((x - bar.left()) / bar.size.width).clamp(0., 1.);
        let position = duration.mul_f32(share);
        media.status.position = position;
        if let Some(player) = &media.player {
            player.seek(position);
        }
        cx.notify();
    }
}

/// GPUI's image for BGRA frames.
fn render(frames: Vec<image::Frame>) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(frames))
}

/// Stopping a pipeline can wait on its threads, so it happens off the UI thread.
fn stop(player: Player, cx: &App) {
    cx.background_executor().spawn(async move { drop(player) }).detach();
}
