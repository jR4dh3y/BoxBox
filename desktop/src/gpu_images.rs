//! Frees pictures from the GPU once no frame can still use them.
//!
//! GPUI's `drop_image` destroys an image's atlas texture at once, and two
//! things may still need it. The GPU may still be drawing the last frame that
//! showed it: GPUI waits for a frame only after it has queued the next one.
//! And a key press draws the window without presenting it, so a texture made
//! in that draw is filled in only at the next present. Destroying it under
//! either crashed the app: NVIDIA reported the device lost, and GPUI's atlas
//! panicked on the missing texture (`blade_atlas.rs`, `called Option::unwrap()
//! on a None value`). Called from inside a window's update, `drop_image` also
//! missed that window, so its textures were never freed.
//!
//! A released image therefore waits until every window has started a few more
//! frames, and is dropped from one of those frame callbacks, where the window
//! drawing it can be named. A release must come after the view stopped
//! drawing the image and asked to be drawn again.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Global, RenderImage, Window, WindowId};

/// Frames a window starts after a release before the image is freed. The
/// first presents what a key press drew; by the third, the GPU has finished
/// every frame that showed the image.
const FRAMES: u64 = 3;
/// A window that has started no frame for this long, such as one on another
/// workspace, has nothing in flight and is not waited for.
const IDLE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Releases {
    pending: Vec<Pending>,
    windows: HashMap<WindowId, Frames>,
}

impl Global for Releases {}

struct Frames {
    started: u64,
    last: Instant,
    /// Whether a callback is waiting for this window's next frame.
    ticking: bool,
}

impl Frames {
    fn new() -> Self {
        Self { started: 0, last: Instant::now(), ticking: false }
    }
}

struct Pending {
    image: Arc<RenderImage>,
    at: Instant,
    /// Each window open at the release, and the frames it had started then.
    seen: Vec<(WindowId, u64)>,
}

impl Pending {
    fn ready(&self, windows: &HashMap<WindowId, Frames>, now: Instant) -> bool {
        self.seen.iter().all(|(id, started)| match windows.get(id) {
            // Closed, with its atlas.
            None => true,
            Some(frames) => frames.started >= started + FRAMES || (now - frames.last >= IDLE && now - self.at >= IDLE),
        })
    }
}

/// Frees `image` from every window's GPU atlas once no frame can use it.
pub(crate) fn release(image: Arc<RenderImage>, cx: &mut App) {
    let open: Vec<WindowId> = cx.windows().iter().map(|handle| handle.window_id()).collect();
    let releases = cx.default_global::<Releases>();
    let seen = open.iter().map(|id| (*id, releases.windows.get(id).map_or(0, |frames| frames.started))).collect();
    releases.pending.push(Pending { image, at: Instant::now(), seen });
    // A window cannot be reached while it is being drawn or updated, which is
    // where most releases come from; deferred work runs after that.
    cx.defer(arm);
}

/// Asks each window that is not counted yet for its next frame.
fn arm(cx: &mut App) {
    for handle in cx.windows() {
        let id = handle.window_id();
        let releases = cx.default_global::<Releases>();
        if releases.pending.is_empty() {
            return;
        }
        if releases.windows.entry(id).or_insert_with(Frames::new).ticking {
            continue;
        }
        if handle.update(cx, |_, window, _| window.on_next_frame(tick)).is_ok() {
            if let Some(frames) = cx.default_global::<Releases>().windows.get_mut(&id) {
                frames.ticking = true;
            }
        }
    }
}

/// A window starts a frame: counts it and frees what no window can still draw.
fn tick(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let open: Vec<WindowId> = cx.windows().iter().map(|handle| handle.window_id()).collect();
    let now = Instant::now();
    let releases = cx.default_global::<Releases>();
    releases.windows.retain(|id, _| open.contains(id));
    let frames = releases.windows.entry(id).or_insert_with(Frames::new);
    frames.started += 1;
    frames.last = now;
    let (ready, waiting): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut releases.pending).into_iter().partition(|pending| pending.ready(&releases.windows, now));
    releases.pending = waiting;
    let more = !releases.pending.is_empty();
    if let Some(frames) = releases.windows.get_mut(&id) {
        frames.ticking = more;
    }
    for pending in ready {
        cx.drop_image(pending.image, Some(window));
    }
    if more {
        window.on_next_frame(tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Arc<RenderImage> {
        Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))]))
    }

    #[test]
    fn an_image_waits_for_every_drawing_window_and_not_for_an_idle_or_closed_one() {
        let (a, b, gone) = (WindowId::from(1u64), WindowId::from(2u64), WindowId::from(3u64));
        let now = Instant::now();
        let pending = Pending { image: image(), at: now, seen: vec![(a, 10), (b, 4), (gone, 7)] };
        let mut windows = HashMap::from([(a, Frames { started: 12, last: now, ticking: true }), (b, Frames { started: 7, last: now, ticking: true })]);
        assert!(!pending.ready(&windows, now), "the first window has started two frames");
        windows.get_mut(&a).unwrap().started = 13;
        assert!(pending.ready(&windows, now));
        // A window that stopped drawing is waited for only a while.
        windows.get_mut(&b).unwrap().started = 4;
        assert!(!pending.ready(&windows, now));
        let later = now + IDLE;
        windows.get_mut(&a).unwrap().last = later;
        assert!(pending.ready(&windows, later));
    }
}
