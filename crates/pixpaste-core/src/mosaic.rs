//! A mosaic that keeps no trace of what it covers.
//!
//! Pixelation and blur keep, at every place, a function of the pixels that were there, so
//! trying candidates or a trained model can work back from it: Depix recovers pixelated
//! text, and McPherson et al. (2016) recognized faces and digits through pixelation and
//! blur. No block size is safe against that for good. Here every block takes the average
//! of a block-sized patch picked at random anywhere in the area, so the arrangement says
//! nothing about where anything was; only the area's overall colors show, and they come
//! out differently each time.

use std::hash::{BuildHasher, Hasher};

use crate::geometry::PixelRect;
use crate::image::RgbaImage;

/// The side of a block in points: the same look on every display.
pub const BLOCK_POINTS: f64 = 8.0;

/// A seed that differs for every mosaic, so none can be made again to compare with.
pub fn random_seed() -> u64 {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    if let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.write_u128(now.as_nanos());
    }
    hasher.finish()
}

/// The mosaic over `area` of `source`, in blocks of `block` pixels, as an opaque image
/// the size of `area`.
pub fn mosaic(
    source: &RgbaImage,
    area: PixelRect,
    block: u32,
    seed: u64,
) -> Result<RgbaImage, String> {
    if area.is_empty() {
        return Err("cannot cover an empty area".to_owned());
    }
    let (width, height) = (area.width, area.height);
    let (Some(right), Some(bottom)) = (area.x.checked_add(width), area.y.checked_add(height))
    else {
        return Err(format!(
            "the area from ({}, {}) by {width}x{height} overflows image bounds",
            area.x, area.y
        ));
    };
    if right > source.width() || bottom > source.height() {
        return Err(format!(
            "the area to ({right}, {bottom}) is outside the {}x{} image",
            source.width(),
            source.height()
        ));
    }
    let block = block.max(1);
    let (patch_w, patch_h) = (block.min(width), block.min(height));
    let pixels = source.shared_pixels();
    let pixels = pixels.as_ref();
    let stride = source.width() as usize * 4;
    let mut random = SplitMix(seed);

    let mut out = vec![0; width as usize * height as usize * 4];
    for top in (0..height).step_by(block as usize) {
        for left in (0..width).step_by(block as usize) {
            let x = area.x + random.below(width - patch_w + 1);
            let y = area.y + random.below(height - patch_h + 1);
            let mut sum = [0_u64; 3];
            for row in y..y + patch_h {
                let start = row as usize * stride + x as usize * 4;
                for p in pixels[start..start + patch_w as usize * 4]
                    .as_chunks::<4>()
                    .0
                {
                    for (s, c) in sum.iter_mut().zip(p) {
                        *s += u64::from(*c);
                    }
                }
            }
            let count = u64::from(patch_w) * u64::from(patch_h);
            let color = sum.map(|s| ((s + count / 2) / count) as u8);
            let fill = [color[0], color[1], color[2], 255];

            let right = (left + block).min(width);
            for row in top..(top + block).min(height) {
                let start = (row as usize * width as usize + left as usize) * 4;
                let end = (row as usize * width as usize + right as usize) * 4;
                for p in out[start..end].as_chunks_mut::<4>().0 {
                    *p = fill;
                }
            }
        }
    }
    RgbaImage::new(width, height, out)
}

/// SplitMix64: small and fast, and enough to pick patches.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n`, for `n` > 0.
    fn below(&mut self, n: u32) -> u32 {
        (((self.next() >> 32) * u64::from(n)) >> 32) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White, with black on the left half of `area`, the way text sits on a page.
    fn half_black(width: u32, height: u32) -> RgbaImage {
        let pixels = (0..height)
            .flat_map(|_| {
                (0..width).flat_map(move |x| {
                    if x < width / 2 {
                        [0, 0, 0, 255]
                    } else {
                        [255; 4]
                    }
                })
            })
            .collect();
        RgbaImage::new(width, height, pixels).unwrap()
    }

    fn mean_of_columns(image: &RgbaImage, columns: std::ops::Range<u32>) -> f64 {
        let pixels = image.shared_pixels();
        let mut sum = 0.0;
        let mut count = 0.0;
        for y in 0..image.height() {
            for x in columns.clone() {
                sum += f64::from(pixels.as_ref()[((y * image.width() + x) * 4) as usize]);
                count += 1.0;
            }
        }
        sum / count
    }

    #[test]
    fn blocks_are_flat_opaque_and_cover_the_area_exactly() {
        let source = half_black(100, 40);
        let out = mosaic(&source, PixelRect::new(5, 3, 90, 34), 16, 7).unwrap();
        assert_eq!((out.width(), out.height()), (90, 34));
        let pixels = out.shared_pixels();
        let pixel = |x: u32, y: u32| {
            let at = ((y * 90 + x) * 4) as usize;
            pixels.as_ref()[at..at + 4].to_vec()
        };
        assert_eq!(pixel(0, 0), pixel(15, 15));
        assert_eq!(pixel(80, 32), pixel(89, 33));
        assert!(
            pixels
                .as_ref()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        );
        assert!(mosaic(&source, PixelRect::new(50, 0, 51, 10), 16, 7).is_err());
    }

    #[test]
    fn where_something_was_does_not_show() {
        // Pixelation would keep the left half black and the right half white.
        let source = half_black(512, 64);
        let out = mosaic(&source, PixelRect::new(0, 0, 512, 64), 16, 42).unwrap();
        let left = mean_of_columns(&out, 0..256);
        let right = mean_of_columns(&out, 256..512);
        assert!(
            (left - right).abs() < 50.0,
            "left {left:.0}, right {right:.0}"
        );
        // The colors are still the area's: about half black, half white.
        assert!((90.0..165.0).contains(&((left + right) / 2.0)));
    }

    #[test]
    fn a_flat_area_stays_its_color_and_each_mosaic_differs() {
        let gray = RgbaImage::new(64, 64, [90, 100, 110, 255].repeat(64 * 64)).unwrap();
        let out = mosaic(&gray, PixelRect::new(0, 0, 64, 64), 16, 1).unwrap();
        assert_eq!(out, gray);

        let source = half_black(256, 64);
        let area = PixelRect::new(0, 0, 256, 64);
        assert_ne!(
            mosaic(&source, area, 16, random_seed()).unwrap(),
            mosaic(&source, area, 16, random_seed()).unwrap()
        );
    }
}
