//! How a picture sits in its room: fitted, as it opens, or zoomed about a
//! point and moved by dragging, as Loupe and Windows Photos do. Scales are of
//! the picture's own pixels, so 1 is 100 %.

use gpui::{point, px, size, Bounds, Pixels, Point};

/// The closest a picture zooms in, 1600 %.
pub(crate) const MAX_SCALE: f32 = 16.;
/// A button or key zooms by this.
pub(crate) const STEP: f32 = 1.25;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Zoom {
    /// `None` while fitted, which follows the room as the window resizes.
    scale: Option<f32>,
    /// The picture's centre from the room's, in pixels.
    offset: (f32, f32),
}

/// The scale that fits `natural` in `room`; smaller pictures keep their size.
pub(crate) fn fitted(natural: (f32, f32), room: Bounds<Pixels>) -> f32 {
    let (width, height) = (natural.0.max(1.), natural.1.max(1.));
    (f32::from(room.size.width) / width).min(f32::from(room.size.height) / height).min(1.)
}

impl Zoom {
    pub(crate) fn is_fitted(&self) -> bool {
        self.scale.is_none()
    }

    pub(crate) fn scale(&self, natural: (f32, f32), room: Bounds<Pixels>) -> f32 {
        self.scale.unwrap_or_else(|| fitted(natural, room))
    }

    /// Whether the picture is larger than its room, so a drag moves it.
    pub(crate) fn pans(&self, natural: (f32, f32), room: Bounds<Pixels>) -> bool {
        let scale = self.scale(natural, room);
        natural.0 * scale > f32::from(room.size.width) + 0.5 || natural.1 * scale > f32::from(room.size.height) + 0.5
    }

    /// Where the picture is drawn.
    pub(crate) fn rect(&self, natural: (f32, f32), room: Bounds<Pixels>) -> Bounds<Pixels> {
        let scale = self.scale(natural, room);
        let (width, height) = (natural.0 * scale, natural.1 * scale);
        let center = room.center();
        let origin = point(center.x + px(self.offset.0 - width / 2.), center.y + px(self.offset.1 - height / 2.));
        Bounds::new(origin, size(px(width), px(height)))
    }

    /// Zooms by `factor`, keeping the point under `anchor` where it is.
    pub(crate) fn zoom_by(&mut self, factor: f32, anchor: Point<Pixels>, natural: (f32, f32), room: Bounds<Pixels>) {
        let from = self.scale(natural, room);
        self.zoom_to(from * factor, anchor, natural, room);
    }

    pub(crate) fn zoom_to(&mut self, scale: f32, anchor: Point<Pixels>, natural: (f32, f32), room: Bounds<Pixels>) {
        let fit = fitted(natural, room);
        let from = self.scale(natural, room);
        let to = scale.clamp(fit.min(1.), MAX_SCALE.max(fit));
        // Back at the fitted size, it stays fitted as the room changes.
        if (to - fit).abs() <= fit * 0.01 {
            *self = Self::default();
            return;
        }
        let center = room.center();
        let (anchor_x, anchor_y) = (f32::from(anchor.x - center.x), f32::from(anchor.y - center.y));
        let ratio = to / from;
        self.offset = (anchor_x - (anchor_x - self.offset.0) * ratio, anchor_y - (anchor_y - self.offset.1) * ratio);
        self.scale = Some(to);
        self.clamp(natural, room);
    }

    /// Moves the picture by a drag or a two-finger swipe, never past its edges.
    pub(crate) fn pan(&mut self, delta: (f32, f32), natural: (f32, f32), room: Bounds<Pixels>) {
        self.offset = (self.offset.0 + delta.0, self.offset.1 + delta.1);
        self.clamp(natural, room);
    }

    /// Double click: from fitted to 100 % (twice the fitted size for a small
    /// picture) at the pointer, and back.
    pub(crate) fn toggle(&mut self, anchor: Point<Pixels>, natural: (f32, f32), room: Bounds<Pixels>) {
        if !self.is_fitted() {
            *self = Self::default();
            return;
        }
        let fit = fitted(natural, room);
        let to = if fit < 0.99 { 1. } else { fit * 2. };
        self.zoom_to(to, anchor, natural, room);
    }

    /// The same zoom on the picture turned a quarter: the part shown stays
    /// in the middle, turned with it.
    pub(crate) fn turned(&self, clockwise: bool) -> Self {
        let (x, y) = self.offset;
        Self { scale: self.scale, offset: if clockwise { (-y, x) } else { (y, -x) } }
    }

    /// Keeps the picture inside a room that changed size.
    pub(crate) fn follow(&mut self, natural: (f32, f32), room: Bounds<Pixels>) {
        self.clamp(natural, room);
    }

    fn clamp(&mut self, natural: (f32, f32), room: Bounds<Pixels>) {
        let scale = self.scale(natural, room);
        let spare = |length: f32, room: Pixels| ((length * scale - f32::from(room)) / 2.).max(0.);
        let (x, y) = (spare(natural.0, room.size.width), spare(natural.1, room.size.height));
        self.offset = (self.offset.0.clamp(-x, x), self.offset.1.clamp(-y, y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)))
    }

    #[test]
    fn a_picture_opens_fitted_and_small_ones_keep_their_size() {
        let zoom = Zoom::default();
        let rect = zoom.rect((800., 300.), room());
        assert_eq!((rect.origin.x, rect.origin.y, rect.size.width, rect.size.height), (px(0.), px(75.), px(400.), px(150.)));
        assert_eq!(zoom.rect((40., 20.), room()).size.width, px(40.));
        assert!(!zoom.pans((800., 300.), room()));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut zoom = Zoom::default();
        let natural = (800., 600.);
        let anchor = point(px(300.), px(100.));
        let before = zoom.rect(natural, room());
        let share = |rect: Bounds<Pixels>| ((anchor.x - rect.origin.x) / rect.size.width, (anchor.y - rect.origin.y) / rect.size.height);
        zoom.zoom_by(2., anchor, natural, room());
        let after = zoom.rect(natural, room());
        assert_eq!(after.size.width, before.size.width * 2.);
        let (a, b) = (share(before), share(after));
        assert!((a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4, "{a:?} {b:?}");
        assert!(zoom.pans(natural, room()));
    }

    #[test]
    fn a_zoomed_picture_never_leaves_its_room_and_zooming_out_fits_it_again() {
        let mut zoom = Zoom::default();
        let natural = (800., 600.);
        zoom.zoom_to(1., room().center(), natural, room());
        zoom.pan((10_000., -10_000.), natural, room());
        let rect = zoom.rect(natural, room());
        assert_eq!((rect.origin.x, rect.origin.y), (px(0.), px(-300.)));
        zoom.zoom_by(0.01, room().center(), natural, room());
        assert!(zoom.is_fitted());
        zoom.zoom_by(1000., room().center(), natural, room());
        assert_eq!(zoom.scale(natural, room()), MAX_SCALE);
    }

    #[test]
    fn a_panned_picture_stays_in_a_room_that_grows() {
        let mut zoom = Zoom::default();
        let natural = (800., 600.);
        zoom.zoom_to(1., room().center(), natural, room());
        zoom.pan((200., 0.), natural, room());
        let large = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(800.)));
        zoom.follow(natural, large);
        let rect = zoom.rect(natural, large);
        assert_eq!((rect.origin.x, rect.origin.y), (px(100.), px(100.)), "centred, as it would open there");
        assert_eq!(zoom.scale(natural, large), 1., "the zoom stays");
    }

    #[test]
    fn a_turned_zoom_keeps_its_scale_and_turns_its_offset() {
        let mut zoom = Zoom::default();
        zoom.zoom_to(1., room().center(), (800., 600.), room());
        zoom.pan((30., -10.), (800., 600.), room());
        let turned = zoom.turned(true);
        assert_eq!((turned.scale, turned.offset), (zoom.scale, (10., 30.)));
        assert_eq!(turned.turned(false), zoom);
        assert!(Zoom::default().turned(true).is_fitted());
    }

    #[test]
    fn a_double_click_goes_to_full_size_and_back() {
        let mut zoom = Zoom::default();
        zoom.toggle(room().center(), (800., 600.), room());
        assert_eq!(zoom.scale((800., 600.), room()), 1.);
        zoom.toggle(room().center(), (800., 600.), room());
        assert!(zoom.is_fitted());
        zoom.toggle(room().center(), (100., 50.), room());
        assert_eq!(zoom.scale((100., 50.), room()), 2.);
    }
}
