//! PDF pages for Quick Look, drawn by the system's renderer: Poppler on Linux,
//! as Evince and Sushi use, and `Windows.Data.Pdf` on Windows.

#[cfg_attr(target_os = "linux", path = "pdf/poppler.rs")]
#[cfg_attr(windows, path = "pdf/windows.rs")]
mod platform;

pub(crate) use platform::Document;
#[cfg(windows)]
pub(crate) use platform::dispatch_worker;

/// The most pixels one page is drawn with: a letter page 2400 px wide is 7.4 M.
const MAX_PIXELS: u64 = 24_000_000;
/// Within GPU texture and cairo surface limits, for a page like a long strip.
const MAX_EDGE: u64 = 16_384;

/// One drawn page, and how many the document has.
pub(crate) struct Page {
    pub(crate) frame: image::Frame,
    pub(crate) count: usize,
}

/// The pixel size to draw a page of `width` x `height` points at, `target` pixels wide.
fn page_pixels(width: f64, height: f64, target: u32) -> Option<(u32, u32)> {
    if !(width.is_finite() && height.is_finite() && width > 0. && height > 0.) {
        return None;
    }
    let mut scale = f64::from(target.max(1)) / width;
    let pixels = width * height * scale * scale;
    if pixels > MAX_PIXELS as f64 {
        scale *= (MAX_PIXELS as f64 / pixels).sqrt();
    }
    let w = ((width * scale).round() as u64).clamp(1, MAX_EDGE);
    // Rounding may step past the budget by a row.
    let h = ((height * scale).round() as u64).clamp(1, (MAX_PIXELS / w).clamp(1, MAX_EDGE));
    Some((w as u32, h as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_drawn_at_the_width_asked_within_a_pixel_budget() {
        assert_eq!(page_pixels(612., 792., 1200), Some((1200, 1553)));
        let (w, h) = page_pixels(612., 20_000., 2400).unwrap();
        assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);
        assert!(page_pixels(1., 100_000., 2400).is_some_and(|(w, h)| u64::from(w).max(u64::from(h)) <= MAX_EDGE));
        assert_eq!(page_pixels(0., 792., 1200), None);
        assert_eq!(page_pixels(f64::NAN, 792., 1200), None);
    }
}
