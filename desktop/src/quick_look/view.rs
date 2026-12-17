//! How Quick Look looks: the file over the dimmed folder, with no title bar.
//! Pictures zoom about the pointer and move when dragged, and PDFs are a
//! column of pages. Text is `reader.rs`, and the band along the bottom is
//! `band.rs`.

use std::sync::Arc;

use gpui::{
    div, img, point, prelude::*, px, size, AnyElement, Bounds, Context, Div, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    Pixels, Render, RenderImage, ScrollEvent, Window,
};

use super::band::Frosted;
use super::pages::PdfView;
use super::player::Playback;
use super::{
    stage, Close, Content, CopyText, FindNext, FindPrevious, FirstPage, LastPage, MediaView, Next, NextPage, OpenFind, PictureView, Previous, PreviousPage,
    QuickLook, Rotate, RotateBack, SelectAllText, ToggleWrap, TogglePlaying, ZoomActual, ZoomChange, ZoomFit, ZoomIn, ZoomOut, LOADING_DELAY,
};
use crate::components::motion;
use crate::components::{emblemed, EntryIcon};
use crate::format::Kind;
use crate::theme::*;
use crate::ui::thin_icon;
use crate::workspace::quick_look::QUICK_LOOK_ICON;

/// How much of the folder shows through around the file.
const BACKDROP: f32 = 0.84;

pub(super) fn black(alpha: f32) -> Hsla {
    gpui::black().opacity(alpha)
}

pub(crate) fn white(alpha: f32) -> Hsla {
    gpui::white().opacity(alpha)
}

/// A box placed at `rect` in the overlay.
pub(super) fn placed(rect: Bounds<Pixels>) -> Div {
    div().absolute().left(rect.origin.x).top(rect.origin.y).w(rect.size.width).h(rect.size.height)
}

/// `natural` fitted in `area` and centred; smaller ones keep their size unless `grow`.
pub(super) fn fit(natural: (f32, f32), area: Bounds<Pixels>, grow: bool) -> Bounds<Pixels> {
    let (width, height) = (natural.0.max(1.), natural.1.max(1.));
    let (room_x, room_y) = (f32::from(area.size.width), f32::from(area.size.height));
    let mut scale = (room_x / width).min(room_y / height);
    if !grow {
        scale = scale.min(1.);
    }
    let (w, h) = (width * scale, height * scale);
    Bounds::new(area.origin + point(px((room_x - w) / 2.), px((room_y - h) / 2.)), size(px(w), px(h)))
}

/// A box the file is drawn in: a press on it is its own, not a click beside
/// the file that closes Quick Look. The wheel still reaches the overlay.
pub(super) fn kept<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// An image's size in window pixels.
pub(super) fn natural(image: &RenderImage, scale: f32) -> (f32, f32) {
    let pixels = image.size(0);
    (pixels.width.0 as f32 / scale, pixels.height.0 as f32 / scale)
}

impl Render for QuickLook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A sign-in the workspace asks for comes first: Quick Look steps aside
        // and leaves it the keyboard, and comes back when it is answered.
        if self.workspace.upgrade().is_some_and(|workspace| workspace.read(cx).devices.prompt.is_some()) {
            return div().into_any_element();
        }
        // The overlay keeps the keyboard while it is open.
        if !self.focus.contains_focused(window, cx) && !self.typing(window, cx) {
            self.focus.focus(window, cx);
        }
        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        self.scale_factor = window.scale_factor();
        self.stage = stage(viewport);
        self.icon_waiting.set(false);
        self.follow_room(window, cx);
        let (body, frosted) = self.body(window, cx);
        let chrome = self.chrome(width, height, frosted, window, cx);
        let root = div()
            .id("quick-look")
            .key_context("QuickLook")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::open_in_app))
            .on_action(cx.listener(|this, _: &Previous, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Next, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.turn_page(-1, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.turn_page(1, cx)))
            .on_action(cx.listener(|this, _: &FirstPage, _, cx| this.page_end(false, cx)))
            .on_action(cx.listener(|this, _: &LastPage, _, cx| this.page_end(true, cx)))
            .on_action(cx.listener(|this, _: &TogglePlaying, _, cx| this.toggle_playing(cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(ZoomChange::In, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(ZoomChange::Out, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| this.zoom(ZoomChange::Fit, cx)))
            .on_action(cx.listener(|this, _: &ZoomActual, _, cx| this.zoom(ZoomChange::Actual, cx)))
            .on_action(cx.listener(|this, _: &Rotate, _, cx| this.rotate(true, cx)))
            .on_action(cx.listener(|this, _: &RotateBack, _, cx| this.rotate(false, cx)))
            .on_action(cx.listener(|this, _: &OpenFind, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_step(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleWrap, _, cx| this.toggle_wrap(cx)))
            .on_action(cx.listener(|this, _: &CopyText, _, cx| this.copy_text(cx)))
            .on_action(cx.listener(|this, _: &SelectAllText, _, cx| this.select_all_text(cx)))
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .font_family(self.style.sans.clone())
            .text_size(px(14.))
            .line_height(gpui::relative(1.4))
            .bg(black(BACKDROP))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.activity(cx);
                this.drag(event, cx);
                this.drag_text(event, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.release_drag(cx)))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.wheel(event, cx)))
            .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, _, cx| this.pinch_zoom(event, cx)))
            // A click beside the file closes it; the file and the band take their own.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.close(&Close, window, cx)))
            .child(body)
            .children(chrome);
        motion::enter_from("quick-look-enter", root, motion::MENU, (0., 0.), cx)
    }
}

impl QuickLook {
    /// The file follows the window's size: a PDF scrolls in the new room and
    /// draws what it now shows, a zoomed picture stays inside it, and video
    /// frames are scaled to it.
    fn follow_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (room, scale_factor, stage) = (self.pdf_room(), self.scale_factor, self.stage);
        if let Content::Text(text) = &mut self.content {
            text.follow(stage, &gpui::font(self.style.mono.clone()), window);
        }
        if let Content::Picture(picture) = &mut self.content {
            let natural = picture.natural(scale_factor);
            picture.zoom.follow(natural, stage);
        }
        if let Content::Pdf(pdf) = &mut self.content {
            if pdf.room != room || pdf.scale_factor != scale_factor {
                pdf.follow(room, scale_factor);
                self.draw_pages(cx);
            }
        }
        if let Content::Media(MediaView { player: Some(player), .. }) = &self.content {
            player.fit((f32::from(stage.size.width) * scale_factor) as u32, (f32::from(stage.size.height) * scale_factor) as u32);
        }
    }

    /// The file, and the frosted copy with where it is drawn, for the band.
    fn body(&self, window: &Window, cx: &mut Context<Self>) -> (AnyElement, Option<Frosted>) {
        let stage = self.stage;
        match &self.content {
            Content::Loading => match self.stand_in(false, cx) {
                Some(stand_in) => (stand_in, None),
                None => {
                    let late = self.shown_at.elapsed() >= LOADING_DELAY;
                    (placed(stage).flex().items_center().justify_center().text_color(white(0.6)).when(late, |body| body.child("Loading…")).into_any_element(), None)
                }
            },
            Content::Picture(picture) => self.picture(picture, cx),
            Content::Text(text) => (self.text(text, window, cx), None),
            Content::Pdf(pdf) => (self.pages(pdf, cx), None),
            Content::Media(media) => self.media(media, cx),
            Content::Folder => (self.no_preview(None, None, cx), None),
            Content::Other { poster, note } => (self.no_preview(poster.as_ref().map(|poster| poster.image.clone()), note.clone(), cx), None),
        }
    }

    fn picture(&self, picture: &PictureView, cx: &mut Context<Self>) -> (AnyElement, Option<Frosted>) {
        let rect = picture.zoom.rect(picture.natural(self.scale_factor), self.stage);
        let pans = picture.zoom.pans(picture.natural(self.scale_factor), self.stage);
        // An id gives the image the state GPUI keeps an animation's frame in.
        let image = img(picture.drawn.image.clone()).id(("quick-look-picture", self.generation as usize)).size_full().object_fit(ObjectFit::Fill);
        let body = placed(rect)
            .id("quick-look-picture-frame")
            .when(picture.zoom.is_fitted(), |body| body.shadow_2xl())
            .when(pans, |body| body.cursor(if picture.dragging.is_some() { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::OpenHand }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.press_picture(event, cx);
            }))
            .child(image);
        let frosted = picture.drawn.ambient.clone().map(|ambient| (ambient, rect));
        (motion::enter_from(("quick-look-body", self.generation as usize), body, motion::MENU, (0., 0.), cx), frosted)
    }

    /// The pages on screen in their column; those not drawn yet are blank sheets.
    fn pages(&self, pdf: &PdfView, cx: &mut Context<Self>) -> AnyElement {
        let layout = pdf.layout();
        let room = pdf.room;
        let (room_width, room_height) = (f32::from(room.size.width), f32::from(room.size.height));
        let left = (room_width - layout.column).max(0.) / 2. - pdf.scroll.0;
        let pages = layout.visible(pdf.scroll.1, room_height).map(|page| {
            let (width, height) = layout.sizes[page];
            let x = left + (layout.column - width) / 2.;
            let y = layout.tops[page] - pdf.scroll.1;
            kept(div())
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .h(px(height))
                .bg(gpui::white())
                .shadow_lg()
                .children(pdf.pages.get(&page).filter(|drawn| drawn.quarter == pdf.quarter).map(|drawn| img(drawn.drawn.image.clone()).size_full().object_fit(ObjectFit::Fill)))
        });
        let column = placed(room).overflow_hidden().children(pages).children(
            pdf.error().map(|error| div().absolute().top(px(12.)).left_0().right_0().flex().justify_center().child(div().px(px(12.)).py(px(6.)).rounded(px(6.)).bg(black(0.7)).text_color(c(DANGER)).child(error))),
        );
        motion::enter_from(("quick-look-body", self.generation as usize), column, motion::MENU, (0., 0.), cx)
    }

    fn media(&self, media: &MediaView, cx: &mut Context<Self>) -> (AnyElement, Option<Frosted>) {
        let stage = self.stage;
        if let Playback::Failed(reason) = &media.status.playback {
            let failed = placed(stage).flex().items_center().justify_center().child(div().max_w(px(480.)).text_center().text_color(white(0.75)).child(reason.clone()));
            return (failed.into_any_element(), None);
        }
        let toggle = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.toggle_playing(cx);
        });
        match (&media.frame, &media.poster) {
            // Video sits under a plain shade, as players draw their controls; a
            // frosted copy would trail the moving picture.
            (Some(frame), _) => {
                let rect = fit(natural(frame, self.scale_factor), stage, true);
                let video = placed(rect).bg(gpui::black()).shadow_2xl().cursor_pointer().on_mouse_down(MouseButton::Left, toggle).child(img(frame.clone()).size_full().object_fit(ObjectFit::Fill));
                (video.into_any_element(), None)
            }
            // Audio, or a video before its first frame: the cover or waveform.
            (None, Some(poster)) => {
                let rect = fit(natural(&poster.image, self.scale_factor), stage, false);
                let cover = placed(rect).shadow_2xl().cursor_pointer().on_mouse_down(MouseButton::Left, toggle).child(img(poster.image.clone()).size_full().object_fit(ObjectFit::Fill));
                (cover.into_any_element(), poster.ambient.clone().map(|ambient| (ambient, rect)))
            }
            (None, None) => match self.stand_in(true, cx) {
                Some(stand_in) => (stand_in, None),
                None => (placed(stage).flex().items_center().justify_center().child(div().on_mouse_down(MouseButton::Left, toggle).child(self.icon(cx))).into_any_element(), None),
            },
        }
    }

    /// The file's thumbnail where the file will be drawn, until it is: a
    /// video's first frame and a PDF's first page take the place and shape
    /// of their thumbnail, so the switch shows only as the picture sharpening.
    /// Pictures are left out, since their size depends on their own pixels.
    /// A press on it is its own; once the video's player exists, it plays or pauses.
    fn stand_in(&self, playable: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (api, item) = (&self.subject.api, &self.subject.item);
        let kind = Kind::of(&item.name, item.is_dir);
        if !matches!(kind, Kind::Video | Kind::Pdf) {
            return None;
        }
        let thumbnail = self.workspace.upgrade()?.read(cx).thumbnail(api, item)?;
        let (width, height) = natural(&thumbnail, self.scale_factor);
        let picture = img(thumbnail).size_full().object_fit(ObjectFit::Fill);
        if kind == Kind::Video {
            let rect = fit((width, height), self.stage, true);
            let frame = placed(rect).bg(gpui::black()).shadow_2xl().child(picture);
            let frame = match playable {
                true => frame.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.toggle_playing(cx);
                    }),
                ),
                false => kept(frame),
            };
            return Some(frame.into_any_element());
        }
        // The first page, as `pages` lays it out at the top of the column.
        let room = self.pdf_room();
        let layout = super::pages::layout(&[(width, height)], f32::from(room.size.width), 1.);
        let (page_width, page_height) = layout.sizes[0];
        let x = (f32::from(room.size.width) - layout.column).max(0.) / 2. + (layout.column - page_width) / 2.;
        let sheet = kept(div()).absolute().left(px(x)).top(px(layout.tops[0])).w(px(page_width)).h(px(page_height)).bg(gpui::white()).shadow_lg().child(picture);
        let column = placed(room).overflow_hidden().child(sheet);
        Some(motion::enter_from(("quick-look-body", self.generation as usize), column, motion::MENU, (0., 0.), cx))
    }

    fn no_preview(&self, poster: Option<Arc<RenderImage>>, note: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let stage = self.stage;
        let note = match (&poster, note) {
            (_, Some(note)) => Some(note),
            (None, None) if !self.subject.item.is_dir => Some("There is no preview for this kind of file.".to_string()),
            _ => None,
        };
        let picture = match poster {
            Some(poster) => {
                let room = Bounds::new(stage.origin, size(stage.size.width, (stage.size.height - px(120.)).max(px(1.))));
                let rect = fit(natural(&poster, self.scale_factor), room, false);
                div().w(rect.size.width).h(rect.size.height).shadow_2xl().child(img(poster).size_full().object_fit(ObjectFit::Fill)).into_any_element()
            }
            None => self.icon(cx),
        };
        let body = placed(stage)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(kept(div()).child(picture))
            .child(div().text_color(white(0.92)).font_weight(FontWeight::MEDIUM).child(self.subject.item.name.clone()))
            .children(note.map(|note| div().max_w(px(520.)).text_center().text_color(white(0.6)).child(note)));
        motion::enter_from(("quick-look-body", self.generation as usize), body, motion::MENU, (0., 0.), cx)
    }

    /// The file's icon, as the folder shows it.
    fn icon(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(workspace) = self.workspace.upgrade() else { return div().into_any_element() };
        let workspace = workspace.read(cx);
        let (api, item) = (&self.subject.api, &self.subject.item);
        match workspace.item_icon(api, item, QUICK_LOOK_ICON) {
            EntryIcon::Theme(image) => img(image).size(px(QUICK_LOOK_ICON)).into_any_element(),
            EntryIcon::Waiting => {
                // `follow` draws again once the workspace has it.
                self.icon_waiting.set(true);
                div().size(px(QUICK_LOOK_ICON)).into_any_element()
            }
            EntryIcon::Glyph => {
                let style = workspace.glyph_style(api, item);
                let tone = c(style.tint.unwrap_or(if item.is_dir { FOLDER } else { TEXT_SECONDARY }));
                emblemed(thin_icon(style.glyph, QUICK_LOOK_ICON, tone), style.emblem, QUICK_LOOK_ICON, tone).into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_fitted_and_centred_and_small_ones_keep_their_size() {
        let area = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(200.)));
        let wide = fit((800., 200.), area, false);
        assert_eq!((wide.origin.x, wide.origin.y, wide.size.width, wide.size.height), (px(10.), px(70.), px(400.), px(100.)));
        let small = fit((40., 20.), area, false);
        assert_eq!((small.origin.x, small.size.width), (px(190.), px(40.)));
        assert_eq!(fit((40., 20.), area, true).size.width, px(400.));
    }
}
