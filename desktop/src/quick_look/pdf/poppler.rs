//! Poppler's GLib API, opened at run time in the PDF helper (`pdf.rs`), which
//! reads every page's size when it opens and then draws the pages it is asked for.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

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

/// A PopplerDocument, used only on the thread that opened it.
pub(super) struct Renderer {
    libraries: &'static Libraries,
    document: *mut c_void,
    count: usize,
}

impl Renderer {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let libraries = libraries()?;
        let path = CString::new(path.as_os_str().as_bytes()).context("the path holds a NUL byte")?;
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
    pub(super) fn sizes(&self) -> Vec<PageSize> {
        let mut sizes: Vec<PageSize> = Vec::with_capacity(self.count);
        for index in 0..self.count {
            let read = self.page(index).ok().map(|page| self.size(&page)).filter(|(w, h)| w.is_finite() && h.is_finite() && *w > 0. && *h > 0.);
            let fallback = sizes.last().copied().unwrap_or((612., 792.));
            sizes.push(read.map_or(fallback, |(w, h)| (w as f32, h as f32)));
        }
        sizes
    }

    pub(super) fn render(&self, index: usize, target: u32) -> Result<image::Frame> {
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

impl Drop for Renderer {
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
