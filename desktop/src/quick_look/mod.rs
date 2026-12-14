//! Quick Look: Space on a file shows it over the folder, inside the window,
//! as macOS's Quick Look and Windows' Peek do. Pictures, text, PDF pages,
//! video and audio are drawn here; any other type shows the system's
//! thumbnail or its icon. There is no title bar: the name, the controls and a
//! strip of the folder's items sit on a frosted band at the bottom that fades
//! away while the pointer rests and comes back when it moves. The preview
//! follows the pane's cursor, so the arrow keys and the strip step through the
//! folder. Space or Escape closes it, and Enter opens the file in its app.

mod content;
#[cfg(target_os = "linux")]
mod library;
pub(crate) mod pdf;
pub(crate) mod picture;
pub(crate) mod player;
mod text;
mod view;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    actions, px, App, Bounds, Context, Entity, FocusHandle, KeyBinding, ListAlignment, ListState, Pixels, RenderImage, SharedString, Subscription,
    WeakEntity, Window,
};

pub(crate) use content::Subject;
pub(crate) use view::{white as glass, STRIP_H};
use content::{Load, Loaded, Shown};
use player::{Player, Status};

use crate::workspace::operations::PaneTarget;
use crate::workspace::Workspace;

actions!(quick_look, [Close, OpenInApp, Previous, Next, PreviousPage, NextPage, TogglePlaying]);

/// "Loading…" waits this long, so a quick load never flashes it.
const LOADING_DELAY: Duration = Duration::from_millis(150);
/// Scroll that turns one PDF page.
const PAGE_SCROLL: f32 = 160.;
/// The controls fade away after the pointer and keys rest this long.
const CHROME_IDLE: Duration = Duration::from_millis(2500);
/// How long the controls take to fade in or out.
const CHROME_FADE: Duration = Duration::from_millis(220);
/// How long the strip takes to slide to the next item.
const STRIP_SLIDE: Duration = Duration::from_millis(240);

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
        KeyBinding::new("k", TogglePlaying, context),
    ]);
}

/// The look Quick Look takes from the workspace.
pub(crate) struct Style {
    pub(crate) mono: SharedString,
    pub(crate) accent: u32,
}

/// A picture on the GPU and the frosted copy drawn behind the controls over it.
pub(crate) struct Drawn {
    image: Arc<RenderImage>,
    ambient: Option<Arc<RenderImage>>,
}

impl Drawn {
    fn new(frames: Vec<image::Frame>, ambient: Option<image::RgbaImage>) -> Self {
        Self { image: render(frames), ambient: ambient.map(|ambient| render(vec![image::Frame::new(ambient)])) }
    }

    fn shown(shown: Shown) -> Self {
        Self::new(shown.picture.frames, Some(shown.ambient))
    }

    fn release(self, cx: &mut App) {
        cx.drop_image(self.image, None);
        if let Some(ambient) = self.ambient {
            cx.drop_image(ambient, None);
        }
    }
}

pub(crate) enum Content {
    Loading,
    Picture { drawn: Drawn, width: u32, height: u32 },
    Text { lines: Arc<Vec<SharedString>>, truncated: bool, list: ListState },
    Pdf(PdfView),
    Media(MediaView),
    Folder,
    Other { poster: Option<Drawn>, note: Option<String> },
}

pub(crate) struct PdfView {
    document: Arc<pdf::Document>,
    /// The page asked for; `drawn` may still be the one before it.
    page: usize,
    count: usize,
    drawn: Option<Drawn>,
    error: Option<String>,
    /// Wheel movement not yet turned into a page.
    scrolled: f32,
}

pub(crate) struct MediaView {
    /// Taken out to be stopped off the UI thread.
    player: Option<Player>,
    frame: Option<Arc<RenderImage>>,
    ambient: Option<Arc<RenderImage>>,
    poster: Option<Drawn>,
    status: Status,
}

pub(crate) struct QuickLook {
    workspace: WeakEntity<Workspace>,
    subject: Subject,
    content: Content,
    /// Bumped per item, so a late load for an earlier one is dropped.
    generation: u64,
    shown_at: Instant,
    _staged: Option<content::Staged>,
    focus: FocusHandle,
    style: Style,
    /// Images replaced but perhaps still on screen; freed a frame later.
    retired: Vec<Arc<RenderImage>>,
    /// The width PDF pages are drawn at, in device pixels.
    page_width: u32,
    /// The seek bar's bounds in the last frame, for clicks on it.
    seek_bar: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the icon shown is still being made by the workspace.
    icon_waiting: Cell<bool>,
    chrome: Chrome,
    /// Where the strip was centred when it started sliding to the current item.
    strip_from: (f32, Option<Instant>),
    _subscriptions: Vec<Subscription>,
}

/// Whether the bottom band shows, and when that last changed, for its fade.
struct Chrome {
    shown: bool,
    changed: Option<Instant>,
    last_activity: Instant,
    hovered: bool,
    hide_armed: bool,
}

impl QuickLook {
    pub(crate) fn new(subject: Subject, workspace: Entity<Workspace>, style: Style, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let subscriptions = vec![cx.observe(&workspace, |this, workspace, cx| this.follow(workspace, cx)), cx.on_release(|this, cx| this.release(cx))];
        let page_width = (f32::from(window.viewport_size().width) * window.scale_factor()) as u32;
        let strip_from = (subject.index as f32, None);
        let mut quick_look = Self {
            workspace: workspace.downgrade(),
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
            chrome: Chrome { shown: true, changed: None, last_activity: Instant::now(), hovered: false, hide_armed: false },
            strip_from,
            _subscriptions: subscriptions,
        };
        quick_look.load(subject, cx);
        quick_look.arm_hide(cx);
        quick_look
    }

    /// What the overlay shows, in words, for the workspace's tests.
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
            Some(subject) if subject.index != self.subject.index => {
                self.slide_strip(subject.index);
                self.subject.index = subject.index;
                cx.notify();
            }
            _ if self.icon_waiting.get() => cx.notify(),
            _ => {}
        }
    }

    /// Shows another item, asking the workspace for its icon.
    fn show(&mut self, subject: Subject, cx: &mut Context<Self>) {
        let target = PaneTarget(subject.pane);
        self.workspace.update(cx, |workspace, cx| workspace.request_quick_look_art(target, &subject.item, cx)).ok();
        self.slide_strip(subject.index);
        self.load(subject, cx);
    }

    /// The strip slides from where it is drawn now to `index`.
    fn slide_strip(&mut self, index: usize) {
        let from = self.strip_center();
        if (from - index as f32).abs() > f32::EPSILON {
            self.strip_from = (from, Some(Instant::now()));
        }
    }

    /// Where the strip is centred in this frame: on its way from `strip_from` to the item.
    fn strip_center(&self) -> f32 {
        let to = self.subject.index as f32;
        let (from, Some(at)) = self.strip_from else { return to };
        let t = (at.elapsed().as_secs_f32() / STRIP_SLIDE.as_secs_f32()).min(1.);
        from + (to - from) * crate::components::motion::ease_out(t)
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
            Loaded::Picture(shown) => {
                let (width, height) = (shown.picture.width, shown.picture.height);
                Content::Picture { drawn: Drawn::shown(shown), width, height }
            }
            Loaded::Text(text) => {
                let list = ListState::new(text.lines.len(), ListAlignment::Top, px(400.));
                Content::Text { lines: Arc::new(text.lines), truncated: text.truncated, list }
            }
            Loaded::Pdf(document, page, ambient) => Content::Pdf(PdfView {
                document,
                page: 0,
                count: page.count,
                drawn: Some(Drawn::new(vec![page.frame], Some(ambient))),
                error: None,
                scrolled: 0.,
            }),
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
                Content::Media(MediaView { player: Some(player), frame: None, ambient: None, poster: poster.map(Drawn::shown), status })
            }
            Loaded::Folder => Content::Folder,
            Loaded::Other { poster, note } => Content::Other { poster: poster.map(Drawn::shown), note },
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
                self.retired.extend(media.frame.replace(render(vec![image::Frame::new(buffer)])));
            }
        }
        if let Some(ambient) = player.take_ambient() {
            self.retired.extend(media.ambient.replace(render(vec![image::Frame::new(ambient)])));
        }
        while self.retired.len() > 4 {
            cx.drop_image(self.retired.remove(0), None);
        }
        cx.notify();
    }

    /// Frees what the preview drew and stops its player.
    fn release(&mut self, cx: &mut App) {
        match std::mem::replace(&mut self.content, Content::Loading) {
            Content::Picture { drawn, .. } => drawn.release(cx),
            Content::Pdf(pdf) => {
                if let Some(drawn) = pdf.drawn {
                    drawn.release(cx);
                }
            }
            Content::Media(mut media) => {
                if let Some(player) = media.player.take() {
                    stop(player, cx);
                }
                for image in media.frame.into_iter().chain(media.ambient) {
                    cx.drop_image(image, None);
                }
                if let Some(poster) = media.poster {
                    poster.release(cx);
                }
            }
            Content::Other { poster: Some(poster), .. } => poster.release(cx),
            Content::Loading | Content::Text { .. } | Content::Folder | Content::Other { poster: None, .. } => {}
        }
        for image in self.retired.drain(..) {
            cx.drop_image(image, None);
        }
    }

    fn close(&mut self, _: &Close, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| workspace.close_quick_look(window, cx)).ok();
    }

    fn open_in_app(&mut self, _: &OpenInApp, window: &mut Window, cx: &mut Context<Self>) {
        let (target, item) = (PaneTarget(self.subject.pane), self.subject.item.clone());
        self.close(&Close, window, cx);
        self.workspace.update(cx, |workspace, cx| workspace.activate_item(target, item, cx)).ok();
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.activity(cx);
        let pane = self.subject.pane;
        // The workspace moves its cursor; `follow` then shows the new item.
        self.workspace.update(cx, |workspace, cx| workspace.quick_look_step(pane, delta, window, cx)).ok();
    }

    /// The pointer moved or a key was pressed: the controls show, and fade again later.
    fn activity(&mut self, cx: &mut Context<Self>) {
        self.chrome.last_activity = Instant::now();
        if !self.chrome.shown {
            self.chrome.shown = true;
            self.chrome.changed = Some(Instant::now());
            cx.notify();
        }
        self.arm_hide(cx);
    }

    fn arm_hide(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.chrome.hide_armed, true) {
            return;
        }
        let wait = CHROME_IDLE.saturating_sub(self.chrome.last_activity.elapsed()).max(Duration::from_millis(100));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                this.chrome.hide_armed = false;
                if this.chrome.hovered {
                    this.chrome.last_activity = Instant::now();
                }
                if this.chrome.last_activity.elapsed() < CHROME_IDLE {
                    this.arm_hide(cx);
                } else if this.chrome.shown {
                    this.chrome.shown = false;
                    this.chrome.changed = Some(Instant::now());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn chrome_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.chrome.hovered = hovered;
        if hovered {
            self.activity(cx);
        }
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
            let drawn = cx
                .background_executor()
                .spawn(async move {
                    document.render(page, width).map(|page| {
                        let ambient = picture::ambient(page.frame.buffer());
                        (page, ambient)
                    })
                })
                .await;
            this.update(cx, |this, cx| this.page_drawn(generation, page, drawn, cx)).ok();
        })
        .detach();
        self.activity(cx);
        cx.notify();
    }

    fn page_drawn(&mut self, generation: u64, page: usize, drawn: anyhow::Result<(pdf::Page, image::RgbaImage)>, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        let Content::Pdf(pdf) = &mut self.content else { return };
        // A later turn is on its way.
        if pdf.page != page {
            return;
        }
        match drawn {
            Ok((drawn, ambient)) => {
                if let Some(old) = pdf.drawn.replace(Drawn::new(vec![drawn.frame], Some(ambient))) {
                    old.release(cx);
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
        self.activity(cx);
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
