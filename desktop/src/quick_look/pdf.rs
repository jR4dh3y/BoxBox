//! PDF pages for Quick Look, drawn by the system's renderer in a helper
//! process (`helper.rs`): Poppler on Linux, as Evince and Sushi use, and
//! `Windows.Data.Pdf` on Windows. The helper opens the document once, sends
//! every page's size, then draws the pages it is asked for.

#[cfg_attr(target_os = "linux", path = "pdf/poppler.rs")]
#[cfg_attr(windows, path = "pdf/windows.rs")]
mod platform;

use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, ensure, Context as _, Result};

use crate::helper::{self, Fields, Helper, Input, Limits, Output};

/// The most pixels one page is drawn with: a letter page 2400 px wide is 7.4 M.
const MAX_PIXELS: u64 = 24_000_000;
/// Within GPU texture and cairo surface limits, for a page like a long strip.
const MAX_EDGE: u64 = 16_384;
/// Enough for Poppler and one page at `MAX_PIXELS`; a page past it stops the helper.
const ADDRESS_SPACE: u64 = 3 << 30;
/// How long a document may take to open.
const OPEN_WAIT: Duration = Duration::from_secs(20);
/// How long one page may take to draw; past it the renderer is taken to be
/// stuck and its helper is stopped, so a closed preview leaves nothing behind.
const PAGE_WAIT: Duration = Duration::from_secs(30);

const SIZES: u8 = 1;
const PAGE: u8 = 2;
const FRAME: u8 = 3;

/// A page's width and height in points.
pub(crate) type PageSize = (f32, f32);

/// An open document in its helper. Dropping it stops the helper, even while
/// a page is being drawn, and that draw then fails.
pub(crate) struct Document {
    helper: Arc<Helper>,
    turn: Arc<Mutex<()>>,
    sizes: Vec<PageSize>,
}

/// Draws pages of a document; cloned into the tasks that draw them. One page
/// is drawn at a time, so each request gets its own reply.
#[derive(Clone)]
pub(crate) struct Pages {
    helper: Arc<Helper>,
    turn: Arc<Mutex<()>>,
}

impl Document {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let helper = Helper::spawn("pdf", vec![path.as_os_str().to_owned()], Limits { address_space: Some(ADDRESS_SPACE) })?;
        let (tag, payload) = helper.receive(Some(OPEN_WAIT)).context("the PDF did not open")?;
        match tag {
            SIZES => Ok(Self { helper: Arc::new(helper), turn: Arc::default(), sizes: read_sizes(&payload)? }),
            helper::ERROR => Err(helper::failure(&payload)),
            _ => bail!("the PDF helper sent an unexpected message"),
        }
    }

    /// Every page's size, in order.
    pub(crate) fn sizes(&self) -> &[PageSize] {
        &self.sizes
    }

    pub(crate) fn pages(&self) -> Pages {
        Pages { helper: self.helper.clone(), turn: self.turn.clone() }
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        self.helper.kill();
    }
}

impl Pages {
    /// Draws page `index` (from 0) on white, `width` pixels wide, as BGRA.
    pub(crate) fn render(&self, index: usize, width: u32) -> Result<image::Frame> {
        let mut request = Vec::with_capacity(8);
        request.extend_from_slice(&u32::try_from(index)?.to_le_bytes());
        request.extend_from_slice(&width.to_le_bytes());
        let _turn = self.turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.helper.send(PAGE, &request)?;
        let (tag, payload) = match self.helper.receive(Some(PAGE_WAIT)) {
            Ok(message) => message,
            Err(error) => {
                self.helper.kill();
                return Err(error.context(format!("page {} did not draw", index + 1)));
            }
        };
        match tag {
            FRAME => {
                let (width, height, pixels) = helper::frame(payload, MAX_EDGE as u32)?;
                ensure!(u64::from(width) * u64::from(height) <= MAX_PIXELS, "the PDF helper sent too large a page");
                let buffer = image::RgbaImage::from_raw(width, height, pixels).context("cannot read the drawn page")?;
                Ok(image::Frame::new(buffer))
            }
            helper::ERROR => Err(helper::failure(&payload)),
            _ => bail!("the PDF helper sent an unexpected message"),
        }
    }
}

fn read_sizes(payload: &[u8]) -> Result<Vec<PageSize>> {
    let mut fields = Fields(payload);
    let count = fields.u32()? as usize;
    ensure!(count > 0 && payload.len() == 4 + count * 8, "the PDF helper sent bad page sizes");
    (0..count)
        .map(|_| {
            let (width, height) = (fields.f32()?, fields.f32()?);
            ensure!(width.is_finite() && height.is_finite() && width > 0. && height > 0., "the PDF helper sent bad page sizes");
            Ok((width, height))
        })
        .collect()
}

/// The helper's side: `pdf PATH`.
pub(crate) fn serve(args: Vec<OsString>, mut input: Input, output: &mut Output) -> Result<()> {
    let [path] = args.as_slice() else { bail!("the PDF helper takes a path") };
    let document = platform::Renderer::open(Path::new(path))?;
    let sizes = document.sizes();
    let mut payload = u32::try_from(sizes.len())?.to_le_bytes().to_vec();
    for (width, height) in &sizes {
        payload.extend_from_slice(&width.to_bits().to_le_bytes());
        payload.extend_from_slice(&height.to_bits().to_le_bytes());
    }
    helper::send(output, SIZES, &payload)?;
    // Ends when the app closes the document.
    while let Ok((tag, request)) = helper::receive(&mut input) {
        ensure!(tag == PAGE, "the PDF helper was sent an unexpected message");
        let mut fields = Fields(&request);
        let (index, width) = (fields.u32()? as usize, fields.u32()?);
        match document.render(index, width.clamp(1, MAX_EDGE as u32)) {
            Ok(frame) => {
                let buffer = frame.buffer();
                helper::send(output, FRAME, &helper::frame_payload(buffer.width(), buffer.height(), buffer.as_raw()))?;
            }
            Err(error) => helper::send(output, helper::ERROR, format!("{error:#}").as_bytes())?,
        }
    }
    Ok(())
}

/// The pixel size to draw a page of `width` x `height` points at, `target`
/// pixels wide, keeping its shape within the pixel and edge limits.
fn page_pixels(width: f64, height: f64, target: u32) -> Option<(u32, u32)> {
    if !(width.is_finite() && height.is_finite() && width > 0. && height > 0.) {
        return None;
    }
    let mut scale = f64::from(target.max(1)) / width;
    let pixels = width * height * scale * scale;
    if pixels > MAX_PIXELS as f64 {
        scale *= (MAX_PIXELS as f64 / pixels).sqrt();
    }
    // One scale for both edges, so a long page keeps its shape.
    scale = scale.min(MAX_EDGE as f64 / width).min(MAX_EDGE as f64 / height);
    let edge = |length: f64| ((length * scale).floor() as u64).clamp(1, MAX_EDGE) as u32;
    Some((edge(width), edge(height)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn pages_are_drawn_at_the_width_asked_within_a_pixel_budget() {
        assert_eq!(page_pixels(612., 792., 1200), Some((1200, 1552)));
        let (w, h) = page_pixels(612., 20_000., 2400).unwrap();
        assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);
        assert!(page_pixels(1., 100_000., 2400).is_some_and(|(w, h)| u64::from(w).max(u64::from(h)) <= MAX_EDGE));
        assert_eq!(page_pixels(0., 792., 1200), None);
        assert_eq!(page_pixels(f64::NAN, 792., 1200), None);
    }

    /// A PDF of `pages` pages, 200 x 100 points, each with a blue square at its bottom left.
    pub(crate) fn sample(pages: usize) -> Vec<u8> {
        let content = "0 0 1 rg 0 0 50 50 re f";
        let kids: Vec<String> = (0..pages).map(|page| format!("{} 0 R", 4 + page)).collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        objects.extend((0..pages).map(|_| "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 3 0 R >>".to_string()));
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        pdf
    }

    #[test]
    fn the_system_draws_a_page_on_white_at_the_width_asked() {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}.pdf", std::process::id()));
        std::fs::write(&path, sample(1)).unwrap();
        let document = Document::open(&path).unwrap();
        let page = document.pages().render(0, 400).unwrap();
        std::fs::remove_file(&path).unwrap();
        let [(width, height)] = document.sizes() else { panic!("one page") };
        assert!((width - 200.).abs() < 0.01 && (height - 100.).abs() < 0.01, "{width} x {height} points");
        let buffer = page.buffer();
        assert_eq!(buffer.dimensions(), (400, 200));
        // BGRA: white at the top right, blue at the bottom left.
        assert_eq!(buffer.get_pixel(390, 10).0, [255, 255, 255, 255]);
        assert_eq!(buffer.get_pixel(10, 190).0, [255, 0, 0, 255]);
        assert!(document.pages().render(1, 400).is_err());
        let pages = document.pages();
        drop(document);
        assert!(pages.render(0, 400).is_err(), "the helper stops with its document");
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_refused() {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}-broken.pdf", std::process::id()));
        std::fs::write(&path, "not a pdf").unwrap();
        assert!(Document::open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_long_page_keeps_its_shape() {
        let (w, h) = page_pixels(200., 20_000., 2400).unwrap();
        assert_eq!(h, MAX_EDGE as u32);
        assert!((f64::from(w) / f64::from(h) - 0.01).abs() < 0.001, "{w} x {h}");
    }
}
