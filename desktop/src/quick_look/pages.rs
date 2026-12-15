//! A PDF in Quick Look scrolls as one column of pages, as Evince and Preview
//! show it, and zooms with Ctrl and the wheel or the band's buttons. Only the
//! pages on screen are drawn, one at a time and nearest the middle first, at
//! the width they are shown; the rest wait as blank sheets.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui::{Bounds, Context, Pixels, Point};

use super::pdf::{Document, PageSize};
use super::{Content, Drawn, QuickLook};

/// Between two pages.
pub(crate) const GAP: f32 = 16.;
/// Above the first page, and below the last, which clears the band.
pub(crate) const PAD_TOP: f32 = 36.;
pub(crate) const PAD_BOTTOM: f32 = 150.;
/// Pages are fitted to the room's width, but no wider than this.
const FIT_MAX: f32 = 960.;
pub(crate) const MIN_ZOOM: f32 = 0.25;
pub(crate) const MAX_ZOOM: f32 = 5.;
/// Drawn pages kept past the screen, either way, for scrolling back.
const KEEP: usize = 3;
/// Pages are drawn in widths of this step, so zooming redraws now and then.
const DRAW_STEP: u32 = 256;
const MAX_DRAW: u32 = 4096;

/// Where each page sits in the column, in pixels from its top.
pub(crate) struct Layout {
    pub(crate) column: f32,
    pub(crate) tops: Vec<f32>,
    pub(crate) sizes: Vec<(f32, f32)>,
    pub(crate) height: f32,
}

pub(crate) fn layout(sizes: &[PageSize], room_width: f32, zoom: f32) -> Layout {
    let widest = sizes.iter().map(|size| size.0).fold(1., f32::max);
    let column = room_width.clamp(1., FIT_MAX) * zoom;
    let mut y = PAD_TOP;
    let (mut tops, mut shown) = (Vec::with_capacity(sizes.len()), Vec::with_capacity(sizes.len()));
    for &(width, height) in sizes {
        let shown_width = column * width / widest;
        let shown_height = shown_width * height / width.max(1.);
        tops.push(y);
        shown.push((shown_width, shown_height));
        y += shown_height + GAP;
    }
    Layout { column, tops, sizes: shown, height: y - GAP + PAD_BOTTOM }
}

impl Layout {
    /// The pages any of whose height lies between `top` and `top + height`.
    pub(crate) fn visible(&self, top: f32, height: f32) -> Range<usize> {
        let first = self.at(top);
        let mut last = first;
        while last + 1 < self.tops.len() && self.tops[last + 1] < top + height {
            last += 1;
        }
        first..(last + 1).min(self.tops.len())
    }

    /// The page at `y`, or the one before the gap `y` is in.
    pub(crate) fn at(&self, y: f32) -> usize {
        self.tops.partition_point(|&top| top <= y).saturating_sub(1)
    }
}

pub(crate) struct PdfView {
    pub(crate) document: Arc<Document>,
    /// 1 fits the widest page to the room.
    pub(crate) zoom: f32,
    /// How far the column is scrolled, right and down.
    pub(crate) scroll: (f32, f32),
    /// Drawn pages, and the pixel width each was drawn at.
    pub(crate) pages: HashMap<usize, (Drawn, u32)>,
    drawing: Option<usize>,
    pub(crate) error: Option<String>,
    /// The room and scale of the last frame, which scrolling and drawing go by.
    pub(crate) room: Bounds<Pixels>,
    pub(crate) scale_factor: f32,
}

impl PdfView {
    pub(crate) fn new(document: Arc<Document>, first: image::Frame, room: Bounds<Pixels>, scale_factor: f32) -> Self {
        let width = first.buffer().width();
        let pages = HashMap::from([(0, (Drawn::new(vec![first], None), width))]);
        Self { document, zoom: 1., scroll: (0., 0.), pages, drawing: None, error: None, room, scale_factor }
    }

    pub(crate) fn count(&self) -> usize {
        self.document.sizes().len()
    }

    pub(crate) fn layout(&self) -> Layout {
        layout(self.document.sizes(), f32::from(self.room.size.width), self.zoom)
    }

    /// The page most of the screen shows, for "Page 3 of 12".
    pub(crate) fn current(&self) -> usize {
        self.layout().at(self.scroll.1 + f32::from(self.room.size.height) * 0.4)
    }

    fn clamp(&mut self, layout: &Layout) {
        let (room_width, room_height) = (f32::from(self.room.size.width), f32::from(self.room.size.height));
        self.scroll.0 = self.scroll.0.clamp(0., (layout.column - room_width).max(0.));
        self.scroll.1 = self.scroll.1.clamp(0., (layout.height - room_height).max(0.));
    }

    pub(crate) fn scroll_by(&mut self, delta: (f32, f32)) {
        self.scroll = (self.scroll.0 - delta.0, self.scroll.1 - delta.1);
        let layout = self.layout();
        self.clamp(&layout);
    }

    /// Zooms by `factor`, keeping what is under `anchor` (in the window) in place.
    pub(crate) fn zoom_by(&mut self, factor: f32, anchor: Option<Point<Pixels>>) {
        self.zoom_to(self.zoom * factor, anchor);
    }

    pub(crate) fn zoom_to(&mut self, zoom: f32, anchor: Option<Point<Pixels>>) {
        let to = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let before = self.layout();
        let (room_width, room_height) = (f32::from(self.room.size.width), f32::from(self.room.size.height));
        let anchor = anchor.map_or((room_width / 2., room_height / 2.), |at| (f32::from(at.x - self.room.left()), f32::from(at.y - self.room.top())));
        // The page and the share of it under the anchor stay there.
        let y = self.scroll.1 + anchor.1;
        let page = before.at(y);
        let share = before.sizes.get(page).map_or(0., |size| ((y - before.tops[page]) / size.1.max(1.)).clamp(0., 1.));
        let x = (self.scroll.0 + anchor.0 - (room_width - before.column).max(0.) / 2.) / before.column.max(1.);
        self.zoom = to;
        let after = self.layout();
        if let Some(size) = after.sizes.get(page) {
            self.scroll.1 = after.tops[page] + share * size.1 - anchor.1;
        }
        self.scroll.0 = x * after.column + (room_width - after.column).max(0.) / 2. - anchor.0;
        self.clamp(&after);
    }

    /// The top of the page `delta` pages from the current one.
    pub(crate) fn turn(&mut self, delta: isize) {
        let layout = self.layout();
        let page = (self.current() as isize + delta).clamp(0, layout.tops.len() as isize - 1) as usize;
        self.scroll.1 = layout.tops[page] - PAD_TOP;
        self.clamp(&layout);
    }

    pub(crate) fn scroll_to_end(&mut self, end: bool) {
        self.scroll.1 = if end { f32::MAX } else { 0. };
        let layout = self.layout();
        self.clamp(&layout);
    }

    /// The next page to draw and the pixel width to draw it at: on screen,
    /// nearest the middle, and not drawn sharp enough yet.
    fn wanted(&self) -> Option<(usize, u32)> {
        let layout = self.layout();
        let room_height = f32::from(self.room.size.height);
        let visible = layout.visible(self.scroll.1, room_height);
        let middle = self.scroll.1 + room_height / 2.;
        let mut order: Vec<usize> = visible.collect();
        order.sort_by(|a, b| {
            let distance = |page: &usize| (layout.tops[*page] + layout.sizes[*page].1 / 2. - middle).abs();
            distance(a).total_cmp(&distance(b))
        });
        order.into_iter().find_map(|page| {
            let pixels = (layout.sizes[page].0 * self.scale_factor).ceil() as u32;
            let width = pixels.div_ceil(DRAW_STEP).saturating_mul(DRAW_STEP).clamp(DRAW_STEP, MAX_DRAW);
            let sharp = self.pages.get(&page).is_some_and(|(_, drawn)| *drawn >= pixels.min(MAX_DRAW));
            (!sharp).then_some((page, width))
        })
    }

    /// Pages far from the screen, which are let go.
    fn far(&self) -> Vec<usize> {
        let layout = self.layout();
        let visible = layout.visible(self.scroll.1, f32::from(self.room.size.height));
        let keep = visible.start.saturating_sub(KEEP)..visible.end + KEEP;
        self.pages.keys().copied().filter(|page| !keep.contains(page)).collect()
    }
}

impl QuickLook {
    /// Starts drawing the next page the screen needs, if none is being drawn.
    pub(crate) fn draw_pages(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let Content::Pdf(pdf) = &mut self.content else { return };
        for page in pdf.far() {
            if let Some((drawn, _)) = pdf.pages.remove(&page) {
                drawn.release(cx);
            }
        }
        if pdf.drawing.is_some() {
            return;
        }
        let Some((page, width)) = pdf.wanted() else { return };
        pdf.drawing = Some(page);
        let document = pdf.document.clone();
        cx.spawn(async move |this, cx| {
            let drawn = cx.background_executor().spawn(async move { document.render(page, width) }).await;
            this.update(cx, |this, cx| this.page_drawn(generation, page, width, drawn, cx)).ok();
        })
        .detach();
    }

    fn page_drawn(&mut self, generation: u64, page: usize, width: u32, drawn: anyhow::Result<image::Frame>, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        let Content::Pdf(pdf) = &mut self.content else { return };
        pdf.drawing = None;
        match drawn {
            Ok(frame) => {
                if let Some((old, _)) = pdf.pages.insert(page, (Drawn::new(vec![frame], None), width)) {
                    // Drawn this frame still; freed with the next retired images.
                    self.retired.push(old.image);
                }
                pdf.error = None;
            }
            Err(error) => pdf.error = Some(format!("Page {}: {error:#}", page + 1)),
        }
        // A page that failed is not asked for again until the view moves.
        if pdf.error.is_none() {
            self.draw_pages(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_stack_in_a_column_fitted_to_the_room() {
        let layout = layout(&[(600., 800.), (300., 400.), (800., 600.)], 400., 1.);
        assert_eq!(layout.column, 400.);
        assert_eq!(layout.sizes, [(300., 400.), (150., 200.), (400., 300.)]);
        assert_eq!(layout.tops, [PAD_TOP, PAD_TOP + 400. + GAP, PAD_TOP + 600. + GAP * 2.]);
        assert_eq!(layout.height, PAD_TOP + 900. + GAP * 2. + PAD_BOTTOM);
        assert_eq!(super::layout(&[(600., 800.)], 4000., 2.).column, FIT_MAX * 2.);
    }

    #[test]
    fn the_screen_shows_the_pages_it_crosses() {
        let layout = layout(&[(100., 100.); 10], 100., 1.);
        // Each page is 100 high, with a gap after it.
        assert_eq!(layout.visible(0., 50.), 0..1);
        assert_eq!(layout.visible(PAD_TOP + 90., 50.), 0..2);
        assert_eq!(layout.visible(PAD_TOP + 105., 5.), 0..1, "in the gap after the first page");
        assert_eq!(layout.at(PAD_TOP + 116. * 3. + 10.), 3);
        assert_eq!(layout.visible(10_000., 50.), 9..10);
    }
}
