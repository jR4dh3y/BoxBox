//! The preview at the top of the Details panel, as Dolphin's Information
//! panel and Nautilus' preview pane show one: the selected file itself,
//! loaded as Quick Look loads it, at the panel's width. Video and audio wait
//! paused on their first frame or cover until Play. Pictures, pages and text
//! open Quick Look when clicked. Until the preview is loaded, and for types it
//! cannot draw, the panel keeps the file's thumbnail or icon.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, px, AnyElement, App, Bounds, Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels,
    Render, RenderImage, SharedString, Window,
};

use super::content::{self, Load, Loaded, Room, Staged, Subject};
use super::pdf::Document;
use super::player::{clock, Playback, Player, SeekGesture, SeekPointer, Status};
use super::Drawn;
use crate::api::{Api, FileInfo};
use crate::components::glass::{seek_bar, SeekLook};
use crate::theme::*;
use crate::ui::icon;

/// Selection settles this long before its preview loads, so stepping
/// through a folder shows thumbnails and loads only where it stops.
const SETTLE: Duration = Duration::from_millis(180);
/// Pictures past this edge are scaled down; the panel is never this wide.
const PICTURE_EDGE: u32 = 1600;
/// Lines of a text file the panel shows.
const TEXT_LINES: usize = 40;
/// A page is drawn in widths of this step, so widening the panel redraws it now and then.
const PAGE_STEP: u32 = 256;

/// The pixel width a page is drawn at for a panel `device` pixels wide.
fn page_width(device: u32) -> u32 {
    device.div_ceil(PAGE_STEP).saturating_mul(PAGE_STEP).clamp(PAGE_STEP, PICTURE_EDGE)
}

/// What the panel shows of the file, once it is loaded.
enum Live {
    /// Not loaded yet, or a type the panel draws as its thumbnail.
    None,
    Picture(Drawn),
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
    seeking: SeekGesture,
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
        Self { api: Arc::as_ptr(api) as usize, path: item.path.clone(), mod_time: item.mod_time, size: item.size }
    }
}

/// The preview started or stopped drawing the file, so the panel swaps it
/// with the thumbnail. Frames redraw the preview alone.
pub(crate) struct LiveChanged;

impl gpui::EventEmitter<LiveChanged> for PanelPreview {}

/// The preview was clicked: Quick Look opens on the file it shows, which
/// is the selected one, wherever the cursor is.
pub(crate) struct OpenInQuickLook;

impl gpui::EventEmitter<OpenInQuickLook> for PanelPreview {}

pub(crate) struct PanelPreview {
    key: Option<Key>,
    live: Live,
    /// Bumped per file, so a late load for an earlier one is dropped.
    generation: u64,
    _staged: Option<Staged>,
    /// The panel's inner width, set by the panel as it draws.
    width: f32,
    scale_factor: f32,
    accent: u32,
    mono: SharedString,
    seek_bar: Rc<Cell<Bounds<Pixels>>>,
    /// Frames replaced but perhaps still on screen; freed a frame later.
    retired: Vec<Arc<RenderImage>>,
}

impl PanelPreview {
    pub(crate) fn new(accent: u32, mono: SharedString) -> Self {
        Self { key: None, live: Live::None, generation: 0, _staged: None, width: 228., scale_factor: 1., accent, mono, seek_bar: Rc::default(), retired: Vec::new() }
    }

    /// Whether the file is drawn here; until then the panel shows its thumbnail.
    pub(crate) fn is_live(&self) -> bool {
        !matches!(self.live, Live::None)
    }

    /// Shows `item`, `width` pixels wide, loading it once the selection settles.
    pub(crate) fn show(&mut self, api: &Arc<Api>, item: &FileInfo, width: f32, accent: u32, scale_factor: f32, cx: &mut Context<Self>) {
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
            return;
        }
        self.clear(cx);
        self.key = Some(key);
        let generation = self.generation;
        let subject = Subject { pane: 0, index: 0, api: api.clone(), item: item.clone() };
        let room = Room { page_width: page_width(device), picture_edge: PICTURE_EDGE, video: (device, device) };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            if this.update(cx, |this, _| this.generation != generation).unwrap_or(true) {
                return;
            }
            let mut load = Some(cx.background_executor().spawn(async move { content::load(&subject, room) }).await);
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
                        let old = std::mem::replace(&mut page.drawn, Drawn::new(vec![frame], None));
                        (page.width, page.redraw) = (width, Redraw::None);
                        this.retired.push(old.image);
                        while this.retired.len() > 2 {
                            cx.drop_image(this.retired.remove(0), None);
                        }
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
        self.key = None;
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
        for image in self.retired.drain(..) {
            cx.drop_image(image, None);
        }
    }

    /// Quick Look opened over it: the panel's player stops talking over it.
    pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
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
        self.live = match load.loaded {
            Loaded::Picture(shown) => Live::Picture(Drawn::new(shown.picture.frames, None)),
            Loaded::Text(text) => Live::Text(Arc::new(text.lines.into_iter().take(TEXT_LINES).collect())),
            Loaded::Pdf(document, first) => Live::Page(Page { document, drawn: Drawn::new(vec![first], None), width: page_width, redraw: Redraw::None }),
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
                Live::Media(Media { player: Some(player), frame: None, poster: poster.map(|poster| Drawn::new(poster.picture.frames, None)), status, seeking: SeekGesture::default() })
            }
            Loaded::Folder | Loaded::Other { .. } => Live::None,
        };
        if self.is_live() {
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
                self.retired.extend(media.frame.replace(super::render(vec![image::Frame::new(buffer)])));
            }
        }
        while self.retired.len() > 2 {
            cx.drop_image(self.retired.remove(0), None);
        }
        cx.notify();
    }

    fn toggle_playing(&mut self, cx: &mut Context<Self>) {
        let Live::Media(Media { player: Some(player), .. }) = &self.live else { return };
        player.set_playing(player.status().playback != Playback::Playing);
        cx.notify();
    }

    fn toggle_muted(&mut self, cx: &mut Context<Self>) {
        let Live::Media(Media { player: Some(player), .. }) = &self.live else { return };
        player.set_muted(!player.status().muted);
        cx.notify();
    }

    /// The pointer on the seek bar, at `x`.
    fn seek_pointer(&mut self, x: Pixels, pointer: SeekPointer, cx: &mut Context<Self>) {
        let Live::Media(media) = &mut self.live else { return };
        if media.seeking.follow(pointer) {
            self.seek_at(x, cx);
        }
    }

    fn seek_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bar = self.seek_bar.get();
        let Live::Media(media) = &mut self.live else { return };
        let (Some(duration), Some(player)) = (media.status.duration, &media.player) else { return };
        if bar.size.width <= px(0.) {
            return;
        }
        let position = duration.mul_f32(((x - bar.left()) / bar.size.width).clamp(0., 1.));
        media.status.position = position;
        player.seek(position);
        cx.notify();
    }

    /// A picture, page or frame fitted in the panel's width, no taller than it is wide.
    fn framed(&self, image: &Arc<RenderImage>, tall: f32) -> Div {
        let pixels = image.size(0);
        let (width, height) = (pixels.width.0.max(1) as f32, pixels.height.0.max(1) as f32);
        let scale = (self.width / width).min(self.width * tall / height);
        div().flex().justify_center().child(
            div()
                .w(px(width * scale))
                .h(px(height * scale))
                .rounded(px(6.))
                .overflow_hidden()
                .child(img(image.clone()).size_full().object_fit(ObjectFit::Fill)),
        )
    }

    fn media(&self, media: &Media, cx: &mut Context<Self>) -> AnyElement {
        let status = &media.status;
        if let Playback::Failed(reason) = &status.playback {
            return div().text_color(c(TEXT_MUTED)).child(reason.clone()).into_any_element();
        }
        let playing = status.playback == Playback::Playing;
        let picture = media.frame.as_ref().or(media.poster.as_ref().map(|poster| &poster.image));
        let toggle = cx.listener(|this, _: &MouseDownEvent, _, cx| this.toggle_playing(cx));
        let screen = match picture {
            Some(image) => self.framed(image, 1.).relative().child(
                // A paused video says it plays; a playing one keeps its picture clear.
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, toggle)
                    .when(!playing, |cover| cover.child(div().size(px(44.)).rounded_full().bg(gpui::black().opacity(0.55)).flex().items_center().justify_center().child(icon("play", 22., gpui::white().into())))),
            ),
            None => div(),
        };
        let share = match status.duration {
            Some(duration) if !duration.is_zero() => (status.position.as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.),
            _ => 0.,
        };
        let seek = seek_bar("details-seek", share, c(self.accent).into(), SeekLook::Surface { track: c(BORDER_PRIMARY).into() }, self.seek_bar.clone())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.seek_pointer(event.position.x, SeekPointer::Down, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.seek_pointer(event.position.x, SeekPointer::Move { held: event.pressed_button == Some(MouseButton::Left) }, cx)
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| this.seek_pointer(event.position.x, SeekPointer::Up, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| this.seek_pointer(event.position.x, SeekPointer::Up, cx)));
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
            .child(seek)
            .child(div().flex_none().child(format!("{} / {}", clock(status.position), clock(status.duration.unwrap_or_default()))))
            .child(button("details-mute", if status.muted { "volume-x" } else { "volume-2" }).on_click(cx.listener(|this, _, _, cx| this.toggle_muted(cx))));
        div().flex().flex_col().child(screen).child(transport).into_any_element()
    }
}

/// A click on a picture, page or text: Quick Look on that file, larger.
fn opens_quick_look(element: Div, cx: &mut Context<PanelPreview>) -> gpui::Stateful<Div> {
    element.id("details-preview-open").cursor_pointer().on_click(cx.listener(|_, _, _, cx| cx.emit(OpenInQuickLook)))
}

impl Render for PanelPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.live {
            Live::None => div().into_any_element(),
            Live::Picture(drawn) | Live::Page(Page { drawn, .. }) => opens_quick_look(self.framed(&drawn.image, 1.3), cx).into_any_element(),
            Live::Text(lines) => opens_quick_look(
                div()
                    .w(px(self.width))
                    .max_h(px(self.width * 1.1))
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
                    .children(lines.iter().map(|line| div().whitespace_nowrap().overflow_hidden().child(if line.is_empty() { SharedString::from(" ") } else { line.clone() }))),
                cx,
            )
            .into_any_element(),
            Live::Media(media) => self.media(media, cx),
        }
    }
}
