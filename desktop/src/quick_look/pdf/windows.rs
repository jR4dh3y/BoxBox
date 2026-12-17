//! `Windows.Data.Pdf` in the PDF helper (`pdf.rs`). The helper ends without
//! unloading the renderer, where some graphics drivers crash.

use std::io::Cursor;
use std::path::Path;

use anyhow::{ensure, Context as _, Result};
use windows::{
    core::HSTRING,
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::{StorageFile, Streams::InMemoryRandomAccessStream},
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

use super::{page_pixels, PageSize, MAX_PIXELS};
use crate::local::thumbnails::read_stream_up_to;

/// A drawn page as PNG.
const MAX_PNG: u64 = 64 << 20;

struct Apartment;

impl Apartment {
    /// The helper owns this MTA while the document is open.
    fn enter() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(super) struct Renderer {
    document: PdfDocument,
    _apartment: Apartment,
}

impl Renderer {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let apartment = Apartment::enter()?;
        let wide = crate::windows::shell_path(path);
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from_wide(&wide[..wide.len() - 1]))?.join()?;
        let document = PdfDocument::LoadFromFileAsync(&file)?.join().context("Windows could not open the PDF")?;
        ensure!(document.PageCount()? > 0, "the PDF has no pages");
        Ok(Self { document, _apartment: apartment })
    }

    /// Every page's size; one that cannot be read takes the size of the page before it.
    pub(super) fn sizes(&self) -> Vec<PageSize> {
        let count = self.document.PageCount().unwrap_or(0);
        let mut sizes: Vec<PageSize> = Vec::with_capacity(count as usize);
        for index in 0..count {
            let read = self.document.GetPage(index).ok().and_then(|page| {
                let size = page.Size().ok();
                let _ = page.Close();
                size
            });
            let fallback = sizes.last().copied().unwrap_or((612., 792.));
            // Windows gives the size in 96-dpi pixels; a point is 1/72 inch.
            sizes.push(read.filter(|size| size.Width > 0. && size.Height > 0.).map_or(fallback, |size| (size.Width * 0.75, size.Height * 0.75)));
        }
        sizes
    }

    pub(super) fn render(&self, index: usize, target: u32) -> Result<image::Frame> {
        let count = self.document.PageCount()?;
        let index = u32::try_from(index)?;
        ensure!(index < count, "the PDF has {count} pages");
        let page = self.document.GetPage(index)?;
        let bounds = page.Size()?;
        let (width, height) = page_pixels(f64::from(bounds.Width), f64::from(bounds.Height), target).context("the page has no size")?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width)?;
        options.SetDestinationHeight(height)?;
        options.SetBitmapEncoderId(windows::Graphics::Imaging::BitmapEncoder::PngEncoderId()?)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
        page.Close()?;
        let png = read_stream_up_to(stream.GetInputStreamAt(0)?, stream.Size()?, MAX_PNG)?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(MAX_PIXELS * 4 + (1 << 20));
        let mut pixels = boxbox_thumbnail::decode_png(Cursor::new(&png), limits).context("cannot read the drawn page")?.into_rgba8();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(image::Frame::new(pixels))
    }
}
