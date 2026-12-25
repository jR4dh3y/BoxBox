//! The preview at the top of the Details panel, as Dolphin's Information
//! panel and Nautilus' preview pane show one: the selected file itself,
//! loaded as Quick Look loads it, at the panel's width. Pictures, pages and
//! text open Quick Look when clicked.
//!
//! The preview takes its final shape as soon as the file is selected: the
//! file's thumbnail stands in, at the size the file will have, until the
//! file itself is drawn, so nothing grows or moves when it arrives. A video
//! keeps its thumbnail as its poster, as a web page's video does, until Play
//! or a seek; its player loads meanwhile, so Play starts at once.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, px, AnyElement, App, Bounds, Context, Div, MouseButton, MouseDownEvent, ObjectFit, Pixels, Render, RenderImage,
    ScrollEvent, SharedString, Window,
};

use super::content::{self, Load, Loaded, Room, Staged, Subject};
use super::pdf::Document;
use super::player::{self, clock, speaker, Playback, Player, Sound, Status};
use super::Drawn;
use crate::api::{Api, FileInfo, Purpose};
use crate::components::glass::{draggable, slider, slider_share, wheel_step, SliderDrag, SliderLook, SliderPointer};
use crate::components::skeleton;
use crate::format::Kind;
use crate::progress::Progress;
use crate::theme::*;
use crate::ui::icon;

/// Selection settles this long before its preview loads, so holding an
/// arrow key through a folder does not start a load per item.
const SETTLE: Duration = Duration::from_millis(80);
/// The volume slider's width.
const VOLUME_WIDTH: f32 = 56.;
/// Pictures past this edge are scaled down; the panel is never this wide.
const PICTURE_EDGE: u32 = 1600;
/// Lines of a text file the panel shows.
/// A page is drawn in widths of this step, so widening the panel redraws it now and then.
const PAGE_STEP: u32 = 256;

/// The pixel width a page is drawn at for a panel `device` pixels wide.
fn page_width(device: u32) -> u32 {
    device.div_ceil(PAGE_STEP).saturating_mul(PAGE_STEP).clamp(PAGE_STEP, PICTURE_EDGE)
}

/// What the panel draws a file as, known from its name before it loads.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Picture,
    Page,
    Video,
    Audio,
    Text,
}

impl Shape {
    /// By the type its provider gives, else the name the file is staged
    /// under: a Google Doc is previewed as a PDF. One that gives no bytes
    /// shows its icon.
    fn of(api: &Api, item: &FileInfo) -> Option<Self> {
        let representation = api.representation(item, Purpose::Preview);
        if item.is_dir || representation.unavailable().is_some() {
            return None;
        }
        let kind = representation.mime_type.as_deref().and_then(content::drawn_as);
        match kind.unwrap_or_else(|| Kind::of(&representation.name, false)) {
            Kind::Image => Some(Self::Picture),
            Kind::Pdf => Some(Self::Page),
            Kind::Video => Some(Self::Video),
            Kind::Audio => Some(Self::Audio),
            Kind::Text | Kind::Code | Kind::Script | Kind::Config | Kind::Web | Kind::Data | Kind::Diff => Some(Self::Text),
            _ => None,
        }
    }

    /// The tallest the preview is, for its width.
    fn tallest(self) -> f32 {
        match self {
            Self::Picture | Self::Page => 1.3,
            Self::Video | Self::Audio => 1.,
            Self::Text => 1.1,
        }
    }

    /// Its height for its width before the file or a thumbnail says: a
    /// photo, a portrait page, a wide video, square cover art.
    fn guess(self) -> f32 {
        match self {
            Self::Picture => 0.75,
            Self::Page => 1.414,
            Self::Video => 0.5625,
            Self::Audio | Self::Text => 1.,
        }
    }
}

/// What the panel shows of the file, once it is loaded.
enum Live {
    /// Not loaded yet, or a type the panel draws as its thumbnail.
    None,
    Picture(Drawn),
    /// The first lines.
    Text(Arc<Vec<SharedString>>),
    Page(Page),
    Media(Media),
}

/// A PDF's first page. The document stays open, so a wider panel draws it again.
struct Page {
    document: Document,
    drawn: Drawn,
    /// The pixel width `drawn` has.
    width: u32,
    /// A wider drawing on its way, or the last width that failed, which is not asked again.
    redraw: Redraw,
}

#[derive(Clone, Copy, PartialEq)]
enum Redraw {
    None,
    Pending(u32),
    Failed(u32),
}

impl Page {
    /// Whether a panel that wants `width` should draw the page again.
    fn wants(&self, width: u32) -> bool {
        width > self.width
            && match self.redraw {
                Redraw::None => true,
                Redraw::Pending(pending) => width > pending,
                Redraw::Failed(failed) => width != failed,
            }
    }
}

struct Media {
    player: Option<Player>,
    frame: Option<Arc<RenderImage>>,
    poster: Option<Drawn>,
    status: Status,
    /// Played or sought: the frames show from then on, not the poster.
    touched: bool,
    seeking: SliderDrag,
}

/// A file, as one listing reported it; a new listing of it keeps its preview.
#[derive(PartialEq)]
struct Key {
    api: usize,
    path: String,
    mod_time: Option<i64>,
    size: u64,
}

impl Key {
    fn new(api: &Arc<Api>, item: &FileInfo) -> Self {
        let (mod_time, size) = api.preview_stamp(item);
        Self { api: Arc::as_ptr(api) as usize, path: item.path.clone(), mod_time, size }
    }
}

/// The preview found it draws the file after all, or cannot, so the panel
/// swaps it with the file's icon. Frames redraw the preview alone.
pub(crate) struct LiveChanged;

impl gpui::EventEmitter<LiveChanged> for PanelPreview {}

/// The room the Details panel gives its preview, and its accent colour.
#[derive(Clone, Copy)]
pub(crate) struct Panel {
    /// Inside the panel's padding, in window pixels.
    pub(crate) width: f32,
    pub(crate) scale_factor: f32,
    pub(crate) accent: u32,
}

/// The preview was clicked: Quick Look opens on the file it shows, which
/// is the selected one, wherever the cursor is.
pub(crate) struct OpenInQuickLook;

impl gpui::EventEmitter<OpenInQuickLook> for PanelPreview {}

pub(crate) struct PanelPreview {
    key: Option<Key>,
    /// How the file is drawn; `None` when the panel shows its icon instead.
    shape: Option<Shape>,
    /// The file's thumbnail, from the folder's cache, which stands in until the file is drawn.
    thumbnail: Option<Arc<RenderImage>>,
    live: Live,
    /// Play was pressed before the player was ready.
    play_on_load: bool,
    /// A drag on the volume slider, which goes on while the player opens.
    turning_volume: SliderDrag,
    /// When the file was selected, for the placeholder's pulse.
    shown_at: std::time::Instant,
    /// Bumped per file, so a late load for an earlier one is dropped.
    generation: u64,
    /// Cancelled once the file changes, so a skipped server file stops copying.
    loading: Progress,
    _staged: Option<Staged>,
    /// The panel's inner width, set by the panel as it draws.
    width: f32,
    scale_factor: f32,
    accent: u32,
    mono: SharedString,
    seek_bar: Rc<Cell<Bounds<Pixels>>>,
    volume_bar: Rc<Cell<Bounds<Pixels>>>,
}

impl PanelPreview {
    pub(crate) fn new(accent: u32, mono: SharedString) -> Self {
        Self {
            key: None,
            shape: None,
            thumbnail: None,
            live: Live::None,
            play_on_load: false,
            turning_volume: SliderDrag::default(),
            shown_at: std::time::Instant::now(),
            generation: 0,
            loading: Progress::default(),
            _staged: None,
            width: 228.,
            scale_factor: 1.,
            accent,
            mono,
            seek_bar: Rc::default(),
            volume_bar: Rc::default(),
        }
    }

    fn is_live(&self) -> bool {
        !matches!(self.live, Live::None)
    }

    /// Whether the panel draws its file here; else the panel shows its icon.
    pub(crate) fn claims(&self) -> bool {
        self.shape.is_some()
    }

    #[cfg(test)]
    pub(crate) fn shown_path(&self) -> Option<&str> {
        self.key.as_ref().map(|key| key.path.as_str())
    }

    /// Shows `item` as `panel` has room for it, with `thumbnail` standing in
    /// until it loads, which it does once the selection settles.
    pub(crate) fn show(&mut self, api: &Arc<Api>, item: &FileInfo, thumbnail: Option<Arc<RenderImage>>, panel: Panel, cx: &mut Context<Self>) {
        let Panel { width, scale_factor, accent } = panel;
        self.width = width;
        self.accent = accent;
        self.scale_factor = scale_factor;
        let device = (width * scale_factor) as u32;
        let key = Key::new(api, item);
        if self.key.as_ref() == Some(&key) {
            let redraw = match &self.live {
                Live::Media(Media { player: Some(player), .. }) => {
                    player.fit(device, device);
                    None
                }
                Live::Page(page) if page.wants(page_width(device)) => Some(page_width(device)),
                _ => None,
            };
            if let Some(width) = redraw {
                self.redraw_page(width, cx);
            }
            self.thumbnail = thumbnail;
            return;
        }
        // After `clear`, which lets the old file's thumbnail go.
        self.clear(cx);
        self.thumbnail = thumbnail;
        self.key = Some(key);
        self.shape = Shape::of(api, item);
        self.shown_at = std::time::Instant::now();
        let generation = self.generation;
        self.loading = Progress::default();
        let progress = self.loading.clone();
        let subject = Subject { pane: 0, index: 0, api: api.clone(), item: item.clone() };
        let room = Room { page_width: page_width(device), picture_edge: PICTURE_EDGE, video: (device, device) };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            if this.update(cx, |this, _| this.generation != generation).unwrap_or(true) {
                return;
            }
            let mut load = Some(cx.background_executor().spawn(async move { content::load(&subject, room, &progress) }).await);
            this.update(cx, |this, cx| {
                if let Some(load) = load.take() {
                    this.loaded(generation, room.page_width, load, cx);
                }
            })
            .ok();
            if let Some(load) = load {
                cx.background_executor().spawn(async move { drop(load) }).detach();
            }
        })
        .detach();
    }

    /// The panel grew past the width its page was drawn at: it is drawn again
    /// once the panel settles, and the old one shows until then. A newer,
    /// wider request replaces this one; the document draws one page at a time.
    fn redraw_page(&mut self, width: u32, cx: &mut Context<Self>) {
        let generation = self.generation;
        let Live::Page(page) = &mut self.live else { return };
        page.redraw = Redraw::Pending(width);
        let pages = page.document.pages();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let current = |this: &mut Self| this.generation == generation && matches!(&this.live, Live::Page(page) if page.redraw == Redraw::Pending(width));
            if !this.update(cx, |this, _| current(this)).unwrap_or(false) {
                return;
            }
            let drawn = cx.background_executor().spawn(async move { pages.render(0, width) }).await;
            this.update(cx, |this, cx| {
                if !current(this) {
                    return;
                }
                let Live::Page(page) = &mut this.live else { return };
                match drawn {
                    Ok(frame) => {
                        std::mem::replace(&mut page.drawn, Drawn::new(vec![frame], None)).release(cx);
                        (page.width, page.redraw) = (width, Redraw::None);
                        cx.notify();
                    }
                    Err(error) => {
                        page.redraw = Redraw::Failed(width);
                        log::debug!("the panel could not draw the page wider: {error:#}");
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Nothing selected, or not one file: the preview lets its file go.
    pub(crate) fn clear(&mut self, cx: &mut App) {
        if self.key.is_none() && !self.is_live() {
            return;
        }
        self.generation += 1;
        self.loading.cancel();
        self.key = None;
        self.shape = None;
        self.thumbnail = None;
        self.play_on_load = false;
        self.turning_volume = SliderDrag::default();
        // The player or document goes first, then the server file's copy it
        // read, which Windows cannot delete while it is open.
        let mut staged = self._staged.take();
        match std::mem::replace(&mut self.live, Live::None) {
            Live::Picture(drawn) => drawn.release(cx),
            Live::Page(page) => {
                page.drawn.release(cx);
                super::let_go((page.document, staged.take()), cx);
            }
            Live::Media(mut media) => {
                if let Some(player) = media.player.take() {
                    super::let_go((player, staged.take()), cx);
                }
                if let Some(frame) = media.frame {
                    cx.drop_image(frame, None);
                }
                if let Some(poster) = media.poster {
                    poster.release(cx);
                }
            }
            Live::None | Live::Text(_) => {}
        }
        if staged.is_some() {
            super::let_go(staged, cx);
        }
    }

    /// Quick Look opened over it: the panel's player stops talking over it.
    pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
        // A Play pressed while it opened would start it hidden behind Quick Look.
        if std::mem::take(&mut self.play_on_load) {
            cx.notify();
        }
        // The player's own status: Play may have been pressed since the last refresh.
        if let Live::Media(Media { player: Some(player), .. }) = &self.live {
            if player.status().playback == Playback::Playing {
                player.set_playing(false);
                cx.notify();
            }
        }
    }

    fn loaded(&mut self, generation: u64, page_width: u32, load: Load, cx: &mut Context<Self>) {
        if generation != self.generation {
            cx.background_executor().spawn(async move { drop(load) }).detach();
            return;
        }
        self._staged = load._staged;
        let shape = self.shape;
        self.live = match load.loaded {
            Loaded::Picture(shown) => {
                self.shape = Some(Shape::Picture);
                Live::Picture(Drawn::new(shown.picture.frames, None))
            }
            Loaded::Text(text) => {
                self.shape = Some(Shape::Text);
                Live::Text(Arc::new(text.lines.into_iter().take(super::text::PREVIEW_LINES).collect()))
            }
            Loaded::Pdf(document, first) => {
                self.shape = Some(Shape::Page);
                Live::Page(Page { document, drawn: Drawn::new(vec![first], None), width: page_width, redraw: Redraw::None })
            }
            Loaded::Media(player, poster) => {
                // A volume set while the player opened, which it did not hear.
                let Sound { volume, muted } = player::sound();
                let opened = player.status();
                let turned = opened.volume != volume;
                if turned {
                    player.set_volume(volume);
                }
                // Setting the volume unmutes, so the mute is set again after it.
                if turned || opened.muted != muted {
                    player.set_muted(muted);
                }
                let touched = std::mem::take(&mut self.play_on_load);
                if touched {
                    player.set_playing(true);
                }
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
                let poster = poster.map(|poster| Drawn::new(poster.picture.frames, None));
                Live::Media(Media { player: Some(player), frame: None, poster, status, touched, seeking: SliderDrag::default() })
            }
            // The panel draws its icon instead.
            Loaded::Folder | Loaded::Other { .. } => {
                self.shape = None;
                Live::None
            }
        };
        if self.shape != shape {
            cx.emit(LiveChanged);
        }
        cx.notify();
    }

    fn media_changed(&mut self, generation: u64, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        let Live::Media(media) = &mut self.live else { return };
        let Some(player) = &media.player else { return };
        media.status = player.status();
        if let Some(frame) = player.take_frame() {
            if let Some(buffer) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra) {
                if let Some(old) = media.frame.replace(super::render(vec![image::Frame::new(buffer)])) {
                    cx.drop_image(old, None);
                }
            }
        }
        cx.notify();
    }

    fn toggle_playing(&mut self, cx: &mut Context<Self>) {
        match &mut self.live {
            Live::Media(media) => {
                let Some(player) = &media.player else { return };
                player.set_playing(player.status().playback != Playback::Playing);
                media.touched = true;
                media.status = player.status();
            }
            // Still opening: it plays as soon as it is ready.
            Live::None => self.play_on_load = !self.play_on_load,
            _ => return,
        }
        cx.notify();
    }

    fn toggle_muted(&mut self, cx: &mut Context<Self>) {
        match &mut self.live {
            Live::Media(Media { player: Some(player), status, .. }) => {
                player.set_muted(!player.status().muted);
                *status = player.status();
            }
            Live::None => {
                let sound = player::sound();
                player::set_sound(Sound { muted: !sound.muted, ..sound });
            }
            _ => return,
        }
        cx.notify();
    }

    fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        match &mut self.live {
            Live::Media(Media { player: Some(player), status, .. }) => {
                player.set_volume(volume);
                *status = player.status();
            }
            Live::None => player::set_sound(Sound { volume: volume.clamp(0., 1.), muted: false }),
            _ => return,
        }
        cx.notify();
    }

    /// The pointer on the seek bar, at `x`.
    fn seek_pointer(&mut self, x: Pixels, pointer: SliderPointer, cx: &mut Context<Self>) {
        let bar = self.seek_bar.get();
        let Live::Media(media) = &mut self.live else { return };
        if !media.seeking.follow(pointer) {
            return;
        }
        let (Some(duration), Some(player), Some(share)) = (media.status.duration, &media.player, slider_share(bar, x)) else { return };
        let position = duration.mul_f32(share);
        media.status.position = position;
        media.touched = true;
        player.seek(position);
        cx.notify();
    }

    /// The pointer on the volume slider, at `x`.
    fn volume_pointer(&mut self, x: Pixels, pointer: SliderPointer, cx: &mut Context<Self>) {
        let bar = self.volume_bar.get();
        // Before the player too, so a press or drag sets the volume it opens with.
        if !matches!(self.live, Live::Media(_) | Live::None) {
            return;
        }
        if let (true, Some(volume)) = (self.turning_volume.follow(pointer), slider_share(bar, x)) {
            self.set_volume(volume, cx);
        }
    }

    /// What the player plays at, or will open with.
    fn sound(&self) -> Sound {
        match &self.live {
            Live::Media(media) => Sound { volume: media.status.volume, muted: media.status.muted },
            _ => player::sound(),
        }
    }

    /// The box a picture `aspect` (height for width) tall takes: the panel's
    /// width, no taller than `tallest` widths.
    fn frame(&self, aspect: f32, tallest: f32) -> (f32, f32) {
        let aspect = aspect.max(0.01);
        let height = (self.width * aspect).min(self.width * tallest);
        (height / aspect, height)
    }

    /// `image` in the box its shape takes, or the shape's guess pulsing while
    /// nothing is there yet.
    fn framed(&self, image: Option<&Arc<RenderImage>>, shape: Shape) -> Div {
        let aspect = image.map_or(shape.guess(), |image| {
            let pixels = image.size(0);
            pixels.height.0.max(1) as f32 / pixels.width.0.max(1) as f32
        });
        let (width, height) = self.frame(aspect, shape.tallest());
        let picture = div().w(px(width)).h(px(height)).rounded(px(6.)).overflow_hidden();
        let picture = match image {
            Some(image) => picture.child(img(image.clone()).size_full().object_fit(ObjectFit::Fill)),
            None => picture.child(skeleton::pulse(("details-preview-wait", self.generation as usize), div().size_full().bg(c(SURFACE_TERTIARY)), skeleton::Wait::Since(self.shown_at))),
        };
        div().flex().justify_center().child(picture)
    }

    /// Video or audio: its picture, then Play, the seek bar, the time and the
    /// volume. They are all there while the player opens, so nothing moves
    /// when it is ready, and Play pressed meanwhile plays once it is.
    fn media(&self, shape: Shape, cx: &mut Context<Self>) -> AnyElement {
        let media = match &self.live {
            Live::Media(media) => Some(media),
            _ => None,
        };
        let status = media.map_or_else(|| Status { muted: self.sound().muted, volume: self.sound().volume, ..Status::default() }, |media| media.status.clone());
        if let Playback::Failed(reason) = &status.playback {
            return div().text_color(c(TEXT_MUTED)).child(reason.clone()).into_any_element();
        }
        let playing = status.playback == Playback::Playing || (media.is_none() && self.play_on_load);
        // The thumbnail is the poster until Play or a seek; then the frames.
        let poster = media.and_then(|media| media.poster.as_ref()).map(|poster| &poster.image).or(self.thumbnail.as_ref());
        let frame = media.and_then(|media| media.frame.as_ref());
        let picture = match media {
            Some(media) if media.touched || poster.is_none() => frame.or(poster),
            _ => poster.or(frame),
        };
        let toggle = cx.listener(|this, _: &MouseDownEvent, _, cx| this.toggle_playing(cx));
        let screen = match (picture, shape) {
            (None, Shape::Audio) => None,
            (picture, _) => Some(
                self.framed(picture, shape).relative().child(
                    // A paused video says it plays; a playing one keeps its picture clear.
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, toggle)
                        .when(!playing, |cover| {
                            cover.child(div().w(px(48.)).h(px(34.)).rounded(px(8.)).bg(gpui::black().opacity(0.55)).flex().items_center().justify_center().child(icon("play", 20., gpui::white().into())))
                        }),
                ),
            ),
        };
        let share = match status.duration {
            Some(duration) if !duration.is_zero() => (status.position.as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.),
            _ => 0.,
        };
        let surface = || SliderLook::Surface { track: c(BORDER_PRIMARY).into() };
        let seek = draggable(slider("details-seek", share, c(self.accent).into(), surface(), self.seek_bar.clone()), cx, Self::seek_pointer).flex_1().min_w(px(40.));
        let level = if status.muted { 0. } else { status.volume };
        let volume = draggable(slider("details-volume", level, c(TEXT_SECONDARY).into(), surface(), self.volume_bar.clone()), cx, Self::volume_pointer)
            .flex_none()
            .w(px(VOLUME_WIDTH))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let sound = this.sound();
                this.set_volume(if sound.muted { 0. } else { sound.volume } + wheel_step(event), cx);
            }));
        let button = |id: &'static str, glyph: &'static str| {
            div().id(id).flex_none().size(px(24.)).flex().items_center().justify_center().rounded(px(4.)).cursor_pointer().hover(|style| style.bg(c(SURFACE_TERTIARY))).child(icon(glyph, 14., c(TEXT_PRIMARY)))
        };
        let transport = div()
            .mt(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(c(TEXT_SECONDARY))
            .child(button("details-play", if playing { "pause" } else { "play" }).on_click(cx.listener(|this, _, _, cx| this.toggle_playing(cx))))
            .child(seek);
        // The panel is narrow: the time and the volume go on a row of their own.
        let sound = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(c(TEXT_SECONDARY))
            .child(div().flex_1().pl(px(4.)).child(format!("{} / {}", clock(status.position), clock(status.duration.unwrap_or_default()))))
            .child(button("details-mute", speaker(status.muted, status.volume)).on_click(cx.listener(|this, _, _, cx| this.toggle_muted(cx))))
            .child(volume);
        div().flex().flex_col().children(screen).child(transport).child(sound).into_any_element()
    }
}

/// A click on a picture, page or text: Quick Look on that file, larger.
fn opens_quick_look(element: Div, cx: &mut Context<PanelPreview>) -> gpui::Stateful<Div> {
    element.id("details-preview-open").debug_selector(|| "details-preview-open".into()).cursor_pointer().on_click(cx.listener(|_, _, _, cx| cx.emit(OpenInQuickLook)))
}

impl Render for PanelPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shape) = self.shape else { return div().into_any_element() };
        match (&self.live, shape) {
            (Live::Picture(drawn) | Live::Page(Page { drawn, .. }), _) => opens_quick_look(self.framed(Some(&drawn.image), shape), cx).into_any_element(),
            (_, Shape::Picture | Shape::Page) => opens_quick_look(self.framed(self.thumbnail.as_ref(), shape), cx).into_any_element(),
            (_, Shape::Video | Shape::Audio) => self.media(shape, cx),
            (live, Shape::Text) => {
                let lines = match live {
                    Live::Text(lines) => Some(lines.clone()),
                    _ => None,
                };
                // As tall as it can be from the start, so the lines arriving do not move what is below.
                opens_quick_look(
                    div()
                        .w(px(self.width))
                        .h(px(self.width * Shape::Text.tallest()))
                        .overflow_hidden()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(c(BORDER_SECONDARY))
                        .bg(c(SURFACE_PRIMARY))
                        .p(px(8.))
                        .font_family(self.mono.clone())
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .text_color(c(TEXT_SECONDARY))
                        .children(lines.iter().flat_map(|lines| lines.iter()).map(|line| div().whitespace_nowrap().overflow_hidden().child(if line.is_empty() { SharedString::from(" ") } else { line.clone() }))),
                    cx,
                )
                .into_any_element()
            }
        }
    }
}
