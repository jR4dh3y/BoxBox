//! `Windows.Data.Pdf`, in a helper process as thumbnails are: some graphics
//! drivers crash when the PDF renderer unloads, and a broken file should take
//! only the helper down. Each page is one run of the helper.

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

use super::{page_pixels, Page};
use crate::local::thumbnails::{read_stream_up_to, run_worker};

const WORKER: &str = "--pdf-page-worker";
/// A drawn page as PNG, plus the page count before it.
const MAX_OUTPUT: u64 = 64 << 20;

pub(crate) struct Document {
    path: PathBuf,
}

impl Document {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Ok(Self { path: path.to_path_buf() })
    }

    /// Draws page `index` (from 0) on white, `width` pixels wide.
    pub(crate) fn render(&self, index: usize, width: u32) -> Result<Page> {
        let args: [OsString; 4] = [WORKER.into(), index.to_string().into(), width.to_string().into(), self.path.clone().into()];
        let output = run_worker(&args, Duration::from_secs(20), MAX_OUTPUT).context("Windows could not draw the PDF page")?;
        ensure!(output.len() > 4, "Windows could not draw the PDF page");
        let count = u32::from_le_bytes([output[0], output[1], output[2], output[3]]) as usize;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(super::MAX_PIXELS * 4 + (1 << 20));
        let mut pixels = boxbox_thumbnail::decode_png(Cursor::new(&output[4..]), limits).context("cannot read the drawn page")?.into_rgba8();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(Page { frame: image::Frame::new(pixels), count })
    }
}

/// The helper's side: `--pdf-page-worker PAGE WIDTH PATH` writes the page count
/// as four little-endian bytes, then the page as PNG.
pub(crate) fn dispatch_worker() {
    let mut args = std::env::args_os().skip(1);
    if !args.next().is_some_and(|arg| arg == WORKER) {
        return;
    }
    let mut run = || -> Result<()> {
        let number = |arg: Option<OsString>| arg.and_then(|arg| arg.to_str()?.parse::<u32>().ok());
        let page = number(args.next()).context("invalid page")?;
        let width = number(args.next()).context("invalid width")?;
        let path = PathBuf::from(args.next().context("missing path")?);
        ensure!(args.next().is_none(), "unexpected argument");
        let (count, png) = draw(&path, page, width)?;
        let mut output = std::io::stdout().lock();
        output.write_all(&count.to_le_bytes())?;
        output.write_all(&png)?;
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

fn draw(path: &Path, index: u32, target: u32) -> Result<(u32, Vec<u8>)> {
    // The helper owns this MTA for its one request.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }
    let _apartment = Apartment;

    let wide = crate::windows::shell_path(path);
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from_wide(&wide[..wide.len() - 1]))?.get()?;
    let document = PdfDocument::LoadFromFileAsync(&file)?.get()?;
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
    let png = read_stream_up_to(stream.GetInputStreamAt(0)?, stream.Size()?, MAX_OUTPUT - 4)?;
    Ok((count, png))
}
