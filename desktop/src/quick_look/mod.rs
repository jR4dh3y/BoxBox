//! Quick Look: Space on a file shows it over the folder, inside the window,
//! as macOS's Quick Look and Windows' Peek do. Pictures, text, PDFs, video and
//! audio are drawn here; any other type shows the system's thumbnail or its
//! icon. There is no title bar: the name, the controls and a strip of the
//! folder's items sit on a band at the bottom that fades away while the
//! pointer rests and comes back when it moves. Pictures and PDFs zoom, PDFs
//! scroll through every page, and text sizes up and down. The preview follows
//! the pane's cursor, so the arrow keys and the strip step through the folder.
//! Space or Escape closes it, and Enter opens the file in its app.
//!
//! `panel.rs` shows the same previews, smaller, in the Details panel.

mod band;
mod content;
mod pages;
pub(crate) mod panel;
pub(crate) mod pdf;
pub(crate) mod picture;
pub(crate) mod player;
mod reader;
pub(crate) mod syntax;
mod text;
mod view;
mod zoom;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    actions, point, px, size, App, Bounds, Context, Entity, FocusHandle, KeyBinding, Pixels, Point, RenderImage, ScrollDelta, ScrollWheelEvent,
    SharedString, Subscription, WeakEntity, Window,
};

pub(crate) use band::STRIP_H;
pub(crate) use content::Subject;
pub(crate) use view::white as glass;
use content::{Load, Loaded, Room, Shown};
use pages::PdfView;
use player::{Player, Status};
use reader::{TextScroll, TextView};
use crate::components::glass::{slider_share, SliderDrag, SliderPointer};
use zoom::Zoom;

use crate::workspace::operations::PaneTarget;
use crate::workspace::Workspace;

actions!(
    quick_look,
    [
        Close, Dismiss, OpenInApp, Previous, Next, PreviousPage, NextPage, FirstPage, LastPage, TogglePlaying, ZoomIn, ZoomOut, ZoomFit, ZoomActual, Rotate, RotateBack,
        OpenFind, FindNext, FindPrevious, ToggleWrap, CopyText, SelectAllText
    ]
);

/// "Loading…" waits this long, so a quick load never flashes it.
const LOADING_DELAY: Duration = Duration::from_millis(150);
/// The controls fade away after the pointer and keys rest this long.
const CHROME_IDLE: Duration = Duration::from_millis(2500);
/// How long the controls take to fade in or out.
const CHROME_FADE: Duration = Duration::from_millis(220);
/// How long the strip takes to slide to the next item.
const STRIP_SLIDE: Duration = Duration::from_millis(240);
/// A wheel's line, in pixels.
const LINE: f32 = 48.;
/// Room around the file, inside the window.
pub(crate) const MARGIN_X: f32 = 56.;
pub(crate) const MARGIN_Y: f32 = 36.;
/// Text sizes, in pixels.
const TEXT_SIZE: f32 = 13.;
const TEXT_SIZES: (f32, f32) = (9., 32.);

pub fn bind_keys(cx: &mut App) {
    // Typed into Find, these are letters, not commands.
    let context = Some("QuickLook && !TextField");
    let find = Some("QuickLook");
    cx.bind_keys([
        KeyBinding::new("ctrl-f", OpenFind, find),
        KeyBinding::new("/", OpenFind, context),
        KeyBinding::new("f3", FindNext, find),
        KeyBinding::new("ctrl-g", FindNext, find),
        KeyBinding::new("shift-f3", FindPrevious, find),
        KeyBinding::new("ctrl-shift-g", FindPrevious, find),
        KeyBinding::new("shift-enter", FindPrevious, Some("QuickLookFind")),
        KeyBinding::new("alt-z", ToggleWrap, context),
        KeyBinding::new("w", ToggleWrap, context),
        KeyBinding::new("ctrl-c", CopyText, context),
        KeyBinding::new("ctrl-a", SelectAllText, context),
        KeyBinding::new("shift-r", RotateBack, context),
        KeyBinding::new("space", Close, context),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("enter", OpenInApp, context),
        KeyBinding::new("left", Previous, context),
        KeyBinding::new("up", Previous, context),
        KeyBinding::new("right", Next, context),
        KeyBinding::new("down", Next, context),
        KeyBinding::new("pageup", PreviousPage, context),
        KeyBinding::new("pagedown", NextPage, context),
        KeyBinding::new("home", FirstPage, context),
        KeyBinding::new("end", LastPage, context),
        KeyBinding::new("k", TogglePlaying, context),
        KeyBinding::new("=", ZoomIn, context),
        KeyBinding::new("+", ZoomIn, context),
        KeyBinding::new("shift-=", ZoomIn, context),
        KeyBinding::new("ctrl-=", ZoomIn, context),
        KeyBinding::new("ctrl-+", ZoomIn, context),
        KeyBinding::new("-", ZoomOut, context),
        KeyBinding::new("ctrl--", ZoomOut, context),
        KeyBinding::new("0", ZoomFit, context),
        KeyBinding::new("ctrl-0", ZoomFit, context),
        KeyBinding::new("1", ZoomActual, context),
        KeyBinding::new("r", Rotate, context),
    ]);
}

/// The look Quick Look takes from the workspace.
pub(crate) struct Style {
    pub(crate) sans: SharedString,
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
        crate::gpu_images::release(self.image, cx);
        if let Some(ambient) = self.ambient {
            crate::gpu_images::release(ambient, cx);
        }
    }
}

pub(crate) enum Content {
    Loading,
    Picture(PictureView),
    Text(TextView),
    Pdf(PdfView),
    Media(MediaView),
    Folder,
    Other { poster: Option<Drawn>, note: Option<String> },
}

pub(crate) struct PictureView {
    drawn: Drawn,
    /// The picture's own size, as it is turned now.
    width: u32,
    height: u32,
    zoom: Zoom,
    rotating: bool,
    /// Quarter turns clockwise asked for while one was being made, modulo four.
    queued_turns: u8,
    /// Where the pointer was at the last step of a drag that moves the picture.
    dragging: Option<Point<Pixels>>,
}

impl PictureView {
    /// Its size at 100 %, in window pixels.
    fn natural(&self, scale_factor: f32) -> (f32, f32) {
        (self.width as f32 / scale_factor, self.height as f32 / scale_factor)
    }
}

pub(crate) struct MediaView {
    /// Taken out to be stopped off the UI thread.
    player: Option<Player>,
    frame: Option<Arc<RenderImage>>,
    poster: Option<Drawn>,
    status: Status,
    seeking: SliderDrag,
    turning_volume: SliderDrag,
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
    /// Where the file is shown, and the window's scale, as of the last frame.
    stage: Bounds<Pixels>,
    scale_factor: f32,
    /// The seek bar's bounds in the last frame, for clicks on it.
    seek_bar: Rc<Cell<Bounds<Pixels>>>,
    volume_bar: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the icon shown is still being made by the workspace.
    icon_waiting: Cell<bool>,
    chrome: Chrome,
    /// Where the strip was centred when it started sliding to the current item.
    strip_from: (f32, Option<Instant>),
    /// Since when the pointer rests on the name, which then scrolls if it is cut.
    name_hovered: Option<Instant>,
    /// From Space to the first preview drawn, when profiling.
    journey: Option<crate::profile::Journey>,
    /// Where the pointer is, which a pinch zooms about.
    pointer: Point<Pixels>,
    /// How far a pinch has turned since its last quarter turn, in degrees.
    twist: f32,
    _pinches: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// A pinch turned this far, in degrees, turns the picture or pages a quarter.
const TWIST: f32 = 40.;

/// Whether the bottom band shows, and when that last changed, for its fade.
struct Chrome {
    shown: bool,
    changed: Option<Instant>,
    last_activity: Instant,
    hovered: bool,
    hide_armed: bool,
}

/// Where the file is shown in a window of `viewport`.
fn stage(viewport: gpui::Size<Pixels>) -> Bounds<Pixels> {
    let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
    Bounds::new(point(px(MARGIN_X), px(MARGIN_Y)), size(px((width - MARGIN_X * 2.).max(1.)), px((height - MARGIN_Y * 2.).max(1.))))
}

/// The wheel's zoom: a notch is a step, and a touchpad's pixels zoom smoothly.
fn wheel_zoom(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(lines) => 1.2f32.powf(lines.y),
        ScrollDelta::Pixels(pixels) => (f32::from(pixels.y) / 240.).exp(),
    }
}

impl QuickLook {
    pub(crate) fn new(subject: Subject, workspace: Entity<Workspace>, style: Style, journey: Option<crate::profile::Journey>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let subscriptions = vec![cx.observe(&workspace, |this, workspace, cx| this.follow(workspace, cx)), cx.on_release(|this, cx| this.release(cx))];
        let strip_from = (subject.index as f32, None);
        let pinches = crate::gestures::listen(window).map(|pinches| {
            cx.spawn(async move |this, cx| {
                while let Ok(pinch) = pinches.recv().await {
                    if this.update(cx, |this, cx| this.pinch(pinch, cx)).is_err() {
                        break;
                    }
                }
            })
        });
        let viewport = window.viewport_size();
        let mut quick_look = Self {
            workspace: workspace.downgrade(),
            subject: subject.clone(),
            content: Content::Loading,
            generation: 0,
            shown_at: Instant::now(),
            _staged: None,
            focus,
            style,
            stage: stage(window.viewport_size()),
            scale_factor: window.scale_factor(),
            seek_bar: Rc::default(),
            volume_bar: Rc::default(),
            icon_waiting: Cell::new(false),
            chrome: Chrome { shown: true, changed: None, last_activity: Instant::now(), hovered: false, hide_armed: false },
            strip_from,
            name_hovered: None,
            journey,
            pointer: point(viewport.width / 2., viewport.height / 2.),
            twist: 0.,
            _pinches: pinches,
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
            Content::Picture(picture) => format!("picture {name}: {}x{}", picture.width, picture.height),
            Content::Text(text) => format!("text {name}: {}", text.lines.iter().map(|line| line.as_ref()).collect::<Vec<&str>>().join("\n")),
            Content::Pdf(pdf) => format!("pdf {name}: {} pages", pdf.count()),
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

    /// The room a PDF scrolls in: the stage's width, the window's full height.
    fn pdf_room(&self) -> Bounds<Pixels> {
        Bounds::new(point(self.stage.left(), px(0.)), size(self.stage.size.width, self.stage.size.height + px(MARGIN_Y * 2.)))
    }

    fn load(&mut self, subject: Subject, cx: &mut Context<Self>) {
        self.release(cx);
        self.generation += 1;
        let generation = self.generation;
        self.subject = subject.clone();
        self.content = Content::Loading;
        self.shown_at = Instant::now();
        self.name_hovered = None;
        let pdf = pages::layout(&[(1., 1.)], f32::from(self.stage.size.width), 1.);
        let device = |length: Pixels| (f32::from(length) * self.scale_factor) as u32;
        let room = Room {
            page_width: ((pdf.column * self.scale_factor) as u32).clamp(600, 2400),
            picture_edge: picture::MAX_EDGE,
            video: (device(self.stage.size.width), device(self.stage.size.height)),
        };
        let loading = cx.background_executor().spawn(async move { content::load(&subject, room) });
        cx.spawn(async move |this, cx| {
            let mut load = Some(loading.await);
            this.update(cx, |this, cx| {
                if let Some(load) = load.take() {
                    this.loaded(generation, load, cx);
                }
            })
            .ok();
            // Quick Look closed meanwhile: its player or helper stops off the UI thread.
            if let Some(load) = load {
                cx.background_executor().spawn(async move { drop(load) }).detach();
            }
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
            cx.background_executor().spawn(async move { drop(load) }).detach();
            return;
        }
        crate::profile::ready(self.journey.take());
        self._staged = load._staged;
        self.content = match load.loaded {
            Loaded::Picture(shown) => {
                let (width, height) = (shown.picture.width, shown.picture.height);
                Content::Picture(PictureView { drawn: Drawn::shown(shown), width, height, zoom: Zoom::default(), rotating: false, queued_turns: 0, dragging: None })
            }
            Loaded::Text(text) => Content::Text(TextView::new(text)),
            Loaded::Pdf(document, first) => Content::Pdf(PdfView::new(document, first, self.pdf_room(), self.scale_factor)),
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
                // Opened paused, so a file left before it loaded never plays.
                player.set_playing(true);
                let status = player.status();
                Content::Media(MediaView { player: Some(player), frame: None, poster: poster.map(Drawn::shown), status, seeking: SliderDrag::default(), turning_volume: SliderDrag::default() })
            }
            Loaded::Folder => Content::Folder,
            Loaded::Other { poster, note } => Content::Other { poster: poster.map(Drawn::shown), note },
        };
        self.draw_pages(cx);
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
                    crate::gpu_images::release(old, cx);
                }
            }
        }
        cx.notify();
    }

    /// Frees what the preview drew and stops its player or helper, then removes
    /// a server file's copy, which Windows cannot delete while it is open.
    fn release(&mut self, cx: &mut App) {
        let mut staged = self._staged.take();
        match std::mem::replace(&mut self.content, Content::Loading) {
            Content::Picture(picture) => picture.drawn.release(cx),
            Content::Pdf(pdf) => {
                for page in pdf.pages.into_values() {
                    page.drawn.release(cx);
                }
                let_go((pdf.document, staged.take()), cx);
            }
            Content::Media(mut media) => {
                if let Some(player) = media.player.take() {
                    let_go((player, staged.take()), cx);
                }
                if let Some(frame) = media.frame {
                    crate::gpu_images::release(frame, cx);
                }
                if let Some(poster) = media.poster {
                    poster.release(cx);
                }
            }
            Content::Other { poster: Some(poster), .. } => poster.release(cx),
            Content::Loading | Content::Text(_) | Content::Folder | Content::Other { poster: None, .. } => {}
        }
        if staged.is_some() {
            let_go(staged, cx);
        }
    }

    /// Escape: hides Find first, then closes.
    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_find(window, cx) {
            self.close(&Close, window, cx);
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

    fn name_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.name_hovered = hovered.then(Instant::now);
        cx.notify();
    }

    /// The wheel: zooms a picture, scrolls or (with Ctrl) zooms a PDF, and sizes text with Ctrl.
    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        self.activity(cx);
        let delta = event.delta.pixel_delta(px(LINE));
        let (stage, scale_factor) = (self.stage, self.scale_factor);
        match &mut self.content {
            Content::Picture(picture) => {
                let natural = picture.natural(scale_factor);
                // A mouse wheel zooms, as in Windows Photos; a touchpad moves a zoomed picture.
                if event.modifiers.control || matches!(event.delta, ScrollDelta::Lines(_)) {
                    picture.zoom.zoom_by(wheel_zoom(event.delta), event.position, natural, stage);
                } else {
                    picture.zoom.pan((f32::from(delta.x), f32::from(delta.y)), natural, stage);
                }
            }
            Content::Pdf(pdf) => {
                if event.modifiers.control {
                    pdf.zoom_by(wheel_zoom(event.delta), Some(event.position));
                } else if event.modifiers.shift {
                    pdf.scroll_by((f32::from(delta.y), 0.));
                } else {
                    pdf.scroll_by((f32::from(delta.x), f32::from(delta.y)));
                }
                self.draw_pages(cx);
            }
            Content::Text(text) if event.modifiers.control => {
                let step = if f32::from(delta.y) > 0. { 1. } else { -1. };
                text.size = (text.size + step).clamp(TEXT_SIZES.0, TEXT_SIZES.1);
            }
            _ => return,
        }
        cx.notify();
    }

    /// The zoom buttons and keys: by a step, back to fitted, or to 100 %.
    fn zoom(&mut self, change: ZoomChange, cx: &mut Context<Self>) {
        self.activity(cx);
        let (stage, scale_factor) = (self.stage, self.scale_factor);
        match &mut self.content {
            Content::Picture(picture) => {
                let natural = picture.natural(scale_factor);
                let center = stage.center();
                match change {
                    ZoomChange::In => picture.zoom.zoom_by(zoom::STEP, center, natural, stage),
                    ZoomChange::Out => picture.zoom.zoom_by(1. / zoom::STEP, center, natural, stage),
                    ZoomChange::Fit => picture.zoom = Zoom::default(),
                    ZoomChange::Actual => picture.zoom.zoom_to(1., center, natural, stage),
                }
            }
            Content::Pdf(pdf) => {
                match change {
                    ZoomChange::In => pdf.zoom_by(zoom::STEP, None),
                    ZoomChange::Out => pdf.zoom_by(1. / zoom::STEP, None),
                    ZoomChange::Fit | ZoomChange::Actual => pdf.zoom_to(1., None),
                }
                self.draw_pages(cx);
            }
            Content::Text(text) => {
                text.size = match change {
                    ZoomChange::In => text.size + 1.,
                    ZoomChange::Out => text.size - 1.,
                    ZoomChange::Fit | ZoomChange::Actual => TEXT_SIZE,
                }
                .clamp(TEXT_SIZES.0, TEXT_SIZES.1);
            }
            _ => return,
        }
        cx.notify();
    }

    /// Turns a picture or a PDF's pages a quarter, for viewing; the file is unchanged.
    fn rotate(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        self.activity(cx);
        if let Content::Pdf(pdf) = &mut self.content {
            pdf.rotate(clockwise);
            self.turn_pages(clockwise, cx);
            cx.notify();
            return;
        }
        let generation = self.generation;
        let Content::Picture(picture) = &mut self.content else { return };
        if std::mem::replace(&mut picture.rotating, true) {
            picture.queued_turns = (picture.queued_turns + if clockwise { 1 } else { 3 }) % 4;
            return;
        }
        let image = picture.drawn.image.clone();
        cx.spawn(async move |this, cx| {
            let turned = cx.background_executor().spawn(async move { picture::turned(&image, clockwise).map(Shown::new) }).await;
            this.update(cx, |this, cx| {
                if generation != this.generation {
                    return;
                }
                let Content::Picture(picture) = &mut this.content else { return };
                picture.rotating = false;
                if let Some(shown) = turned {
                    std::mem::replace(&mut picture.drawn, Drawn::shown(shown)).release(cx);
                    std::mem::swap(&mut picture.width, &mut picture.height);
                    picture.zoom = picture.zoom.turned(clockwise);
                }
                let queued = std::mem::take(&mut picture.queued_turns);
                cx.notify();
                // Three turns one way are one the other.
                match queued {
                    3 => this.rotate(false, cx),
                    turns => (0..turns).for_each(|_| this.rotate(true, cx)),
                }
            })
            .ok();
        })
        .detach();
    }

    /// A step of a touchpad pinch: spreading zooms about the pointer, and
    /// turning past `TWIST` turns a quarter, as Preview and Loupe do.
    fn pinch(&mut self, pinch: crate::gestures::Pinch, cx: &mut Context<Self>) {
        use crate::gestures::Pinch;
        self.activity(cx);
        let Pinch::Update { scale, rotation } = pinch else {
            self.twist = 0.;
            return;
        };
        let (stage, scale_factor, at) = (self.stage, self.scale_factor, self.pointer);
        match &mut self.content {
            Content::Picture(picture) => {
                let natural = picture.natural(scale_factor);
                picture.zoom.zoom_by(scale, at, natural, stage);
            }
            Content::Pdf(pdf) => {
                pdf.zoom_by(scale, Some(at));
                self.draw_pages(cx);
            }
            Content::Text(text) => text.size = (text.size * scale).clamp(TEXT_SIZES.0, TEXT_SIZES.1),
            _ => return,
        }
        if matches!(self.content, Content::Picture(_) | Content::Pdf(_)) {
            self.twist += rotation;
            if self.twist.abs() >= TWIST {
                let clockwise = self.twist > 0.;
                // Counted afresh, so turning back a little does not undo it.
                self.twist = 0.;
                self.rotate(clockwise, cx);
            }
        }
        cx.notify();
    }

    /// A press on the picture: a double click zooms in or back, and a press on a zoomed one starts moving it.
    fn press_picture(&mut self, event: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        let (stage, scale_factor) = (self.stage, self.scale_factor);
        let Content::Picture(picture) = &mut self.content else { return };
        let natural = picture.natural(scale_factor);
        if event.click_count == 2 {
            picture.zoom.toggle(event.position, natural, stage);
            picture.dragging = None;
        } else if picture.zoom.pans(natural, stage) {
            picture.dragging = Some(event.position);
        }
        cx.notify();
    }

    fn drag(&mut self, event: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        let (stage, scale_factor) = (self.stage, self.scale_factor);
        let Content::Picture(picture) = &mut self.content else { return };
        let Some(from) = picture.dragging else { return };
        if event.pressed_button != Some(gpui::MouseButton::Left) {
            picture.dragging = None;
            return;
        }
        let natural = picture.natural(scale_factor);
        picture.zoom.pan((f32::from(event.position.x - from.x), f32::from(event.position.y - from.y)), natural, stage);
        picture.dragging = Some(event.position);
        cx.notify();
    }

    fn release_drag(&mut self, cx: &mut Context<Self>) {
        self.release_text();
        if let Content::Picture(picture) = &mut self.content {
            if picture.dragging.take().is_some() {
                cx.notify();
            }
        }
    }

    fn turn_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.scroll_text(TextScroll::Pages(delta as f32), cx) {
            return;
        }
        self.activity(cx);
        let Content::Pdf(pdf) = &mut self.content else { return };
        pdf.turn(delta);
        self.draw_pages(cx);
        cx.notify();
    }

    fn page_end(&mut self, end: bool, cx: &mut Context<Self>) {
        if self.scroll_text(if end { TextScroll::End } else { TextScroll::Start }, cx) {
            return;
        }
        self.activity(cx);
        let Content::Pdf(pdf) = &mut self.content else { return };
        pdf.scroll_to_end(end);
        self.draw_pages(cx);
        cx.notify();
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
        let Content::Media(media) = &mut self.content else { return };
        let Some(player) = &media.player else { return };
        player.set_muted(!player.status().muted);
        media.status = player.status();
        cx.notify();
    }

    /// The pointer on the seek bar, at `x`.
    fn seek_pointer(&mut self, x: Pixels, pointer: SliderPointer, cx: &mut Context<Self>) {
        let Content::Media(media) = &mut self.content else { return };
        if media.seeking.follow(pointer) {
            self.seek_at(x, cx);
        }
    }

    /// The pointer on the volume slider, at `x`.
    fn volume_pointer(&mut self, x: Pixels, pointer: SliderPointer, cx: &mut Context<Self>) {
        let bar = self.volume_bar.get();
        let Content::Media(media) = &mut self.content else { return };
        if !media.turning_volume.follow(pointer) {
            return;
        }
        if let Some(volume) = slider_share(bar, x) {
            self.set_volume(volume, cx);
        }
    }

    /// The wheel over the volume slider.
    fn step_volume(&mut self, step: f32, cx: &mut Context<Self>) {
        let Content::Media(media) = &self.content else { return };
        let from = if media.status.muted { 0. } else { media.status.volume };
        self.set_volume(from + step, cx);
    }

    fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.activity(cx);
        let Content::Media(media) = &mut self.content else { return };
        let Some(player) = &media.player else { return };
        player.set_volume(volume);
        media.status = player.status();
        cx.notify();
    }

    /// A press or drag at `x` on the seek bar.
    fn seek_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Content::Media(media) = &mut self.content else { return };
        let Some(duration) = media.status.duration else { return };
        let Some(share) = slider_share(self.seek_bar.get(), x) else { return };
        let position = duration.mul_f32(share);
        media.status.position = position;
        if let Some(player) = &media.player {
            player.seek(position);
        }
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum ZoomChange {
    In,
    Out,
    Fit,
    Actual,
}

/// GPUI's image for BGRA frames.
fn render(frames: Vec<image::Frame>) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(frames))
}

/// Stopping a helper waits for it, and removing a file's copy touches the
/// disk, so both happen off the UI thread, in the order given.
pub(super) fn let_go(parts: impl Send + 'static, cx: &App) {
    cx.background_executor().spawn(async move { drop(parts) }).detach();
}
