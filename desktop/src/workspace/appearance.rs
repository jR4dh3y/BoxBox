use std::{io::{Cursor, Read}, path::{Path, PathBuf}, sync::Arc};

use anyhow::{bail, Context as _, Result};
use gpui::{div, img, prelude::*, px, Context, ObjectFit, RenderImage, Rgba, Window, WindowBackgroundAppearance};
use image::{GenericImageView, Limits, RgbaImage};
use sha2::{Digest, Sha256};

use crate::{settings_state::WallpaperFit, theme::*};
use super::Workspace;

#[derive(Default)]
pub(crate) enum WallpaperState {
    #[default]
    Empty,
    Loading,
    Ready { image: Arc<RenderImage>, frosted: Arc<RenderImage>, tile: Arc<RenderImage>, frosted_tile: Arc<RenderImage>, dimensions: (u32, u32), tile_dimensions: (u32, u32), tint: u32, accent: Option<u32> },
    Failed(String),
}

/// What a wallpaper needs besides its pictures, kept in the cache beside them.
#[derive(serde::Serialize, serde::Deserialize)]
struct Prepared {
    dimensions: (u32, u32),
    tile_dimensions: (u32, u32),
    tint: u32,
    accent: Option<u32>,
}

const PICTURES: [&str; 4] = ["image", "frosted", "tile", "frosted_tile"];

/// Where a wallpaper's prepared pictures are kept. A stored wallpaper is named by
/// its content's hash, so the name is the key; any other file is keyed by its
/// path, size and time.
fn cache_dir(path: &Path) -> Option<PathBuf> {
    let base = crate::persist::cache_dir();
    let name = path.file_stem()?.to_string_lossy();
    let key = match name.strip_prefix("wallpaper-") {
        Some(digest) if digest.len() == 64 => digest.to_string(),
        _ => {
            let metadata = std::fs::metadata(path).ok()?;
            let stamp = format!("{}|{}|{:?}", path.display(), metadata.len(), metadata.modified().ok());
            hex::encode(Sha256::digest(stamp.as_bytes()))
        }
    };
    Some(base.join("wallpapers").join(key))
}

fn rgba_to_render_image(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

fn decode_render_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let pixels = boxbox_thumbnail::decode_png(Cursor::new(bytes), Limits::default()).ok()?.into_rgba8();
    Some(rgba_to_render_image(pixels))
}

/// The prepared wallpaper from the cache: a few file reads, fast enough to do
/// before the first frame. `None` when it was never prepared.
pub(super) fn read_cached(path: &Path) -> Option<WallpaperState> {
    let dir = cache_dir(path)?;
    let prepared: Prepared = serde_json::from_slice(&std::fs::read(dir.join("prepared.json")).ok()?).ok()?;
    let decoded: Vec<Option<Arc<RenderImage>>> = std::thread::scope(|scope| {
        let workers: Vec<_> = PICTURES
            .iter()
            .map(|name| {
                let file = dir.join(format!("{name}.png"));
                scope.spawn(move || std::fs::read(&file).ok().and_then(|bytes| decode_render_image(&bytes)))
            })
            .collect();
        workers.into_iter().map(|worker| worker.join().ok().flatten()).collect()
    });
    let mut iter = decoded.into_iter();
    let (image, frosted, tile, frosted_tile) = (iter.next()??, iter.next()??, iter.next()??, iter.next()??);
    let Prepared { dimensions, tile_dimensions, tint, accent } = prepared;
    Some(WallpaperState::Ready { image, frosted, tile, frosted_tile, dimensions, tile_dimensions, tint, accent })
}

/// The cached wallpaper, or one decoded, blurred and cached now. Runs off the UI thread.
fn load_wallpaper(path: &Path) -> Result<WallpaperState> {
    if let Some(cached) = read_cached(path) {
        return Ok(cached);
    }
    let (prepared, images) = prepare_wallpaper(&read_wallpaper(path)?)?;
    if let Some(dir) = cache_dir(path) {
        // A cache that cannot be written only costs the next launch this work again.
        let written = (|| -> Result<()> {
            std::fs::create_dir_all(&dir)?;
            for (name, picture) in PICTURES.iter().zip(&images) {
                let bytes = boxbox_thumbnail::encode_png(&image::DynamicImage::ImageRgba8(picture.clone()))?;
                crate::persist::atomic_write(&dir.join(format!("{name}.png")), &bytes)?;
            }
            crate::persist::atomic_write(&dir.join("prepared.json"), &serde_json::to_vec(&prepared)?)?;
            Ok(())
        })();
        if let Err(error) = written {
            log::warn!("Could not cache the wallpaper: {error}");
        }
    }
    let [image, frosted, tile, frosted_tile] = images.map(rgba_to_render_image);
    let Prepared { dimensions, tile_dimensions, tint, accent } = prepared;
    Ok(WallpaperState::Ready { image, frosted, tile, frosted_tile, dimensions, tile_dimensions, tint, accent })
}

fn read_wallpaper(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(32 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 32 * 1024 * 1024 { bail!("Wallpaper must be smaller than 32 MB."); }
    Ok(bytes)
}

fn resize_fit(src: &RgbaImage, max_w: u32, max_h: u32) -> RgbaImage {
    let (w, h) = boxbox_thumbnail::fit(src.width(), src.height(), max_w, max_h);
    let raw = boxbox_thumbnail::resize_rgba(src.as_raw(), src.width(), src.height(), w, h);
    RgbaImage::from_raw(w, h, raw).expect("resize_rgba size matches dimensions")
}

/// 3-pass separable sliding-window box blur approximating a Gaussian of `sigma` in O(1) per pixel.
fn fast_blur_rgba(src: &RgbaImage, sigma: f32) -> RgbaImage {
    let (w, h) = (src.width() as usize, src.height() as usize);
    if w == 0 || h == 0 || sigma <= 0.0 {
        return src.clone();
    }
    let n = 3.0_f32;
    let w_ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = w_ideal.floor() as usize;
    if wl.is_multiple_of(2) {
        wl = wl.saturating_sub(1);
    }
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round().clamp(0.0, n) as usize;
    let radii = [
        ((if 0 < m { wl } else { wu }).saturating_sub(1)) / 2,
        ((if 1 < m { wl } else { wu }).saturating_sub(1)) / 2,
        ((if 2 < m { wl } else { wu }).saturating_sub(1)) / 2,
    ];

    let mut cur = src.as_raw().to_vec();
    let mut tmp = vec![0u8; cur.len()];

    for r in radii {
        if r == 0 {
            continue;
        }
        let diam = (2 * r + 1) as u32;
        let half = diam / 2;
        // Horizontal pass: cur -> tmp
        for y in 0..h {
            let row_off = y * w * 4;
            let row = &cur[row_off..row_off + w * 4];
            let out = &mut tmp[row_off..row_off + w * 4];
            let first = [u32::from(row[0]), u32::from(row[1]), u32::from(row[2]), u32::from(row[3])];
            let mut sum = [
                first[0] * (r as u32 + 1),
                first[1] * (r as u32 + 1),
                first[2] * (r as u32 + 1),
                first[3] * (r as u32 + 1),
            ];
            for dx in 1..=r {
                let idx = dx.min(w - 1) * 4;
                for c in 0..4 {
                    sum[c] += u32::from(row[idx + c]);
                }
            }
            for x in 0..w {
                let dst = x * 4;
                for c in 0..4 {
                    out[dst + c] = ((sum[c] + half) / diam) as u8;
                }
                let rem = x.saturating_sub(r) * 4;
                let add = (x + r + 1).min(w - 1) * 4;
                for c in 0..4 {
                    sum[c] = sum[c] + u32::from(row[add + c]) - u32::from(row[rem + c]);
                }
            }
        }
        // Vertical pass: tmp -> cur (row-major sum buffer for cache locality)
        let row_bytes = w * 4;
        let mut col_sum = vec![0u32; row_bytes];
        let first_row = &tmp[..row_bytes];
        for (s, &b) in col_sum.iter_mut().zip(first_row) {
            *s = u32::from(b) * (r as u32 + 1);
        }
        for dy in 1..=r {
            let row = &tmp[dy.min(h - 1) * row_bytes..(dy.min(h - 1) + 1) * row_bytes];
            for (s, &b) in col_sum.iter_mut().zip(row) {
                *s += u32::from(b);
            }
        }
        for y in 0..h {
            let out = &mut cur[y * row_bytes..(y + 1) * row_bytes];
            for (dst, &s) in out.iter_mut().zip(&col_sum) {
                *dst = ((s + half) / diam) as u8;
            }
            let rem_y = y.saturating_sub(r);
            let add_y = (y + r + 1).min(h - 1);
            let rem_row = &tmp[rem_y * row_bytes..(rem_y + 1) * row_bytes];
            let add_row = &tmp[add_y * row_bytes..(add_y + 1) * row_bytes];
            for ((s, &a), &rm) in col_sum.iter_mut().zip(add_row).zip(rem_row) {
                *s = *s + u32::from(a) - u32::from(rm);
            }
        }
    }

    RgbaImage::from_raw(src.width(), src.height(), cur).expect("blur size matches dimensions")
}

/// Decodes the wallpaper and makes its pictures: the image (at most 4096px),
/// a blurred copy, a tile, and a blurred tile, with the same crop for both variants.
fn prepare_wallpaper(bytes: &[u8]) -> Result<(Prepared, [RgbaImage; 4])> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(160 * 1024 * 1024);
    let decoded = boxbox_thumbnail::decode_supported(Cursor::new(bytes), limits).context("Choose a supported image file")?;
    let accent = super::palette::wallpaper_accent(&decoded);
    let tint = accent.unwrap_or(0x4a9eff);
    let dimensions = decoded.dimensions();
    // Expand tiny tiles before rendering, so a 1px image cannot create millions of elements.
    let tile_dimensions = (dimensions.0.max(64), dimensions.1.max(64));
    let mut tile = RgbaImage::new(tile_dimensions.0, tile_dimensions.1);
    let rgba = decoded.into_rgba8();
    for (x, y, pixel) in tile.enumerate_pixels_mut() {
        *pixel = *rgba.get_pixel(x % dimensions.0, y % dimensions.1);
    }
    let softened = fast_blur_rgba(&resize_fit(&rgba, 1280, 1280), 24.);
    // Blur a repeated border as well, so the tile's opposite edges remain continuous.
    let padding = 72u32;
    let bordered = RgbaImage::from_fn(tile.width() + padding * 2, tile.height() + padding * 2, |x, y| {
        *tile.get_pixel((x + tile.width() - padding % tile.width()) % tile.width(), (y + tile.height() - padding % tile.height()) % tile.height())
    });
    let blurred_bordered = fast_blur_rgba(&bordered, 24.);
    let mut frosted_tile = RgbaImage::new(tile.width(), tile.height());
    let stride = (bordered.width() * 4) as usize;
    let row_bytes = (tile.width() * 4) as usize;
    let src_raw = blurred_bordered.as_raw();
    let dst_raw: &mut [u8] = frosted_tile.as_mut();
    let x_off = (padding * 4) as usize;
    for y in 0..tile.height() as usize {
        let src_start = (y + padding as usize) * stride + x_off;
        dst_raw[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(&src_raw[src_start..src_start + row_bytes]);
    }
    let image = if dimensions.0.max(dimensions.1) > 4096 {
        resize_fit(&rgba, 4096, 4096)
    } else {
        rgba
    };
    Ok((Prepared { dimensions, tile_dimensions, tint, accent }, [image, softened, tile, frosted_tile]))
}

impl Workspace {
    pub(super) fn set_wallpaper(&mut self, next: WallpaperState, cx: &mut Context<Self>) {
        if let WallpaperState::Ready { image, frosted, tile, frosted_tile, .. } =
            std::mem::replace(&mut self.wallpaper, next)
        {
            for picture in [image, frosted, tile, frosted_tile] {
                cx.drop_image(picture, None);
            }
        }
    }

    pub(crate) fn install_wallpaper(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.wallpaper_generation = self.wallpaper_generation.wrapping_add(1);
        self.wallpaper_choice = self.wallpaper_choice.wrapping_add(1);
        let (generation, choice) = (self.wallpaper_generation, self.wallpaper_choice);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                let bytes = read_wallpaper(&path)?;
                // Refuse an unreadable image before keeping a copy of it.
                boxbox_thumbnail::decode_supported(Cursor::new(&bytes), Limits::default()).context("Choose a supported image file")?;
                let digest = hex::encode(Sha256::digest(&bytes));
                let stored = crate::settings_state::store_wallpaper(&bytes, &digest).map_err(anyhow::Error::msg)?;
                let image = load_wallpaper(&stored)?;
                Ok::<_, anyhow::Error>((stored, image))
            }).await;
            let _ = this.update(cx, |this, cx| {
                if this.wallpaper_generation != generation || this.wallpaper_choice != choice { return; }
                match result {
                    Ok((path, image)) => {
                        this.desktop_settings.wallpaper = Some(path);
                        // A chosen wallpaper is meant to be seen.
                        this.desktop_settings.transparent = false;
                        this.set_wallpaper(image, cx);
                        this.save_desktop_settings(cx);
                    }
                    Err(error) => { this.settings_panel.error = Some(format!("Could not use wallpaper: {error:#}")); cx.notify(); }
                }
            });
        }).detach();
    }

    pub(crate) fn reload_wallpaper(&mut self, cx: &mut Context<Self>) {
        log::debug!("Reloading wallpaper, configured={}, settings_error={}", self.desktop_settings.wallpaper.is_some(), self.desktop_settings.load_error.is_some());
        self.wallpaper_generation = self.wallpaper_generation.wrapping_add(1);
        let generation = self.wallpaper_generation;
        let Some(path) = self.desktop_settings.wallpaper.clone() else {
            self.set_wallpaper(WallpaperState::Empty, cx);
            cx.notify();
            return;
        };
        // A wallpaper prepared before shows in the first frame.
        if let Some(cached) = read_cached(&path) {
            self.set_wallpaper(cached, cx);
            cx.notify();
            return;
        }
        self.set_wallpaper(WallpaperState::Loading, cx);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { load_wallpaper(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.wallpaper_generation != generation { return; }
                let next = result.unwrap_or_else(|error| {
                    log::warn!("Could not load wallpaper: {error:#}");
                    WallpaperState::Failed(format!("Could not load wallpaper: {error:#}"))
                });
                this.set_wallpaper(next, cx);
                log::debug!("Wallpaper ready={}", this.has_wallpaper());
                cx.notify();
            });
        }).detach();
    }

    /// Wallpapers are decoded directly into `RenderImage`s, so nothing extra needs warming.
    pub(crate) fn warm_wallpaper(&self, _window: &mut Window, _cx: &mut Context<Self>) {}

    pub(crate) fn accent_hex(&self) -> u32 {
        if self.desktop_settings.accent_from_wallpaper && !self.transparent() {
            if let WallpaperState::Ready { accent: Some(accent), .. } = self.wallpaper { return accent; }
        }
        self.desktop_settings.custom_accent.unwrap_or_else(|| self.desktop_settings.accent.hex())
    }

    pub(crate) fn selection_color(&self) -> Rgba {
        c(mix(self.accent_hex(), 0x15171c, 0.30))
    }

    pub(crate) fn has_wallpaper(&self) -> bool { matches!(self.wallpaper, WallpaperState::Ready { .. }) }

    /// The window shows what is behind it instead of a wallpaper: the compositor's
    /// blur of the desktop, when it blurs.
    pub(crate) fn transparent(&self) -> bool {
        self.desktop_settings.transparent
    }

    /// Whether the panels are translucent over something: a wallpaper or the desktop.
    fn see_through(&self) -> bool {
        self.transparent() || self.has_wallpaper()
    }

    /// The window's own fill, under the panels.
    pub(crate) fn window_background(&self) -> Rgba {
        if self.transparent() { alpha(0, 0.) } else { c(SURFACE_PRIMARY) }
    }

    /// Tells the window to draw see-through or opaque, when that changed.
    pub(crate) fn apply_window_background(&mut self, window: &mut Window) {
        let transparent = self.transparent();
        if self.window_transparent != Some(transparent) {
            self.window_transparent = Some(transparent);
            // Blurred asks for KDE's blur protocol where there is one; Hyprland and niri
            // blur transparent windows by their own rules.
            window.set_background_appearance(if transparent { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque });
        }
    }

    pub(crate) fn shell_background(&self) -> Rgba {
        if self.transparent() {
            return alpha(0x121418, 0.68);
        }
        if let WallpaperState::Ready { tint, .. } = self.wallpaper {
            if self.preferences.wallpaper_tint { return alpha(mix(tint, 0x121418, 0.18), 0.8); }
            alpha(0x121418, 0.68)
        } else { c(SURFACE_PRIMARY) }
    }

    pub(crate) fn chrome_background(&self) -> Rgba {
        if self.see_through() { alpha(0x121418, 0.3) } else { c(SURFACE_SECONDARY) }
    }

    pub(crate) fn file_background(&self) -> Rgba {
        if self.see_through() { alpha(0, 0.) } else { c(SURFACE_PRIMARY) }
    }

    pub(crate) fn render_wallpaper(&self, window: &Window) -> impl IntoElement {
        let mut layer = div().absolute().inset_0().size_full().overflow_hidden();
        if self.transparent() {
            return layer;
        }
        if let WallpaperState::Ready { image, frosted, tile, frosted_tile, dimensions, tile_dimensions, .. } = &self.wallpaper {
            let fit = match self.desktop_settings.wallpaper_fit {
                WallpaperFit::Fit => ObjectFit::Contain,
                WallpaperFit::Fill => ObjectFit::Cover,
                WallpaperFit::Stretch => ObjectFit::Fill,
                WallpaperFit::Center | WallpaperFit::Tile => ObjectFit::None,
            };
            let source = if self.preferences.frosted_glass { frosted.clone() } else { image.clone() };
            if self.desktop_settings.wallpaper_fit == WallpaperFit::Tile {
                let tile = if self.preferences.frosted_glass { frosted_tile } else { tile };
                let (width, height) = (tile_dimensions.0 as f32, tile_dimensions.1 as f32);
                let viewport = window.viewport_size();
                for y in 0..(f32::from(viewport.height) / height).ceil() as u32 {
                    for x in 0..(f32::from(viewport.width) / width).ceil() as u32 {
                        layer = layer.child(img(tile.clone()).absolute().left(px(x as f32 * width)).top(px(y as f32 * height)).w(px(width)).h(px(height)));
                    }
                }
                return layer.child(div().absolute().inset_0().bg(alpha(0x080a0e, 0.1)));
            }
            if self.desktop_settings.wallpaper_fit == WallpaperFit::Center {
                return layer.flex().items_center().justify_center()
                    .child(img(source).flex_none().w(px(dimensions.0 as f32)).h(px(dimensions.1 as f32)).object_fit(ObjectFit::Fill))
                    .child(div().absolute().inset_0().bg(alpha(0x080a0e, 0.1)));
            }
            layer = layer.child(img(source)
                .size_full().object_fit(fit))
                .child(div().absolute().size_full().bg(alpha(0x080a0e, 0.1)));
        }
        layer
    }
}

pub(crate) fn mix(color: u32, base: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let foreground = ((color >> shift) & 255u32) as f32;
        let background = ((base >> shift) & 255u32) as f32;
        (foreground * amount + background * (1. - amount)).round() as u32
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

impl Workspace {
    /// Publishes whether things move, for components that read it while drawing.
    pub(crate) fn apply_motion(&mut self, cx: &mut Context<Self>) {
        let enabled = self.preferences.animations && self.desktop_motion != Some(false);
        cx.set_global(crate::components::motion::Motion { enabled });
        cx.notify();
    }

    /// Reads the desktop's animation setting once, off the UI thread.
    pub(crate) fn follow_desktop_motion(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let desktop = cx.background_executor().spawn(async { crate::components::motion::desktop_enabled() }).await;
            this.update(cx, |this, cx| {
                this.desktop_motion = desktop;
                this.apply_motion(cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prepared_wallpaper_comes_back_from_the_cache() {
        let root = std::env::temp_dir().join(format!("boxbox-wallpaper-{}", std::process::id()));
        let _config = super::super::parity_test::TestConfig::new(root.join("config"));
        std::fs::create_dir_all(&root).unwrap();
        let picture = root.join("wallpaper-".to_string() + &"a".repeat(64) + ".image");
        image::RgbImage::from_fn(80, 60, |x, _| image::Rgb([x as u8 * 3, 40, 200])).save_with_format(&picture, image::ImageFormat::Png).unwrap();
        assert!(read_cached(&picture).is_none());
        assert!(matches!(load_wallpaper(&picture).unwrap(), WallpaperState::Ready { dimensions: (80, 60), .. }));
        assert!(matches!(read_cached(&picture), Some(WallpaperState::Ready { dimensions: (80, 60), tile_dimensions: (80, 64), .. })));
        std::fs::remove_dir_all(root).unwrap();
    }
}
