use std::io::{BufRead, Read, Seek, SeekFrom};

use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageError, ImageFormat,
    ImageReader, Limits,
    codecs::{
        bmp::BmpDecoder,
        gif::GifDecoder,
        ico::IcoDecoder,
        jpeg::JpegDecoder,
        png::{CompressionType, FilterType as PngFilterType, PngDecoder, PngEncoder},
        qoi::QoiDecoder,
        tiff::TiffDecoder,
        webp::WebPDecoder,
    },
    error::{UnsupportedError, UnsupportedErrorKind},
};

pub const MAX_SOURCE_BYTES: u64 = 64 << 20;
const MAX_PIXELS: u64 = 32_000_000;

#[derive(Debug, PartialEq)]
pub enum RenderError {
    Invalid,
    Limit,
}

fn image_error(error: ImageError) -> RenderError {
    match error {
        ImageError::Limits(_) => RenderError::Limit,
        _ => RenderError::Invalid,
    }
}

fn unsupported_format(format: ImageFormat) -> ImageError {
    ImageError::Unsupported(UnsupportedError::from_format_and_kind(
        format.into(),
        UnsupportedErrorKind::Format(format.into()),
    ))
}

/// Type-erased `BufRead + Seek` so all 8 raster decoders monomorphize once
/// instead of once per concrete reader (`BufReader<File>`, `Cursor<&[u8]>`, `Cursor<Vec<u8>>`).
trait BufReadSeek: BufRead + Seek {}
impl<T: BufRead + Seek + ?Sized> BufReadSeek for T {}

struct DynReader<'a>(&'a mut dyn BufReadSeek);

impl Read for DynReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl BufRead for DynReader<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.0.fill_buf()
    }
    fn consume(&mut self, amt: usize) {
        self.0.consume(amt)
    }
}

impl Seek for DynReader<'_> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(pos)
    }
}

/// Opens a decoder only for the raster formats BoxBox advertises, so LTO can drop
/// unused codecs (`exr`, `hdr`, `pnm`, `tga`, `dds`, `ff`) that `gpui` enables on `image`.
fn open_supported_decoder<'a>(
    source: DynReader<'a>,
    limits: &Limits,
) -> Result<Box<dyn ImageDecoder + 'a>, ImageError> {
    let reader = ImageReader::new(source).with_guessed_format()?;
    let format = reader.format().ok_or_else(|| {
        ImageError::Unsupported(UnsupportedError::from_format_and_kind(
            image::error::ImageFormatHint::Unknown,
            UnsupportedErrorKind::Format(image::error::ImageFormatHint::Unknown),
        ))
    })?;
    let inner = reader.into_inner();
    let mut decoder: Box<dyn ImageDecoder + 'a> = match format {
        ImageFormat::Jpeg => Box::new(JpegDecoder::new(inner)?),
        ImageFormat::Png => Box::new(PngDecoder::with_limits(inner, limits.clone())?),
        ImageFormat::Gif => Box::new(GifDecoder::new(inner)?),
        ImageFormat::WebP => Box::new(WebPDecoder::new(inner)?),
        ImageFormat::Bmp => Box::new(BmpDecoder::new(inner)?),
        ImageFormat::Tiff => Box::new(TiffDecoder::new(inner)?),
        ImageFormat::Ico => Box::new(IcoDecoder::new(inner)?),
        ImageFormat::Qoi => Box::new(QoiDecoder::new(inner)?),
        other => return Err(unsupported_format(other)),
    };
    decoder.set_limits(limits.clone())?;
    Ok(decoder)
}

pub fn decode_supported<R: BufRead + Seek>(
    mut source: R,
    limits: Limits,
) -> Result<DynamicImage, ImageError> {
    decode_supported_dyn(DynReader(&mut source), limits)
}

fn decode_supported_dyn(
    source: DynReader<'_>,
    limits: Limits,
) -> Result<DynamicImage, ImageError> {
    let decoder = open_supported_decoder(source, &limits)?;
    decode_with_limits(decoder, limits)
}

pub fn decode_png<R: BufRead + Seek>(mut source: R, limits: Limits) -> Result<DynamicImage, ImageError> {
    decode_png_dyn(DynReader(&mut source), limits)
}

/// Decodes a raster image (including animated GIF and WebP) into BGRA frames using
/// the single `DynReader` monomorphization shared across `boxbox-thumbnail` and `gpui`.
pub fn decode_bgra_frames(bytes: &[u8]) -> Result<Vec<image::Frame>, ImageError> {
    use image::AnimationDecoder as _;
    let format = image::guess_format(bytes)?;
    let mut cursor = std::io::Cursor::new(bytes);
    let source = DynReader(&mut cursor);
    let mut frames = match format {
        ImageFormat::Gif => {
            let decoder = GifDecoder::new(source)?;
            decoder.into_frames().collect::<Result<Vec<_>, _>>()?
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(source)?;
            if decoder.has_animation() {
                let _ = decoder.set_background_color(image::Rgba([0, 0, 0, 0]));
                decoder.into_frames().collect::<Result<Vec<_>, _>>()?
            } else {
                vec![image::Frame::new(DynamicImage::from_decoder(decoder)?.into_rgba8())]
            }
        }
        _ => {
            let img = decode_supported_dyn(source, Limits::default())?;
            vec![image::Frame::new(img.into_rgba8())]
        }
    };
    for frame in &mut frames {
        for pixel in frame.buffer_mut().chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    Ok(frames)
}

fn decode_png_dyn(source: DynReader<'_>, limits: Limits) -> Result<DynamicImage, ImageError> {
    let decoder = PngDecoder::with_limits(source, limits.clone())?;
    decode_with_limits(decoder, limits)
}

fn decode_with_limits(
    mut decoder: impl ImageDecoder,
    mut limits: Limits,
) -> Result<DynamicImage, ImageError> {
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    DynamicImage::from_decoder(decoder)
}

pub fn dimensions_supported<R: BufRead + Seek>(mut source: R) -> Result<(u32, u32), ImageError> {
    dimensions_supported_dyn(DynReader(&mut source))
}

fn dimensions_supported_dyn(source: DynReader<'_>) -> Result<(u32, u32), ImageError> {
    let decoder = open_supported_decoder(source, &Limits::default())?;
    Ok(decoder.dimensions())
}

pub fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, ImageError> {
    let converted = match image.color() {
        image::ColorType::Rgb32F => Some(DynamicImage::ImageRgb16(image.to_rgb16())),
        image::ColorType::Rgba32F => Some(DynamicImage::ImageRgba16(image.to_rgba16())),
        _ => None,
    };
    let mut output = Vec::new();
    let encoder = PngEncoder::new_with_quality(
        &mut output,
        CompressionType::Fast,
        PngFilterType::Sub,
    );
    converted.as_ref().unwrap_or(image).write_with_encoder(encoder)?;
    Ok(output)
}

const FP_SHIFT: i32 = 14;
const FP_ONE: f64 = (1 << FP_SHIFT) as f64;

fn catmull_rom(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

struct FilterTable {
    spans: Vec<(usize, usize, usize)>,
    weights: Vec<i32>,
}

fn build_filter(src_len: usize, dst_len: usize) -> FilterTable {
    let ratio = src_len as f64 / dst_len as f64;
    let filter_scale = ratio.max(1.0);
    let inv_scale = 1.0 / filter_scale;
    let radius = 2.0 * filter_scale;
    let mut spans = Vec::with_capacity(dst_len);
    let mut weights = Vec::with_capacity(dst_len * ((radius * 2.0).ceil() as usize + 2));
    let mut scratch = Vec::new();

    for out_idx in 0..dst_len {
        let center = (out_idx as f64 + 0.5) * ratio - 0.5;
        let left = ((center - radius).floor() as isize).max(0) as usize;
        let right = ((center + radius).ceil() as isize).min(src_len as isize - 1).max(0) as usize;
        scratch.clear();
        let mut sum = 0.0;
        for src_idx in left..=right {
            let w = catmull_rom((src_idx as f64 - center) * inv_scale);
            scratch.push(w);
            sum += w;
        }
        let offset = weights.len();
        if sum == 0.0 {
            let nearest = (center.round() as isize).clamp(0, src_len as isize - 1) as usize;
            weights.push(1 << FP_SHIFT);
            spans.push((nearest, offset, 1));
            continue;
        }
        let norm = FP_ONE / sum;
        let mut fp_sum = 0i32;
        let mut best_i = 0usize;
        let mut best_abs = -1i32;
        for (i, &w) in scratch.iter().enumerate() {
            let q = (w * norm).round() as i32;
            fp_sum += q;
            if q.abs() > best_abs {
                best_abs = q.abs();
                best_i = i;
            }
            weights.push(q);
        }
        weights[offset + best_i] += (1 << FP_SHIFT) - fp_sum;
        spans.push((left, offset, scratch.len()));
    }
    FilterTable { spans, weights }
}

/// Resizes an RGBA8 buffer using separable Catmull-Rom filtering.
pub fn resize_rgba(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let (sw, sh, dw, dh) = (src_w as usize, src_h as usize, dst_w as usize, dst_h as usize);
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return Vec::new();
    }
    if sw == dw && sh == dh {
        return src[..sw * sh * 4].to_vec();
    }

    // Horizontal pass: sw x sh -> dw x sh
    let horiz = if sw == dw {
        None
    } else {
        let table = build_filter(sw, dw);
        let mut tmp = vec![0u8; dw * sh * 4];
        let src_stride = sw * 4;
        let tmp_stride = dw * 4;
        for y in 0..sh {
            let src_row = &src[y * src_stride..(y + 1) * src_stride];
            let dst_row = &mut tmp[y * tmp_stride..(y + 1) * tmp_stride];
            for (x, &(start, offset, len)) in table.spans.iter().enumerate() {
                let half = 1 << (FP_SHIFT - 1);
                let (mut r, mut g, mut b, mut a) = (half, half, half, half);
                let taps = &table.weights[offset..offset + len];
                let mut p = start * 4;
                for &w in taps {
                    r += i32::from(src_row[p]) * w;
                    g += i32::from(src_row[p + 1]) * w;
                    b += i32::from(src_row[p + 2]) * w;
                    a += i32::from(src_row[p + 3]) * w;
                    p += 4;
                }
                let out = x * 4;
                dst_row[out] = (r >> FP_SHIFT).clamp(0, 255) as u8;
                dst_row[out + 1] = (g >> FP_SHIFT).clamp(0, 255) as u8;
                dst_row[out + 2] = (b >> FP_SHIFT).clamp(0, 255) as u8;
                dst_row[out + 3] = (a >> FP_SHIFT).clamp(0, 255) as u8;
            }
        }
        Some(tmp)
    };

    if sh == dh {
        return horiz.unwrap_or_else(|| src[..sw * sh * 4].to_vec());
    }

    // Vertical pass: dw x sh -> dw x dh (contiguous row accumulation auto-vectorizes cleanly)
    let mid = horiz.as_deref().unwrap_or(src);
    let vtable = build_filter(sh, dh);
    let row_bytes = dw * 4;
    let mut dst = vec![0u8; row_bytes * dh];
    let mut row_acc = vec![0i32; row_bytes];

    for (y, &(start, offset, len)) in vtable.spans.iter().enumerate() {
        row_acc.fill(1 << (FP_SHIFT - 1));
        for (dy, &w) in vtable.weights[offset..offset + len].iter().enumerate() {
            let src_row = &mid[(start + dy) * row_bytes..(start + dy + 1) * row_bytes];
            for (acc, &byte) in row_acc.iter_mut().zip(src_row.iter()) {
                *acc += i32::from(byte) * w;
            }
        }
        let dst_row = &mut dst[y * row_bytes..(y + 1) * row_bytes];
        for (out, &acc) in dst_row.iter_mut().zip(row_acc.iter()) {
            *out = (acc >> FP_SHIFT).clamp(0, 255) as u8;
        }
    }
    dst
}

pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width <= max_width && height <= max_height {
        (width, height)
    } else if u64::from(width) * u64::from(max_height) > u64::from(height) * u64::from(max_width) {
        (max_width, (height * max_width / width).max(1))
    } else {
        ((width * max_height / height).max(1), max_height)
    }
}

fn resized_rgb(
    source: DynReader<'_>,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, u32, u32), RenderError> {
    if !(16..=512).contains(&width) || !(16..=512).contains(&height) {
        return Err(RenderError::Invalid);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 << 20);
    let decoder = open_supported_decoder(source, &limits).map_err(image_error)?;
    let (source_width, source_height) = decoder.dimensions();
    if source_width == 0
        || source_height == 0
        || u64::from(source_width) * u64::from(source_height) > MAX_PIXELS
    {
        return Err(RenderError::Limit);
    }
    let decoded = decode_with_limits(decoder, limits).map_err(image_error)?;
    let (target_width, target_height) = fit(source_width, source_height, width, height);
    let has_alpha = decoded.color().has_alpha();
    let source = decoded.into_rgba8();
    let resized = resize_rgba(source.as_raw(), source_width, source_height, target_width, target_height);
    let mut rgb = Vec::with_capacity((target_width * target_height * 3) as usize);
    if has_alpha {
        // Match the existing JPEG thumbnail's black matte for transparency.
        for pixel in resized.chunks_exact(4) {
            let alpha = u16::from(pixel[3]);
            rgb.push(((u16::from(pixel[0]) * alpha + 127) / 255) as u8);
            rgb.push(((u16::from(pixel[1]) * alpha + 127) / 255) as u8);
            rgb.push(((u16::from(pixel[2]) * alpha + 127) / 255) as u8);
        }
    } else {
        for pixel in resized.chunks_exact(4) {
            rgb.extend_from_slice(&pixel[..3]);
        }
    }
    Ok((rgb, target_width, target_height))
}

pub fn render_png<R: BufRead + Seek>(
    mut source: R,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    render_png_dyn(DynReader(&mut source), width, height)
}

fn render_png_dyn(
    source: DynReader<'_>,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    let (rgb, width, height) = resized_rgb(source, width, height)?;
    let mut output = Vec::new();
    PngEncoder::new_with_quality(&mut output, CompressionType::Fast, PngFilterType::Sub)
        .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
        .map_err(image_error)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    #[test]
    fn alpha_is_matted_and_images_are_aspect_fitted() {
        let mut input = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(640, 400, Rgba([255, 0, 0, 128])))
            .write_to(&mut input, ImageFormat::Png)
            .unwrap();
        input.set_position(0);
        let result = render_png(input, 224, 144).unwrap();
        let decoded = image::load_from_memory(&result).unwrap().into_rgb8();
        assert_eq!(decoded.dimensions(), (224, 140));
        let pixel = decoded.get_pixel(100, 50);
        assert!((120..=136).contains(&pixel[0]));
        assert!(pixel[1] < 8 && pixel[2] < 8);
    }

    #[test]
    fn rejects_invalid_sources_and_sizes() {
        assert_eq!(
            render_png(Cursor::new(b"not an image"), 224, 144),
            Err(RenderError::Invalid)
        );
        assert_eq!(
            render_png(Cursor::new(b"not an image"), 0, 144),
            Err(RenderError::Invalid)
        );
        assert_eq!(fit(3000, 2000, 224, 144), (216, 144));
        assert_eq!(fit(2000, 3000, 224, 144), (96, 144));
        assert_eq!(fit(32, 16, 224, 144), (32, 16));
    }

    #[test]
    fn supports_every_advertised_raster_decoder() {
        for format in [
            ImageFormat::Jpeg,
            ImageFormat::Png,
            ImageFormat::Gif,
            ImageFormat::WebP,
            ImageFormat::Bmp,
            ImageFormat::Tiff,
            ImageFormat::Ico,
            ImageFormat::Qoi,
        ] {
            let mut input = Cursor::new(Vec::new());
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 32, Rgba([20, 40, 80, 255])))
                .write_to(&mut input, format)
                .unwrap();
            input.set_position(0);
            let bytes =
                render_png(input, 32, 32).unwrap_or_else(|error| panic!("{format:?}: {error:?}"));
            assert_eq!(
                image::load_from_memory(&bytes)
                    .unwrap()
                    .into_rgb8()
                    .dimensions(),
                (32, 16),
                "{format:?}"
            );
        }
    }

    #[test]
    fn rejects_oversized_headers_before_decoding_pixels() {
        for (width, height) in [(8193_u32, 1_u32), (8000, 5000)] {
            let mut encoded = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(1, 1)
                .write_to(&mut encoded, ImageFormat::Png)
                .unwrap();
            let mut bytes = encoded.into_inner();
            bytes[16..20].copy_from_slice(&width.to_be_bytes());
            bytes[20..24].copy_from_slice(&height.to_be_bytes());
            let mut crc = u32::MAX;
            for byte in &bytes[12..29] {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb88320 & (0_u32.wrapping_sub(crc & 1)));
                }
            }
            bytes[29..33].copy_from_slice(&(!crc).to_be_bytes());
            assert_eq!(
                render_png(Cursor::new(bytes), 224, 144),
                Err(RenderError::Limit)
            );
        }
    }
}
