//! Poppler's GLib API, opened at run time. A document is not safe to share
//! between threads, so each open one lives on its own thread, which reads
//! every page's size when it opens and then draws the pages it is asked for.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::{mpsc, OnceLock};

use anyhow::{anyhow, bail, Context as _, Result};

use super::{page_pixels, PageSize};
use crate::library::functions;

// Mirrors a C layout; some fields are only there for their size.
#[allow(dead_code)]
#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

functions! {
    struct Poppler {
        poppler_document_new_from_file: fn(*const c_char, *const c_char, *mut *mut GError) -> *mut c_void,
        poppler_document_get_n_pages: fn(*mut c_void) -> c_int,
        poppler_document_get_page: fn(*mut c_void, c_int) -> *mut c_void,
        poppler_page_get_size: fn(*mut c_void, *mut f64, *mut f64),
        poppler_page_render: fn(*mut c_void, *mut c_void),
    }
}

functions! {
    struct Cairo {
        cairo_image_surface_create: fn(c_int, c_int, c_int) -> *mut c_void,
        cairo_surface_status: fn(*mut c_void) -> c_int,
        cairo_surface_flush: fn(*mut c_void),
        cairo_surface_destroy: fn(*mut c_void),
        cairo_image_surface_get_data: fn(*mut c_void) -> *mut u8,
        cairo_image_surface_get_stride: fn(*mut c_void) -> c_int,
        cairo_create: fn(*mut c_void) -> *mut c_void,
        cairo_status: fn(*mut c_void) -> c_int,
        cairo_destroy: fn(*mut c_void),
        cairo_scale: fn(*mut c_void, f64, f64),
        cairo_set_source_rgb: fn(*mut c_void, f64, f64, f64),
        cairo_paint: fn(*mut c_void),
    }
}

functions! {
    struct GLib {
        g_filename_to_uri: fn(*const c_char, *const c_char, *mut *mut GError) -> *mut c_char,
        g_free: fn(*mut c_void),
        g_error_free: fn(*mut GError),
    }
}

functions! {
    struct GObject {
        g_object_unref: fn(*mut c_void),
    }
}

struct Libraries {
    poppler: Poppler,
    cairo: Cairo,
    glib: GLib,
    gobject: GObject,
}

/// `CAIRO_FORMAT_ARGB32`: premultiplied BGRA in memory on little-endian machines.
const ARGB32: c_int = 0;

fn libraries() -> Result<&'static Libraries> {
    static LIBRARIES: OnceLock<Result<Libraries, String>> = OnceLock::new();
    LIBRARIES
        .get_or_init(|| {
            Ok(Libraries {
                poppler: Poppler::load(&["libpoppler-glib.so.8", "libpoppler-glib.so"])?,
                cairo: Cairo::load(&["libcairo.so.2", "libcairo.so"])?,
                glib: GLib::load(&["libglib-2.0.so.0", "libglib-2.0.so"])?,
                gobject: GObject::load(&["libgobject-2.0.so.0", "libgobject-2.0.so"])?,
            })
        })
        .as_ref()
        .map_err(|error| anyhow!("PDF previews need Poppler's GLib library (libpoppler-glib): {error}"))
}

/// Takes a GError's message and frees it.
fn take_error(glib: &GLib, error: *mut GError) -> String {
    if error.is_null() {
        return "unknown error".into();
    }
    // SAFETY: a GError set by GLib or Poppler, freed once here.
    unsafe {
        let message = if (*error).message.is_null() { "unknown error".into() } else { CStr::from_ptr((*error).message).to_string_lossy().into_owned() };
        (glib.g_error_free)(error);
        message
    }
}

type Request = (usize, u32, mpsc::Sender<Result<image::Frame>>);

pub(crate) struct Document {
    requests: mpsc::Sender<Request>,
    sizes: Vec<PageSize>,
}

impl Document {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let libraries = libraries()?;
        let (opened, ready) = mpsc::channel();
        let (requests, incoming) = mpsc::channel::<Request>();
        let path = CString::new(path.as_os_str().as_bytes()).context("the path holds a NUL byte")?;
        std::thread::Builder::new()
            .name("pdf-preview".into())
            .spawn(move || {
                let document = match OpenDocument::new(libraries, &path) {
                    Ok(document) => {
                        let _ = opened.send(Ok(document.sizes()));
                        document
                    }
                    Err(error) => {
                        let _ = opened.send(Err(error));
                        return;
                    }
                };
                // Ends when the last `Document` goes.
                for (page, width, reply) in incoming {
                    let _ = reply.send(document.render(page, width));
                }
            })
            .context("cannot start the PDF renderer")?;
        let sizes = ready.recv().context("the PDF renderer stopped")??;
        Ok(Self { requests, sizes })
    }

    /// Every page's size, in order.
    pub(crate) fn sizes(&self) -> &[PageSize] {
        &self.sizes
    }

    /// Draws page `index` (from 0) on white, `width` pixels wide.
    pub(crate) fn render(&self, index: usize, width: u32) -> Result<image::Frame> {
        let (reply, answer) = mpsc::channel();
        self.requests.send((index, width, reply)).map_err(|_| anyhow!("the PDF renderer stopped"))?;
        answer.recv().map_err(|_| anyhow!("the PDF renderer stopped"))?
    }
}

/// A PopplerDocument, used only on the thread that opened it.
struct OpenDocument {
    libraries: &'static Libraries,
    document: *mut c_void,
    count: usize,
}

impl OpenDocument {
    fn new(libraries: &'static Libraries, path: &CStr) -> Result<Self> {
        let Libraries { poppler, glib, .. } = libraries;
        let mut error = std::ptr::null_mut();
        // SAFETY: `path` is NUL-terminated; GLib returns a new string or sets `error`.
        let uri = unsafe { (glib.g_filename_to_uri)(path.as_ptr(), std::ptr::null(), &mut error) };
        if uri.is_null() {
            bail!("cannot name the PDF as a URI: {}", take_error(glib, error));
        }
        // SAFETY: `uri` is GLib's string, freed right after; no password is given.
        let document = unsafe {
            let document = (poppler.poppler_document_new_from_file)(uri, std::ptr::null(), &mut error);
            (glib.g_free)(uri.cast());
            document
        };
        if document.is_null() {
            bail!("{}", take_error(glib, error));
        }
        // SAFETY: a document Poppler just opened.
        let count = unsafe { (poppler.poppler_document_get_n_pages)(document) }.max(0) as usize;
        let document = Self { libraries, document, count };
        if count == 0 {
            bail!("the PDF has no pages");
        }
        Ok(document)
    }

    /// Page `index`, released when the guard goes.
    fn page(&self, index: usize) -> Result<PageRef<'_>> {
        if index >= self.count {
            bail!("the PDF has {} pages", self.count);
        }
        // SAFETY: the index is in range; the page is a new reference, released by the guard.
        let page = unsafe { (self.libraries.poppler.poppler_document_get_page)(self.document, index as c_int) };
        if page.is_null() {
            bail!("cannot read page {}", index + 1);
        }
        Ok(PageRef(&self.libraries.gobject, page))
    }

    fn size(&self, page: &PageRef) -> (f64, f64) {
        let (mut points_wide, mut points_high) = (0., 0.);
        // SAFETY: a live page; Poppler writes both sizes.
        unsafe { (self.libraries.poppler.poppler_page_get_size)(page.1, &mut points_wide, &mut points_high) };
        (points_wide, points_high)
    }

    /// Every page's size; one that cannot be read takes the size of the page before it.
    fn sizes(&self) -> Vec<PageSize> {
        let mut sizes: Vec<PageSize> = Vec::with_capacity(self.count);
        for index in 0..self.count {
            let read = self.page(index).ok().map(|page| self.size(&page)).filter(|(w, h)| w.is_finite() && h.is_finite() && *w > 0. && *h > 0.);
            let fallback = sizes.last().copied().unwrap_or((612., 792.));
            sizes.push(read.map_or(fallback, |(w, h)| (w as f32, h as f32)));
        }
        sizes
    }

    fn render(&self, index: usize, target: u32) -> Result<image::Frame> {
        let Libraries { poppler, cairo, .. } = self.libraries;
        let held = self.page(index)?;
        let (points_wide, points_high) = self.size(&held);
        let page = held.1;
        let (width, height) = page_pixels(points_wide, points_high, target).context("the page has no size")?;
        let pixels = Surface::new(cairo, width, height)?;
        // SAFETY: a valid surface; the context is destroyed before the pixels are read.
        unsafe {
            let context = (cairo.cairo_create)(pixels.0);
            if (cairo.cairo_status)(context) != 0 {
                (cairo.cairo_destroy)(context);
                bail!("cannot draw the page");
            }
            // Pages have no background of their own.
            (cairo.cairo_set_source_rgb)(context, 1., 1., 1.);
            (cairo.cairo_paint)(context);
            (cairo.cairo_scale)(context, f64::from(width) / points_wide, f64::from(height) / points_high);
            (poppler.poppler_page_render)(page, context);
            (cairo.cairo_destroy)(context);
        }
        pixels.frame(width, height)
    }
}

struct PageRef<'a>(&'a GObject, *mut c_void);

impl Drop for PageRef<'_> {
    fn drop(&mut self) {
        // SAFETY: the reference `page` took, released once.
        unsafe { (self.0.g_object_unref)(self.1) };
    }
}

impl Drop for OpenDocument {
    fn drop(&mut self) {
        // SAFETY: the document opened in `new`, released once.
        unsafe { (self.libraries.gobject.g_object_unref)(self.document) };
    }
}

struct Surface<'a>(*mut c_void, &'a Cairo);

impl<'a> Surface<'a> {
    fn new(cairo: &'a Cairo, width: u32, height: u32) -> Result<Self> {
        // SAFETY: sizes are within `MAX_PIXELS`, so they fit a C int.
        let surface = Surface(unsafe { (cairo.cairo_image_surface_create)(ARGB32, width as c_int, height as c_int) }, cairo);
        // SAFETY: cairo returns an error surface rather than null.
        if unsafe { (cairo.cairo_surface_status)(surface.0) } != 0 {
            bail!("not enough memory to draw the page");
        }
        Ok(surface)
    }

    /// The pixels, which on white are opaque, so premultiplied BGRA is plain BGRA.
    fn frame(&self, width: u32, height: u32) -> Result<image::Frame> {
        let cairo = self.1;
        let row = width as usize * 4;
        // SAFETY: a flushed image surface of `height` rows, `stride` bytes apart.
        let bgra = unsafe {
            (cairo.cairo_surface_flush)(self.0);
            let data = (cairo.cairo_image_surface_get_data)(self.0);
            let stride = (cairo.cairo_image_surface_get_stride)(self.0).max(0) as usize;
            if data.is_null() || stride < row {
                bail!("cannot read the drawn page");
            }
            let mut bgra = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                bgra.extend_from_slice(std::slice::from_raw_parts(data.add(y * stride), row));
            }
            bgra
        };
        let buffer = image::RgbaImage::from_raw(width, height, bgra).context("cannot read the drawn page")?;
        Ok(image::Frame::new(buffer))
    }
}

impl Drop for Surface<'_> {
    fn drop(&mut self) {
        // SAFETY: the surface made in `new`, destroyed once.
        unsafe { (self.1.cairo_surface_destroy)(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF, 200 x 100 points, with a blue square at its bottom left.
    fn sample() -> Vec<u8> {
        let content = "0 0 1 rg 0 0 50 50 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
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
    fn poppler_draws_a_page_on_white_at_the_width_asked() {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}.pdf", std::process::id()));
        std::fs::write(&path, sample()).unwrap();
        let document = Document::open(&path).unwrap();
        let page = document.render(0, 400).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(document.sizes(), [(200., 100.)]);
        let buffer = page.buffer();
        assert_eq!(buffer.dimensions(), (400, 200));
        // BGRA: white at the top right, blue at the bottom left.
        assert_eq!(buffer.get_pixel(390, 10).0, [255, 255, 255, 255]);
        assert_eq!(buffer.get_pixel(10, 190).0, [255, 0, 0, 255]);
        assert!(document.render(1, 400).is_err());
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_refused() {
        let path = std::env::temp_dir().join(format!("boxbox-quick-look-{}-broken.pdf", std::process::id()));
        std::fs::write(&path, "not a pdf").unwrap();
        assert!(Document::open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
