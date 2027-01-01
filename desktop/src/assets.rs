//! Lucide icons extracted from the frontend's lucide-svelte by `scripts/extract-icons.ts`;
//! `build.rs` embeds every file in `assets/icons`. The BoxBox logo is the web app's own file.

use std::borrow::Cow;
use std::io::Read as _;
use std::sync::OnceLock;

use anyhow::Result;
use flate2::read::DeflateDecoder;
use gpui::{AssetSource, SharedString};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

static ICONS_COMPRESSED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icons.deflate"));

fn icon_blob() -> &'static [u8] {
    static BLOB: OnceLock<Box<[u8]>> = OnceLock::new();
    BLOB.get_or_init(|| {
        let mut out = Vec::with_capacity(64 * 1024);
        DeflateDecoder::new(ICONS_COMPRESSED).read_to_end(&mut out).expect("decompress icons");
        out.into_boxed_slice()
    })
}

/// Decompresses the embedded icon atlas ahead of the first frame.
#[cfg(target_os = "linux")]
pub(crate) fn warm_icons() {
    let _ = icon_blob();
}

/// Full colour, so it is rasterized (`file_icons::svg_image`) and drawn with `img`.
pub const LOGO: &[u8] = include_bytes!("../../frontend/static/logo-boxbox-3d.svg");

/// Filled silhouettes of the folder and file outlines, used behind cascaded
/// vector glyphs inside folder tile previews so overlapping strokes stay crisp.
const FOLDER_FILL_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#000"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/></svg>"##;
const FILE_FILL_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#000"><path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/></svg>"##;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let embedded: Option<&[u8]> = match path {
            "share-plane.png" => Some(include_bytes!("../assets/share-plane.png")),
            "about-cover.png" => Some(include_bytes!("../assets/about-cover.png")),
            "logos/boxbox.png" => Some(include_bytes!("../packaging/icons/64.png")),
            "logos/google-drive.png" => Some(include_bytes!("../assets/logos/google-drive.png")),
            "logos/amazon-s3.png" => Some(include_bytes!("../assets/logos/amazon-s3.png")),
            "icons/folder-fill.svg" => Some(FOLDER_FILL_SVG),
            "icons/file-fill.svg" => Some(FILE_FILL_SVG),
            _ => None,
        };
        if let Some(bytes) = embedded {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if path.starts_with("emblems/") {
            return Ok(crate::emblems::svg(path).map(Cow::Owned));
        }
        Ok(ICONS
            .binary_search_by_key(&path, |(name, _, _)| *name)
            .ok()
            .map(|index| {
                let (_, start, end) = ICONS[index];
                Cow::Borrowed(&icon_blob()[start..end])
            }))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _, _)| name.starts_with(path))
            .map(|(name, _, _)| SharedString::from(*name))
            .collect())
    }
}

