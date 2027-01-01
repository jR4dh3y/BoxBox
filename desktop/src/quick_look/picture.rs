//! Pictures at full size for Quick Look: the raster formats the app decodes
//! itself, animated GIF, WebP and APNG frame by frame, and SVG through resvg.
//! Other types (HEIF, AVIF, camera RAW) come from the system's thumbnailer.

use std::io::{BufReader, Read};
use std::path::Path;

use anyhow::{bail, ensure, Context as _, Result};
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

/// Larger pictures are scaled down to fit: more than a screen, and well under
/// a GPU texture's limit.
pub(crate) const MAX_EDGE: u32 = 4096;
/// SVGs are drawn at least this wide, so small icons stay sharp when enlarged.
const MIN_VECTOR_EDGE: u32 = 1024;
/// Decoded frames of one animation, past which only its first frame shows.
const MAX_ANIMATION_BYTES: u64 = 256 << 20;
const MAX_SVG_BYTES: u64 = 32 << 20;

/// BGRA frames, as GPUI draws them, and the picture's own size.
pub(crate) struct Picture {
    pub(crate) frames: Vec<image::Frame>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// The longest edge of the frosted copy drawn behind the controls. GPUI scales
/// it up with linear filtering, which with the blur reads as frosted glass.
const AMBIENT_EDGE: u32 = 48;

/// A small, blurred copy of `pixels`, in the same channel order.
pub(crate) fn ambient(pixels: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = pixels.dimensions();
    let (width, height) = fit(width, height, AMBIENT_EDGE);
    image::imageops::blur(&image::imageops::thumbnail(pixels, width, height), 1.6)
}

/// `width` x `height` scaled to fit `edge`, at least a pixel each way.
fn fit(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= edge {
        return (width.max(1), height.max(1));
    }
    ((u64::from(width) * u64::from(edge) / u64::from(longest)).max(1) as u32, (u64::from(height) * u64::from(edge) / u64::from(longest)).max(1) as u32)
}

/// The picture at `path`, scaled down to fit `edge` pixels each way.
pub(crate) fn decode(path: &Path, edge: u32) -> Result<Picture> {
    let svg = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "svg" | "svgz"));
    if svg {
        return vector(path, edge);
    }
    let reader = ImageReader::new(BufReader::new(super::content::open_regular(path)?)).with_guessed_format()?;
    let format = reader.format().context("not a picture this app reads")?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(1 << 30);
    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(reader.into_inner())?;
            decoder.set_limits(limits)?;
            canvas(decoder.dimensions())?;
            animated(decoder, edge)
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(reader.into_inner())?;
            if !decoder.has_animation() {
                return still(decoder, limits, edge);
            }
            decoder.set_limits(limits)?;
            canvas(decoder.dimensions())?;
            animated(decoder, edge)
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(reader.into_inner(), limits.clone())?;
            if !decoder.is_apng()? {
                return still(decoder, limits, edge);
            }
            canvas(decoder.dimensions())?;
            animated(decoder.apng()?, edge)
        }
        ImageFormat::Jpeg | ImageFormat::Bmp | ImageFormat::Tiff | ImageFormat::Ico | ImageFormat::Qoi => {
            let mut reader = reader;
            reader.limits(limits.clone());
            still(reader.into_decoder()?, limits, edge)
        }
        other => bail!("{other:?} pictures are not decoded here"),
    }
}

fn still(mut decoder: impl ImageDecoder, mut limits: Limits, edge: u32) -> Result<Picture> {
    let orientation = decoder.orientation()?;
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    // As cameras mean it to be seen, which is how other viewers show it.
    picture.apply_orientation(orientation);
    let (width, height) = (picture.width(), picture.height());
    if width > edge || height > edge {
        picture = picture.thumbnail(edge, edge);
    }
    Ok(Picture { frames: vec![image::Frame::new(bgra(picture.into_rgba8()))], width, height })
}

/// Every frame of an animation is decoded at its canvas size, so a canvas
/// whose one frame would pass the animation's budget is refused before any is.
fn canvas((width, height): (u32, u32)) -> Result<()> {
    ensure!(u64::from(width) * u64::from(height) * 4 <= MAX_ANIMATION_BYTES, "the animation's canvas, {width} x {height}, is too large to show");
    Ok(())
}

fn animated<'a>(decoder: impl AnimationDecoder<'a>, edge: u32) -> Result<Picture> {
    let mut frames = Vec::new();
    let mut bytes = 0u64;
    for frame in decoder.into_frames() {
        let frame = frame?;
        bytes += frame.buffer().as_raw().len() as u64;
        if bytes > MAX_ANIMATION_BYTES && !frames.is_empty() {
            frames.truncate(1);
            break;
        }
        frames.push(frame);
    }
    let first = frames.first().context("the animation has no frames")?;
    let (width, height) = first.buffer().dimensions();
    let frames = frames
        .into_iter()
        .map(|frame| {
            let delay = frame.delay();
            let mut buffer = frame.into_buffer();
            if buffer.width() > edge || buffer.height() > edge {
                buffer = DynamicImage::ImageRgba8(buffer).thumbnail(edge, edge).into_rgba8();
            }
            image::Frame::from_parts(bgra(buffer), 0, 0, delay)
        })
        .collect();
    Ok(Picture { frames, width, height })
}

fn vector(path: &Path, edge: u32) -> Result<Picture> {
    let mut bytes = Vec::new();
    super::content::open_regular(path)?.take(MAX_SVG_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SVG_BYTES {
        bail!("the SVG is too large to draw");
    }
    // A compressed SVG (`.svgz`) is unpacked here, so its limit holds for what it unpacks to.
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice()).take(MAX_SVG_BYTES + 1).read_to_end(&mut unpacked)?;
        if unpacked.len() as u64 > MAX_SVG_BYTES {
            bail!("the SVG is too large to draw");
        }
        // usvg would unpack a second layer itself, without the limit.
        if unpacked.starts_with(&[0x1f, 0x8b]) {
            bail!("the SVG is compressed twice");
        }
        bytes = unpacked;
    }
    let (fontdb, sans) = fonts();
    let options = resvg::usvg::Options { fontdb, font_family: sans, ..resvg::usvg::Options::default() };
    let tree = resvg::usvg::Tree::from_data(&bytes, &options)?;
    let natural = tree.size();
    let longest = natural.width().max(natural.height());
    if !(longest.is_finite() && longest > 0.) {
        bail!("the SVG has no size");
    }
    let edge = (longest.ceil() as u32).clamp(MIN_VECTOR_EDGE.min(edge), edge);
    let scale = edge as f32 / longest;
    let (width, height) = (((natural.width() * scale).round() as u32).max(1), ((natural.height() * scale).round() as u32).max(1));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).context("the SVG has no size")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia keeps premultiplied pixels; GPUI takes them straight.
    let straight = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.blue(), color.green(), color.red(), color.alpha()]
        })
        .collect();
    let buffer = image::RgbaImage::from_raw(width, height, straight).context("cannot read the drawn SVG")?;
    Ok(Picture { frames: vec![image::Frame::new(buffer)], width: natural.width().round() as u32, height: natural.height().round() as u32 })
}

/// `image` turned a quarter, clockwise or back, every frame of it, for viewing.
pub(crate) fn turned(image: &gpui::RenderImage, clockwise: bool) -> Option<Picture> {
    let frames = (0..image.frame_count())
        .map(|index| {
            let size = image.size(index);
            let pixels = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, image.as_bytes(index)?.to_vec())?;
            let turned = if clockwise { image::imageops::rotate90(&pixels) } else { image::imageops::rotate270(&pixels) };
            Some(image::Frame::from_parts(turned, 0, 0, image.delay(index)))
        })
        .collect::<Option<Vec<_>>>()?;
    let (width, height) = frames.first()?.buffer().dimensions();
    Some(Picture { frames, width, height })
}

/// The system's fonts, read once, for text in SVGs, with the generic
/// families resolved by the desktop and a default for unstyled text.
fn fonts() -> (std::sync::Arc<resvg::usvg::fontdb::Database>, String) {
    static FONTS: std::sync::OnceLock<(std::sync::Arc<resvg::usvg::fontdb::Database>, String)> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = resvg::usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            let system = crate::system_fonts::resolve();
            let sans = system.sans.to_string();
            fonts.set_sans_serif_family(sans.clone());
            fonts.set_monospace_family(system.mono.to_string());
            #[cfg(target_os = "linux")]
            if let Some(serif) = crate::system_fonts::family(c"serif") {
                fonts.set_serif_family(serif.to_string());
            }
            (std::sync::Arc::new(fonts), sans)
        })
        .clone()
}

/// GPUI's channel order.
fn bgra(mut pixels: image::RgbaImage) -> image::RgbaImage {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    pixels
}

/// A picture the system's thumbnailer drew, as BGRA.
pub(crate) fn from_encoded(bytes: &[u8]) -> Result<Picture> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 << 20);
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    let picture = reader.decode()?;
    let (width, height) = (picture.width(), picture.height());
    Ok(Picture { frames: vec![image::Frame::new(bgra(picture.into_rgba8()))], width, height })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("boxbox-quick-look-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_photo_decodes_at_its_size_in_gpui_order() {
        let path = scratch("photo.png");
        image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 30, 10, 255])).save(&path).unwrap();
        let picture = decode(&path, MAX_EDGE).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((picture.width, picture.height), (300, 200));
        assert_eq!(picture.frames.len(), 1);
        assert_eq!(picture.frames[0].buffer().get_pixel(0, 0).0, [10, 30, 200, 255]);
    }

    #[test]
    fn a_large_picture_is_scaled_to_fit_and_keeps_its_size() {
        let path = scratch("wide.png");
        image::RgbImage::new(MAX_EDGE * 2, 100).save(&path).unwrap();
        let picture = decode(&path, MAX_EDGE).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((picture.width, picture.height), (MAX_EDGE * 2, 100));
        assert_eq!(picture.frames[0].buffer().width(), MAX_EDGE);
    }

    #[test]
    fn an_svg_is_drawn_sharp_at_its_shape() {
        let path = scratch("icon.svg");
        std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"><rect width="24" height="12" fill="red"/></svg>"#).unwrap();
        let picture = decode(&path, MAX_EDGE).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((picture.width, picture.height), (24, 12));
        let buffer = picture.frames[0].buffer();
        assert_eq!(buffer.dimensions(), (MIN_VECTOR_EDGE, MIN_VECTOR_EDGE / 2));
        assert_eq!(buffer.get_pixel(5, 5).0, [0, 0, 255, 255]);
    }

    #[test]
    fn an_animated_gif_keeps_every_frame() {
        use image::codecs::gif::GifEncoder;
        let path = scratch("moving.gif");
        let mut encoder = GifEncoder::new(File::create(&path).unwrap());
        let frames = (0..3).map(|shade| image::Frame::new(image::RgbaImage::from_pixel(8, 8, image::Rgba([shade * 80, 0, 0, 255]))));
        encoder.encode_frames(frames).unwrap();
        drop(encoder);
        let picture = decode(&path, MAX_EDGE).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(picture.frames.len(), 3);
        assert_eq!((picture.width, picture.height), (8, 8));
    }

    #[test]
    fn an_animation_with_a_huge_canvas_is_refused_before_it_is_decoded() {
        // A GIF header claiming a 60000 x 60000 canvas, then one empty frame.
        let path = scratch("huge.gif");
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&60_000u16.to_le_bytes());
        gif.extend_from_slice(&60_000u16.to_le_bytes());
        gif.extend_from_slice(&[0, 0, 0]);
        gif.extend_from_slice(&[0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 0x01, 0, 0x3b]);
        std::fs::write(&path, gif).unwrap();
        let refused = decode(&path, MAX_EDGE).err().map(|error| format!("{error:#}"));
        std::fs::remove_file(&path).unwrap();
        assert!(refused.is_some_and(|error| error.contains("too large") || error.contains("limit")), "a huge canvas is refused");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn svg_serif_uses_the_desktop_family() {
        if let Some(serif) = crate::system_fonts::family(c"serif") {
            assert_eq!(fonts().0.family_name(&resvg::usvg::fontdb::Family::Serif), serif.as_ref());
        }
    }

    #[test]
    fn svg_text_is_drawn_and_a_compressed_svg_is_bounded() {
        use std::io::Write as _;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60"><rect width="200" height="60" fill="white"/><text x="10" y="45" font-size="40" font-family="sans-serif" fill="black">Label</text></svg>"#;
        let path = scratch("label.svgz");
        let mut encoder = flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
        encoder.write_all(svg.as_bytes()).unwrap();
        encoder.finish().unwrap();
        let picture = decode(&path, MAX_EDGE).unwrap();
        std::fs::remove_file(&path).unwrap();
        let dark = picture.frames[0].buffer().pixels().filter(|pixel| pixel.0[0] < 100).count();
        assert!(dark > 100, "the label is drawn ({dark} dark pixels)");

        let bomb = scratch("bomb.svgz");
        let mut encoder = flate2::write::GzEncoder::new(File::create(&bomb).unwrap(), flate2::Compression::best());
        let spaces = vec![b' '; 1 << 20];
        for _ in 0..(MAX_SVG_BYTES >> 20) + 2 {
            encoder.write_all(&spaces).unwrap();
        }
        encoder.finish().unwrap();
        let refused = decode(&bomb, MAX_EDGE).err().map(|error| format!("{error:#}"));
        std::fs::remove_file(&bomb).unwrap();
        assert!(refused.is_some_and(|error| error.contains("too large")));

        // Twice compressed: the inner layer would unpack unbounded.
        let twice = scratch("twice.svgz");
        let mut inner = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        inner.write_all(svg.as_bytes()).unwrap();
        let mut outer = flate2::write::GzEncoder::new(File::create(&twice).unwrap(), flate2::Compression::default());
        outer.write_all(&inner.finish().unwrap()).unwrap();
        outer.finish().unwrap();
        let refused = decode(&twice, MAX_EDGE).err().map(|error| format!("{error:#}"));
        std::fs::remove_file(&twice).unwrap();
        assert!(refused.is_some_and(|error| error.contains("compressed twice")));
    }

    #[test]
    fn the_frosted_copy_is_small_and_keeps_the_shape() {
        let wide = image::RgbaImage::from_pixel(1920, 1080, image::Rgba([10, 20, 30, 255]));
        let small = ambient(&wide);
        assert_eq!(small.dimensions(), (48, 27));
        assert_eq!(small.get_pixel(20, 10).0, [10, 20, 30, 255]);
        assert_eq!(ambient(&image::RgbaImage::new(3, 2)).dimensions(), (3, 2));
    }

    #[test]
    fn other_files_are_refused() {
        let path = scratch("notes.png");
        std::fs::write(&path, "plain words").unwrap();
        assert!(decode(&path, MAX_EDGE).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
