//! Square crops of thumbnails for Quick Look's strip, so every tile is the
//! same rounded square, filled edge to edge, as a photo strip shows them. A
//! cropped image keeps the rounded corners GPUI draws; a cover-fitted one
//! would spill past them.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui::{ImageId, RenderImage};

/// More than a wide strip shows, so sliding along it crops each tile once.
const CAPACITY: usize = 96;

#[derive(Default)]
pub(crate) struct StripTiles {
    crops: HashMap<ImageId, Arc<RenderImage>>,
    order: VecDeque<ImageId>,
}

impl StripTiles {
    /// The centre square of `thumbnail`, cropped once. Returns it and any crop it
    /// evicted, which the caller must release with `gpu_images::release`.
    pub(crate) fn square(&mut self, thumbnail: &Arc<RenderImage>) -> (Option<Arc<RenderImage>>, Option<Arc<RenderImage>>) {
        if let Some(crop) = self.crops.get(&thumbnail.id) {
            return (Some(crop.clone()), None);
        }
        let Some(crop) = crop_square(thumbnail) else { return (None, None) };
        let evicted = if self.order.len() >= CAPACITY { self.order.pop_front().and_then(|old| self.crops.remove(&old)) } else { None };
        self.order.push_back(thumbnail.id);
        self.crops.insert(thumbnail.id, crop.clone());
        (Some(crop), evicted)
    }

    /// Forgets every crop. Returns them to release from the GPU.
    #[must_use]
    pub(crate) fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        self.order.clear();
        self.crops.drain().map(|(_, crop)| crop).collect()
    }
}

fn crop_square(thumbnail: &RenderImage) -> Option<Arc<RenderImage>> {
    let size = thumbnail.size(0);
    let (width, height) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
    let bytes = thumbnail.as_bytes(0)?;
    let edge = width.min(height);
    if edge == 0 || bytes.len() < (width * height * 4) as usize {
        return None;
    }
    let (left, top) = ((width - edge) / 2, (height - edge) / 2);
    let mut square = Vec::with_capacity((edge * edge * 4) as usize);
    for row in top..top + edge {
        let start = ((row * width + left) * 4) as usize;
        square.extend_from_slice(&bytes[start..start + (edge * 4) as usize]);
    }
    let square = image::RgbaImage::from_raw(edge, edge, square)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(square)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32) -> Arc<RenderImage> {
        let mut pixels = image::RgbaImage::new(width, height);
        // A marker at the centre, which the crop keeps there.
        pixels.put_pixel(width / 2, height / 2, image::Rgba([1, 2, 3, 255]));
        Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
    }

    #[test]
    fn a_wide_thumbnail_is_cut_to_its_centre_square_once() {
        let mut tiles = StripTiles::default();
        let wide = image(200, 100);
        let (Some(crop), None) = tiles.square(&wide) else { panic!("a crop") };
        assert_eq!((crop.size(0).width.0, crop.size(0).height.0), (100, 100));
        let bytes = crop.as_bytes(0).unwrap();
        let centre = ((50 * 100 + 50) * 4) as usize;
        assert_eq!(&bytes[centre..centre + 4], &[1, 2, 3, 255]);
        let (Some(again), None) = tiles.square(&wide) else { panic!("the same crop") };
        assert!(Arc::ptr_eq(&crop, &again));
    }

    #[test]
    fn old_crops_are_evicted_for_release() {
        let mut tiles = StripTiles::default();
        let first = image(10, 10);
        tiles.square(&first);
        for _ in 1..CAPACITY {
            tiles.square(&image(10, 10));
        }
        let (_, evicted) = tiles.square(&image(10, 10));
        assert!(evicted.is_some());
        assert_eq!(tiles.clear().len(), CAPACITY);
    }
}
