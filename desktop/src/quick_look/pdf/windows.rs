//! `Windows.Data.Pdf`, in a helper process as thumbnails are: some graphics
//! drivers crash when the PDF renderer unloads, and a broken file should take
//! only the helper down. One run reads the page sizes; each page is one more.

use std::ffi::OsString;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{ensure, Context as _, Result};
use windows::{
    core::HSTRING,
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::{StorageFile, Streams::InMemoryRandomAccessStream},
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

use super::{page_pixels, PageSize};
use crate::local::thumbnails::{read_stream_up_to, run_worker};

const WORKER: &str = "--pdf-page-worker";
/// A drawn page as PNG.
const MAX_OUTPUT: u64 = 64 << 20;
/// Eight bytes a page, for documents of a few hundred thousand pages.
const MAX_SIZES: u64 = 4 << 20;

pub(crate) struct Document {
    path: PathBuf,
    sizes: Vec<PageSize>,
}

impl Document {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let args: [OsString; 3] = [WORKER.into(), "sizes".into(), path.into()];
        let output = run_worker(&args, Duration::from_secs(20), MAX_SIZES).context("Windows could not read the PDF")?;
        let sizes = parse_sizes(&output)?;
        Ok(Self { path: path.to_path_buf(), sizes })
    }

    /// Every page's size, in order.
    pub(crate) fn sizes(&self) -> &[PageSize] {
        &self.sizes
    }

    /// Draws page `index` (from 0) on white, `width` pixels wide.
    pub(crate) fn render(&self, index: usize, width: u32) -> Result<image::Frame> {
        let args: [OsString; 5] = [WORKER.into(), "page".into(), index.to_string().into(), width.to_string().into(), self.path.clone().into()];
        let output = run_worker(&args, Duration::from_secs(20), MAX_OUTPUT).context("Windows could not draw the PDF page")?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(super::MAX_PIXELS * 4 + (1 << 20));
        let mut pixels = boxbox_thumbnail::decode_png(Cursor::new(&output), limits).context("cannot read the drawn page")?.into_rgba8();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(image::Frame::new(pixels))
    }
}

/// The page count as four little-endian bytes, then each page's width and height as `f32`s.
fn parse_sizes(output: &[u8]) -> Result<Vec<PageSize>> {
    ensure!(output.len() >= 4, "Windows could not read the PDF");
    let count = u32::from_le_bytes([output[0], output[1], output[2], output[3]]) as usize;
    let body = &output[4..];
    ensure!(count > 0 && body.len() == count * 8, "Windows could not read the PDF");
    let number = |bytes: &[u8]| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    Ok(body.chunks_exact(8).map(|pair| (number(&pair[..4]), number(&pair[4..]))).collect())
}

/// The helper's side: `--pdf-page-worker sizes PATH` writes the page sizes
/// (`parse_sizes`), and `--pdf-page-worker page PAGE WIDTH PATH` the page as PNG.
pub(crate) fn dispatch_worker() {
    let mut args = std::env::args_os().skip(1);
    if !args.next().is_some_and(|arg| arg == WORKER) {
        return;
    }
    let mut run = || -> Result<()> {
        let number = |arg: Option<OsString>| arg.and_then(|arg| arg.to_str()?.parse::<u32>().ok());
        let mode = args.next().context("missing mode")?;
        let bytes = if mode == "sizes" {
            let path = PathBuf::from(args.next().context("missing path")?);
            ensure!(args.next().is_none(), "unexpected argument");
            sizes(&path)?
        } else {
            ensure!(mode == "page", "unknown mode");
            let page = number(args.next()).context("invalid page")?;
            let width = number(args.next()).context("invalid width")?;
            let path = PathBuf::from(args.next().context("missing path")?);
            ensure!(args.next().is_none(), "unexpected argument");
            draw(&path, page, width)?
        };
        let mut output = std::io::stdout().lock();
        output.write_all(&bytes)?;
        output.flush()?;
        Ok(())
    };
    let result = run();
    if let Err(error) = &result {
        eprintln!("{error:#}");
    }
    let code = u32::from(result.is_err());
    // As the thumbnail helper: end without DLL detach, where drivers crash.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code);
    }
    std::process::exit(code as i32);
}

struct Apartment;

impl Apartment {
    /// The helper owns this MTA for its one request.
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

fn load(path: &Path) -> Result<PdfDocument> {
    let wide = crate::windows::shell_path(path);
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from_wide(&wide[..wide.len() - 1]))?.get()?;
    Ok(PdfDocument::LoadFromFileAsync(&file)?.get()?)
}

fn sizes(path: &Path) -> Result<Vec<u8>> {
    let _apartment = Apartment::enter()?;
    let document = load(path)?;
    let count = document.PageCount()?;
    ensure!(count > 0, "the PDF has no pages");
    let mut bytes = count.to_le_bytes().to_vec();
    for index in 0..count {
        let page = document.GetPage(index)?;
        let bounds = page.Size()?;
        page.Close()?;
        bytes.extend_from_slice(&bounds.Width.to_le_bytes());
        bytes.extend_from_slice(&bounds.Height.to_le_bytes());
    }
    Ok(bytes)
}

fn draw(path: &Path, index: u32, target: u32) -> Result<Vec<u8>> {
    let _apartment = Apartment::enter()?;
    let document = load(path)?;
    let count = document.PageCount()?;
    ensure!(index < count, "the PDF has {count} pages");
    let page = document.GetPage(index)?;
    let bounds = page.Size()?;
    let (width, height) = page_pixels(f64::from(bounds.Width), f64::from(bounds.Height), target).context("the page has no size")?;
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(width)?;
    options.SetDestinationHeight(height)?;
    options.SetBitmapEncoderId(windows::Graphics::Imaging::BitmapEncoder::PngEncoderId()?)?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?.get()?;
    page.Close()?;
    read_stream_up_to(stream.GetInputStreamAt(0)?, stream.Size()?, MAX_OUTPUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_sizes_read_back_as_the_helper_writes_them() {
        let mut bytes = 2u32.to_le_bytes().to_vec();
        for value in [612f32, 792., 842., 595.] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        assert_eq!(parse_sizes(&bytes).unwrap(), [(612., 792.), (842., 595.)]);
        assert!(parse_sizes(&bytes[..10]).is_err());
    }
}
