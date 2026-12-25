//! Owned sRGB pixels of a capture: cropping and saving.

use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::prelude::*;

use crate::config::ImageFormat;
use crate::detect::{PixelBufferRef, PixelFormat};
use crate::encode::{self, Pixels};
use crate::geometry::PixelRect;
use crate::parallel::on_all_cores;

/// Sentinel alpha placed at byte 3 of an opaque image's backing buffer so NSH 0.10.1
/// uploads it into an `IOSurface` (freed with its view) rather than a `CGImage` (whose
/// decoded copy Core Graphics caches past window close).
///
/// This sentinel is strictly internal: `opaque` records logical opacity, and every logical
/// consumer (`pixel`, `to_rgba_bytes`, `crop`, `cut_out`, `overlaid`, `encode`, `PartialEq`)
/// treats opaque images as having alpha 255 at every pixel.
const IOSURFACE_SENTINEL_ALPHA: u8 = 254;

/// 8-bit sRGB RGBA pixels with straight (not premultiplied) alpha, rows top to bottom with
/// no padding. Clones share them. A capture of the screen is opaque; a window cut out of it
/// is clear outside its rounded corners.
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
    /// True iff every pixel is logically opaque (`alpha == 255`). When true, `pixels[3]`
    /// stores [`IOSURFACE_SENTINEL_ALPHA`] in place so [`Self::surface_pixels`] is zero-copy.
    opaque: bool,
}

impl fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RgbaImage({}x{}, {})",
            self.width,
            self.height,
            if self.opaque { "opaque" } else { "alpha" }
        )
    }
}

/// The pixel bytes, for APIs that hold on to a byte owner.
#[derive(Clone)]
pub struct SharedPixels(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedPixels {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl RgbaImage {
    /// Wraps `pixels`, which must be `width * height * 4` bytes of a non-empty image.
    pub fn new(width: u32, height: u32, mut pixels: Vec<u8>) -> Result<Self, String> {
        validate_len(width, height, pixels.len())?;
        let opaque = is_opaque(&pixels);
        if opaque {
            pixels[3] = IOSURFACE_SENTINEL_ALPHA;
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
            opaque,
        })
    }

    /// Wraps `pixels` already known to be completely opaque (`alpha == 255` everywhere).
    pub(crate) fn new_opaque(width: u32, height: u32, mut pixels: Vec<u8>) -> Result<Self, String> {
        validate_len(width, height, pixels.len())?;
        debug_assert!(
            is_opaque(&pixels),
            "new_opaque called with non-opaque pixel"
        );
        pixels[3] = IOSURFACE_SENTINEL_ALPHA;
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
            opaque: true,
        })
    }

    /// The image whose rows `draw` fills in, given the first row and the bytes from there
    /// on, zeros at first. All cores draw, each a strip at a time.
    pub fn draw(
        width: u32,
        height: u32,
        draw: impl Fn(u32, &mut [u8]) -> Result<(), String> + Sync,
    ) -> Result<Self, String> {
        const STRIP_BYTES: usize = 1024 * 1024;
        let len = checked_image_len(width, height)?;
        if len == 0 {
            return Err(format!("a {width}x{height} image takes 0 bytes, not 0"));
        }
        let stride = len / height as usize;
        let mut pixels = vec![0; len];
        let rows = STRIP_BYTES.div_ceil(stride);
        let strips = pixels.chunks_mut(rows * stride).enumerate();
        let opaque = on_all_cores(strips, |(i, strip)| {
            draw((i * rows) as u32, strip)?;
            Ok(is_opaque(strip))
        })
        .into_iter()
        .try_fold(true, |all, opaque: Result<bool, String>| {
            Ok::<_, String>(all & opaque?)
        })?;
        if opaque {
            pixels[3] = IOSURFACE_SENTINEL_ALPHA;
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
            opaque,
        })
    }

    /// Wraps `pixels` whose color is multiplied by their alpha, as Core Graphics draws them.
    pub fn from_premultiplied(
        width: u32,
        height: u32,
        mut pixels: Vec<u8>,
    ) -> Result<Self, String> {
        validate_len(width, height, pixels.len())?;
        let mut opaque = true;
        for p in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(p[3]);
            if alpha < 255 {
                opaque = false;
                for c in &mut p[..3] {
                    *c = match alpha {
                        0 => 0,
                        a => ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8,
                    };
                }
            }
        }
        if opaque {
            pixels[3] = IOSURFACE_SENTINEL_ALPHA;
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
            opaque,
        })
    }

    /// `self`, a frozen capture of a window's frame, with the window cut out: clear where
    /// `window` (the window alone, the same size) is clear, and the window's own pixels
    /// within `edge` pixels of the frame, where the screen draws the window's border over
    /// it. Elsewhere the frozen pixels stay, so the moment captured is kept.
    pub fn cut_out(&self, window: &Self, edge: u32) -> Result<Self, String> {
        if (window.width, window.height) != (self.width, self.height) {
            return Err(format!(
                "the window is {}x{}, the frozen frame {}x{}",
                window.width, window.height, self.width, self.height
            ));
        }
        let (width, height) = (self.width, self.height);
        let frozen_rows = self.pixels.chunks_exact(width as usize * 4);
        let alone_rows = window.pixels.chunks_exact(width as usize * 4);
        let mut pixels = Vec::with_capacity(self.pixels.len());
        let mut opaque = true;
        for (y, (f_row, a_row)) in frozen_rows.zip(alone_rows).enumerate() {
            let y = y as u32;
            let row_edge = y < edge || height.saturating_sub(y) <= edge;
            for (x, (frozen, alone)) in f_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(a_row.as_chunks::<4>().0)
                .enumerate()
            {
                let x = x as u32;
                let alone_alpha = if window.opaque { 255 } else { alone[3] };
                let from_window =
                    row_edge || x < edge || width.saturating_sub(x) <= edge || alone_alpha < 255;
                let px = if from_window {
                    if alone_alpha < 255 {
                        opaque = false;
                    }
                    [alone[0], alone[1], alone[2], alone_alpha]
                } else {
                    let frozen_alpha = if self.opaque { 255 } else { frozen[3] };
                    if frozen_alpha < 255 {
                        opaque = false;
                    }
                    [frozen[0], frozen[1], frozen[2], frozen_alpha]
                };
                pixels.extend_from_slice(&px);
            }
        }
        if opaque {
            pixels[3] = IOSURFACE_SENTINEL_ALPHA;
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
            opaque,
        })
    }

    /// `self` with the colors of `patch` laid over it, its top left corner at (`x`, `y`),
    /// which may lie outside. The alpha stays `self`'s, so clear corners stay clear.
    pub fn overlaid(&self, patch: &Self, x: i64, y: i64) -> Self {
        let mut pixels = self.pixels.as_ref().clone();
        let width = i64::from(self.width);
        let height = i64::from(self.height);
        let columns = x.clamp(0, width)..x.saturating_add(i64::from(patch.width)).clamp(0, width);
        let rows = y.clamp(0, height)..y.saturating_add(i64::from(patch.height)).clamp(0, height);
        for row in rows {
            for column in columns.clone() {
                let to = (row as usize * self.width as usize + column as usize) * 4;
                let from = ((row - y) as usize * patch.width as usize + (column - x) as usize) * 4;
                pixels[to..to + 3].copy_from_slice(&patch.pixels[from..from + 3]);
            }
        }
        Self {
            width: self.width,
            height: self.height,
            pixels: Arc::new(pixels),
            opaque: self.opaque,
        }
    }

    /// Whether any pixel is not fully opaque (O(1)).
    #[inline]
    pub fn has_alpha(&self) -> bool {
        !self.opaque
    }

    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Logical straight-RGBA value of pixel `(x, y)` (alpha is always `255` for opaque images).
    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let p = &self.pixels[at..at + 4];
        Some([p[0], p[1], p[2], if self.opaque { 255 } else { p[3] }])
    }

    /// Logical straight-RGBA bytes of the entire image (alpha is `255` everywhere for opaque images).
    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        let mut out = self.pixels.as_ref().clone();
        if self.opaque {
            out[3] = 255;
        }
        out
    }

    /// Zero-copy pixel view for NSH's `IOSurface` rendering path (never reports fully opaque,
    /// avoiding Core Graphics' retained `CGImage` cache).
    #[inline]
    pub fn surface_pixels(&self) -> SharedPixels {
        SharedPixels(Arc::clone(&self.pixels))
    }

    /// Borrowed pixel view for RGB-only consumers (such as color sampling and edge detection).
    ///
    /// **RGB only:** for opaque images, byte 3 of pixel `(0, 0)` holds the internal `254`
    /// `IOSurface` sentinel rather than `255`. Callers that need logical alpha must use
    /// [`Self::pixel`] or [`Self::to_rgba_bytes`].
    #[inline]
    pub fn as_buffer(&self) -> PixelBufferRef<'_> {
        PixelBufferRef {
            data: &self.pixels,
            width: self.width,
            height: self.height,
            bytes_per_row: self.width as usize * 4,
            format: PixelFormat::Rgba8,
        }
    }

    /// The pixels of `rect`, which must lie inside the image. Taking all of them copies none.
    pub fn crop(&self, rect: PixelRect) -> Result<Self, String> {
        if rect.is_empty() {
            return Err("cannot crop an empty rectangle".to_owned());
        }
        let (Some(right), Some(bottom)) = (
            rect.x.checked_add(rect.width),
            rect.y.checked_add(rect.height),
        ) else {
            return Err(format!(
                "crop from ({}, {}) by {}x{} overflows image bounds",
                rect.x, rect.y, rect.width, rect.height
            ));
        };
        if right > self.width || bottom > self.height {
            return Err(format!(
                "crop to ({right}, {bottom}) is outside the {}x{} image",
                self.width, self.height
            ));
        }
        if (rect.width, rect.height) == (self.width, self.height) {
            return Ok(self.clone());
        }
        let stride = self.width as usize * 4;
        let (from, len) = (rect.x as usize * 4, rect.width as usize * 4);
        let mut pixels = Vec::with_capacity(len * rect.height as usize);
        for row in self
            .pixels
            .chunks_exact(stride)
            .skip(rect.y as usize)
            .take(rect.height as usize)
        {
            pixels.extend_from_slice(&row[from..from + len]);
        }
        if self.opaque {
            // Pixel (0, 0) of the crop carries its own IOSurface sentinel; every other pixel
            // already came from an interior alpha-255 pixel of `self`.
            pixels[3] = IOSURFACE_SENTINEL_ALPHA;
            Ok(Self {
                width: rect.width,
                height: rect.height,
                pixels: Arc::new(pixels),
                opaque: true,
            })
        } else {
            Self::new(rect.width, rect.height, pixels)
        }
    }

    /// Encodes as `format`, tagged as sRGB (PNG and TIFF) and with the density of a display of
    /// `scale_factor` (72 DPI per 1x). `jpeg_quality` is clamped to 60..=100.
    pub fn encode(
        &self,
        format: ImageFormat,
        scale_factor: f64,
        jpeg_quality: u8,
    ) -> Result<Vec<u8>, String> {
        let dpi = 72.0 * scale_factor.max(1.0);
        let quality = jpeg_quality.clamp(60, 100);
        let pixels = Pixels {
            data: &self.pixels,
            width: self.width,
            height: self.height,
            opaque: self.opaque,
        };
        match format {
            ImageFormat::Png => encode::png(pixels, dpi),
            ImageFormat::Jpeg if self.opaque => encode::jpeg(pixels, dpi, quality),
            ImageFormat::Jpeg => {
                // Clear corners turn white.
                let data = &self.over_white();
                encode::jpeg(Pixels { data, ..pixels }, dpi, quality)
            }
            ImageFormat::Tiff => encode::tiff(pixels, dpi),
        }
    }

    /// Encodes as [`Self::encode`] does and writes the file, making its directory if needed.
    pub fn save(
        &self,
        path: &Path,
        format: ImageFormat,
        scale_factor: f64,
        jpeg_quality: u8,
    ) -> Result<(), String> {
        let bytes = self.encode(format, scale_factor, jpeg_quality)?;
        create_parent(path)?;
        fs::write(path, bytes).map_err(|e| not_written(path, &e))
    }

    /// Saves as [`Self::save`] does, but never over a file that is there: if `path` is taken,
    /// `name.png` becomes `name_2.png`, then `name_3.png` and so on. Returns the path used.
    pub fn save_new(
        &self,
        path: &Path,
        format: ImageFormat,
        scale_factor: f64,
        jpeg_quality: u8,
    ) -> Result<PathBuf, String> {
        let bytes = self.encode(format, scale_factor, jpeg_quality)?;
        create_parent(path)?;
        let mut free = path.to_owned();
        let mut count = 1_u32;
        let mut file = loop {
            match File::create_new(&free) {
                Ok(file) => break file,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    count += 1;
                    free = numbered(path, count);
                }
                Err(e) => return Err(not_written(&free, &e)),
            }
        };
        if let Err(e) = file.write_all(&bytes) {
            // It is this call's own file, and half a picture is of no use.
            let _ = fs::remove_file(&free);
            return Err(not_written(&free, &e));
        }
        Ok(free)
    }

    /// Encodes as a lossless PNG `data:` URI, for a clipboard.
    pub fn png_data_uri(&self, scale_factor: f64) -> Result<String, String> {
        let png = self.encode(ImageFormat::Png, scale_factor, 100)?;
        let mut uri = String::from("data:image/png;base64,");
        BASE64_STANDARD.encode_string(png, &mut uri);
        Ok(uri)
    }

    /// `self` over white, for a format without alpha.
    fn over_white(&self) -> Vec<u8> {
        let mut out = self.pixels.as_ref().clone();
        for p in out.as_chunks_mut::<4>().0 {
            let alpha = u32::from(p[3]);
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            }
        }
        out
    }
}

fn validate_len(width: u32, height: u32, len: usize) -> Result<(), String> {
    let expected = checked_image_len(width, height)?;
    if expected == 0 || len != expected {
        return Err(format!(
            "a {width}x{height} image takes {expected} bytes, not {len}"
        ));
    }
    Ok(())
}

fn checked_image_len(width: u32, height: u32) -> Result<usize, String> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| format!("a {width}x{height} image overflows memory size"))
}

fn is_opaque(pixels: &[u8]) -> bool {
    // Without stopping early, so that the compiler can check many at a time.
    let least = |least: u8, p: &[u8; 4]| least.min(p[3]);
    pixels.as_chunks::<4>().0.iter().fold(255, least) == 255
}

fn create_parent(path: &Path) -> Result<(), String> {
    match path.parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(dir) => fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create directory {}: {e}", dir.display())),
        None => Ok(()),
    }
}

fn not_written(path: &Path, error: &std::io::Error) -> String {
    format!("failed to write {}: {error}", path.display())
}

/// `path` with `_count` after the name of its file.
fn numbered(path: &Path, count: u32) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_owned();
    name.push(format!("_{count}"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{RgbColor, sample_pixel};

    /// Each pixel is unique, so a misplaced crop or channel swap shows.
    fn gradient(width: u32, height: u32) -> RgbaImage {
        let pixels = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 200, 255]))
            .collect();
        RgbaImage::new(width, height, pixels).unwrap()
    }

    /// A 6x6 frame: frozen pixels are gray, the window alone is blue, with its top left
    /// corner clear and the next pixel half covered (premultiplied, as captured).
    fn frozen_and_window() -> (RgbaImage, RgbaImage) {
        let frozen = RgbaImage::new(6, 6, [90, 90, 90, 255].repeat(36)).unwrap();
        let mut alone = [0, 0, 200, 255].repeat(36);
        alone[..4].copy_from_slice(&[0, 0, 0, 0]);
        alone[4..8].copy_from_slice(&[0, 0, 100, 128]);
        (frozen, RgbaImage::from_premultiplied(6, 6, alone).unwrap())
    }

    fn rgb(image: &RgbaImage) -> Vec<u8> {
        let mut out = vec![0; image.pixels.len() / 4 * 3];
        encode::strip_alpha(&image.pixels, &mut out);
        out
    }

    fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        image.pixel(x, y).unwrap()
    }

    #[test]
    fn an_image_drawn_in_strips_has_every_row_in_place() {
        // One strip, and many.
        for (width, height) in [(3, 2), (700, 1201)] {
            let draw = |clear: Option<u32>| {
                RgbaImage::draw(width, height, |first, strip| {
                    for (y, row) in (first..).zip(strip.chunks_exact_mut(width as usize * 4)) {
                        for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let alpha = if Some(y) == clear && x == 1 { 9 } else { 255 };
                            *p = [x as u8, y as u8, (y >> 8) as u8, alpha];
                        }
                    }
                    Ok(())
                })
                .unwrap()
            };
            let image = draw(None);
            assert!(!image.has_alpha());
            for y in 0..height {
                assert_eq!(image.pixel(2, y), Some([2, y as u8, (y >> 8) as u8, 255]));
            }
            // Its last row is in the last strip.
            let clear = draw(Some(height - 1));
            assert!(clear.has_alpha());
            assert_eq!(clear.pixel(1, height - 1).unwrap()[3], 9);
            assert_eq!(clear.pixel(0, 0), Some([0, 0, 0, 255]));
        }
        assert!(RgbaImage::draw(0, 0, |_, _| Ok(())).is_err());
        assert!(RgbaImage::draw(9, 9, |_, _| Err("no".to_owned())).is_err());
    }

    #[test]
    fn shown_pixels_are_never_fully_opaque_and_zero_copy_without_leaking_sentinel() {
        let image = RgbaImage::new(2, 1, vec![9, 8, 7, 255, 6, 5, 4, 255]).unwrap();
        let s1 = image.surface_pixels();
        let s2 = image.surface_pixels();
        assert!(
            Arc::ptr_eq(&s1.0, &s2.0),
            "surface_pixels must be zero-copy"
        );
        assert_eq!(s1.as_ref(), [9, 8, 7, 254, 6, 5, 4, 255]);
        assert!(!image.has_alpha());
        // Logical pixel & color sampling never see the 254 sentinel.
        assert_eq!(image.pixel(0, 0), Some([9, 8, 7, 255]));
        assert_eq!(image.to_rgba_bytes(), vec![9, 8, 7, 255, 6, 5, 4, 255]);
        assert_eq!(
            sample_pixel(&image.as_buffer(), 0, 0),
            Some(RgbColor::new(9, 8, 7))
        );

        // An image with a genuine alpha=254 pixel is distinct from an opaque image.
        let genuine_254 = RgbaImage::new(2, 1, vec![9, 8, 7, 254, 6, 5, 4, 255]).unwrap();
        assert!(genuine_254.has_alpha());
        assert_ne!(image, genuine_254);
        assert_eq!(genuine_254.pixel(0, 0), Some([9, 8, 7, 254]));

        let clear = RgbaImage::new(1, 1, vec![9, 8, 7, 0]).unwrap();
        assert!(Arc::ptr_eq(&clear.surface_pixels().0, &clear.pixels));
    }

    #[test]
    fn cropped_opaque_image_gets_its_own_sentinel_and_equals_direct_construction() {
        let src = gradient(16, 16);
        // Crop away from (0, 0)
        let crop_off = src.crop(PixelRect::new(4, 5, 6, 4)).unwrap();
        assert!(!crop_off.has_alpha());
        assert_eq!(crop_off.surface_pixels().as_ref()[3], 254);
        assert_eq!(crop_off.pixel(0, 0), Some([4, 5, 200, 255]));
        assert_eq!(crop_off.pixel(1, 0), Some([5, 5, 200, 255]));
        let direct = RgbaImage::new(6, 4, crop_off.to_rgba_bytes()).unwrap();
        assert_eq!(crop_off, direct);

        // Crop starting at (0, 0)
        let crop_origin = src.crop(PixelRect::new(0, 0, 6, 4)).unwrap();
        assert!(!crop_origin.has_alpha());
        assert_eq!(crop_origin.surface_pixels().as_ref()[3], 254);
        assert_eq!(crop_origin.pixel(0, 0), Some([0, 0, 200, 255]));
        let direct_origin = RgbaImage::new(6, 4, crop_origin.to_rgba_bytes()).unwrap();
        assert_eq!(crop_origin, direct_origin);
    }

    #[test]
    fn cut_out_with_zero_edge_never_leaks_opaque_sentinel() {
        let frozen = RgbaImage::new(4, 4, [90, 90, 90, 255].repeat(16)).unwrap();
        let mut alone_bytes = [0, 0, 200, 255].repeat(16);
        // Only pixel (3, 3) is transparent; pixel (0, 0) is opaque so `frozen` is chosen at (0, 0).
        alone_bytes[15 * 4 + 3] = 0;
        let window = RgbaImage::new(4, 4, alone_bytes).unwrap();

        let cut = frozen.cut_out(&window, 0).unwrap();
        assert!(cut.has_alpha());
        // Pixel (0, 0) came from opaque `frozen`: its alpha must be 255, NOT 254!
        assert_eq!(cut.pixel(0, 0), Some([90, 90, 90, 255]));
        assert_eq!(cut.pixel(3, 3), Some([0, 0, 200, 0]));
    }

    #[test]
    fn overlaid_preserves_equality_and_never_leaks_sentinel() {
        let base = RgbaImage::new(4, 4, [10, 20, 30, 255].repeat(16)).unwrap();
        let patch = RgbaImage::new(2, 2, [40, 50, 60, 255].repeat(4)).unwrap();
        let merged = base.overlaid(&patch, 1, 1);
        assert!(!merged.has_alpha());
        assert_eq!(merged.pixel(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(merged.pixel(1, 1), Some([40, 50, 60, 255]));
        assert_eq!(merged.surface_pixels().as_ref()[3], 254);

        let rebuilt = RgbaImage::new(4, 4, merged.to_rgba_bytes()).unwrap();
        assert_eq!(merged, rebuilt);
    }

    #[test]
    fn premultiplied_color_is_divided_by_its_alpha() {
        let (_, window) = frozen_and_window();
        assert_eq!(pixel(&window, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&window, 1, 0), [0, 0, 199, 128]);
        assert_eq!(pixel(&window, 2, 0), [0, 0, 200, 255]);
    }

    #[test]
    fn a_cut_out_is_clear_outside_the_window_and_keeps_the_frozen_inside() {
        let (frozen, window) = frozen_and_window();
        let cut = frozen.cut_out(&window, 1).unwrap();
        assert!(cut.has_alpha());
        assert_eq!(pixel(&cut, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&cut, 1, 0), [0, 0, 199, 128]);
        // The border ring comes from the window alone, the rest from the frozen frame.
        assert_eq!(pixel(&cut, 5, 3), [0, 0, 200, 255]);
        assert_eq!(pixel(&cut, 3, 5), [0, 0, 200, 255]);
        assert_eq!(pixel(&cut, 1, 1), [90, 90, 90, 255]);
        assert_eq!(pixel(&cut, 4, 4), [90, 90, 90, 255]);
        assert!(frozen.cut_out(&gradient(6, 5), 1).is_err());
    }

    #[test]
    fn png_and_tiff_keep_the_clear_corners_and_jpeg_turns_them_white() {
        let (frozen, window) = frozen_and_window();
        let cut = frozen.cut_out(&window, 1).unwrap();

        let png = cut.encode(ImageFormat::Png, 2.0, 92).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded).unwrap();
        assert_eq!(decoded, cut.to_rgba_bytes());

        let tiff = cut.encode(ImageFormat::Tiff, 2.0, 92).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(tiff)).unwrap();
        assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::RGBA(8));
        let tiff::decoder::DecodingResult::U8(decoded) = decoder.read_image().unwrap() else {
            panic!("8-bit samples expected");
        };
        assert_eq!(decoded, cut.to_rgba_bytes());

        assert_eq!(cut.over_white()[..3], [255; 3]);
        assert_eq!(cut.over_white()[4..7], [127, 127, 227]);
        assert!(cut.encode(ImageFormat::Jpeg, 2.0, 92).is_ok());
    }

    #[test]
    fn a_patch_laid_over_is_clipped_and_keeps_the_clear_corners() {
        let (frozen, window) = frozen_and_window();
        let cut = frozen.cut_out(&window, 1).unwrap();
        let patch = RgbaImage::new(3, 3, [7, 8, 9, 255].repeat(9)).unwrap();
        let out = cut.overlaid(&patch, -1, -1);
        assert_eq!(pixel(&out, 0, 0), [7, 8, 9, 0]);
        assert_eq!(pixel(&out, 1, 1), [7, 8, 9, 255]);
        assert_eq!(pixel(&out, 2, 2), pixel(&cut, 2, 2));
        assert_eq!(cut.overlaid(&patch, 10, 0), cut);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let path = Path::new("/a/Pixpaste_2026-12-25_15-36-40.png");
        assert_eq!(
            numbered(path, 2),
            Path::new("/a/Pixpaste_2026-12-25_15-36-40_2.png")
        );
        assert_eq!(numbered(Path::new("shot"), 3), Path::new("shot_3"));
    }

    #[test]
    fn rejects_a_buffer_of_the_wrong_size() {
        assert!(RgbaImage::new(2, 2, vec![0; 15]).is_err());
        assert!(RgbaImage::new(0, 2, Vec::new()).is_err());
    }

    #[test]
    fn crop_takes_the_exact_pixels_and_refuses_to_leave_the_image() {
        let image = gradient(64, 48);
        let crop = image.crop(PixelRect::new(10, 12, 30, 20)).unwrap();
        assert_eq!((crop.width(), crop.height()), (30, 20));
        assert_eq!(crop.pixel(0, 0), Some([10, 12, 200, 255]));
        assert_eq!(crop.pixel(29, 19), Some([39, 31, 200, 255]));
        assert!(image.crop(PixelRect::new(40, 0, 30, 10)).is_err());
        assert!(image.crop(PixelRect::new(0, 0, 0, 10)).is_err());
    }

    #[test]
    fn png_is_lossless_srgb_at_retina_density() {
        let image = gradient(30, 20);
        let bytes = image.encode(ImageFormat::Png, 2.0, 92).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().color_type, png::ColorType::Rgb);
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded).unwrap();
        assert_eq!(decoded, rgb(&image));
        assert!(reader.info().srgb.is_some());
        // 144 DPI in pixels per meter.
        assert_eq!(reader.info().pixel_dims.unwrap().xppu, 5669);
    }

    #[test]
    fn tiff_is_lossless_and_jpeg_carries_its_density() {
        let image = gradient(30, 20);
        let bytes = image.encode(ImageFormat::Tiff, 2.0, 92).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::RGB(8));
        let tiff::decoder::DecodingResult::U8(decoded) = decoder.read_image().unwrap() else {
            panic!("8-bit samples expected");
        };
        assert_eq!(decoded, rgb(&image));

        let jpeg = image.encode(ImageFormat::Jpeg, 2.0, 92).unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
        // JFIF header: unit 1 (inches), then 144 x 144.
        let jfif = jpeg.windows(5).position(|w| w == b"JFIF\0").unwrap();
        assert_eq!(jpeg[jfif + 7..jfif + 12], [1, 0, 144, 0, 144]);
    }
}
