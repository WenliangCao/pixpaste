//! Owned sRGB pixels of a capture: cropping and PNG / JPEG / TIFF encoding.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use base64::prelude::*;

use crate::config::ImageFormat;
use crate::detect::{PixelBufferRef, PixelFormat};
use crate::geometry::PixelRect;

/// 8-bit sRGB RGBA pixels with straight (not premultiplied) alpha, rows top to bottom with
/// no padding. Clones share them. A capture of the screen is opaque; a window cut out of it
/// is clear outside its rounded corners.
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
}

impl fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RgbaImage({}x{})", self.width, self.height)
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
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, String> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| format!("a {width}x{height} image overflows memory size"))?;
        if expected == 0 || pixels.len() != expected {
            return Err(format!(
                "a {width}x{height} image takes {expected} bytes, not {}",
                pixels.len()
            ));
        }
        Ok(Self {
            width,
            height,
            pixels: Arc::new(pixels),
        })
    }

    /// Wraps opaque `pixels` in BGRA order, as the screen's come. Whoever takes a capture
    /// waits for it, so a few threads share the work.
    pub fn from_bgra(width: u32, height: u32, mut pixels: Vec<u8>) -> Result<Self, String> {
        const THREADS: usize = 4;
        let share = (pixels.len() / 4).div_ceil(THREADS).max(1) * 4;
        std::thread::scope(|scope| {
            for part in pixels.chunks_mut(share) {
                scope.spawn(|| {
                    for p in part.as_chunks_mut::<4>().0 {
                        p.swap(0, 2);
                    }
                });
            }
        });
        Self::new(width, height, pixels)
    }

    /// Wraps `pixels` whose color is multiplied by their alpha, as Core Graphics draws them.
    pub fn from_premultiplied(
        width: u32,
        height: u32,
        mut pixels: Vec<u8>,
    ) -> Result<Self, String> {
        for p in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(p[3]);
            if alpha < 255 {
                for c in &mut p[..3] {
                    *c = match alpha {
                        0 => 0,
                        a => ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8,
                    };
                }
            }
        }
        Self::new(width, height, pixels)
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
                let from_window =
                    row_edge || x < edge || width.saturating_sub(x) <= edge || alone[3] < 255;
                pixels.extend_from_slice(if from_window { alone } else { frozen });
            }
        }
        Self::new(width, height, pixels)
    }

    /// `self` with the colors of `patch` laid over it, its top left corner at (`x`, `y`),
    /// which may lie outside. The alpha stays `self`'s, so clear corners stay clear.
    pub fn overlaid(&self, patch: &Self, x: i64, y: i64) -> Self {
        let mut pixels = self.pixels.as_ref().clone();
        let columns = x.max(0)..(x + i64::from(patch.width)).min(i64::from(self.width));
        for row in y.max(0)..(y + i64::from(patch.height)).min(i64::from(self.height)) {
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
        }
    }

    /// Whether any pixel is not fully opaque.
    pub fn has_alpha(&self) -> bool {
        self.pixels.as_chunks::<4>().0.iter().any(|p| p[3] < 255)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn shared_pixels(&self) -> SharedPixels {
        SharedPixels(Arc::clone(&self.pixels))
    }

    /// The pixels for the window server to show: the same, but never fully opaque, the first
    /// pixel of an opaque image being 254 / 255 opaque, which cannot be seen.
    ///
    /// NSH 0.10.1 shows an opaque buffer on macOS as a `CGImage`, of which Core Graphics then
    /// caches a decoded copy as large as the image that outlives the window; a buffer with
    /// alpha goes into an `IOSurface`, which is freed with its view and needs no such copy.
    pub fn surface_pixels(&self) -> SharedPixels {
        if self.pixels[3] < 255 {
            return self.shared_pixels();
        }
        let mut pixels = self.pixels.as_ref().clone();
        pixels[3] = 254;
        SharedPixels(Arc::new(pixels))
    }

    pub fn as_buffer(&self) -> PixelBufferRef<'_> {
        PixelBufferRef {
            data: &self.pixels,
            width: self.width,
            height: self.height,
            bytes_per_row: self.width as usize * 4,
            format: PixelFormat::Rgba8,
        }
    }

    /// Copies the pixels of `rect`, which must lie inside the image.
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
        Self::new(rect.width, rect.height, pixels)
    }

    /// Encodes as `format`, tagged as sRGB (PNG) and with the density of a display of
    /// `scale_factor` (72 DPI per 1x). `jpeg_quality` is clamped to 60..=100.
    pub fn encode(
        &self,
        format: ImageFormat,
        scale_factor: f64,
        jpeg_quality: u8,
    ) -> Result<Vec<u8>, String> {
        let dpi = 72.0 * scale_factor.max(1.0);
        match format {
            ImageFormat::Png => self.encode_png(dpi).map_err(|e| e.to_string()),
            ImageFormat::Jpeg => self.encode_jpeg(dpi, jpeg_quality.clamp(60, 100)),
            ImageFormat::Tiff => self.encode_tiff(dpi).map_err(|e| e.to_string()),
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
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create directory {}: {e}", dir.display()))?;
        }
        std::fs::write(path, bytes).map_err(|e| format!("failed to write {}: {e}", path.display()))
    }

    /// Encodes as a lossless PNG `data:` URI, for a clipboard.
    pub fn png_data_uri(&self, scale_factor: f64) -> Result<String, String> {
        let png = self.encode(ImageFormat::Png, scale_factor, 100)?;
        let mut uri = String::from("data:image/png;base64,");
        BASE64_STANDARD.encode_string(png, &mut uri);
        Ok(uri)
    }

    /// The color channels alone, over white where a pixel is not opaque.
    fn rgb(&self) -> Vec<u8> {
        let over_white = |c: u8, a: u8| {
            let (c, a) = (u32::from(c), u32::from(a));
            ((c * a + 255 * (255 - a) + 127) / 255) as u8
        };
        self.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [0, 1, 2].map(|i| over_white(p[i], p[3])))
            .collect()
    }

    fn encode_png(&self, dpi: f64) -> Result<Vec<u8>, png::EncodingError> {
        let per_meter = (dpi / 0.0254).round() as u32;
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        let alpha = self.has_alpha();
        encoder.set_color(if alpha {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: per_meter,
            yppu: per_meter,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder.write_header()?;
        if alpha {
            writer.write_image_data(&self.pixels)?;
        } else {
            writer.write_image_data(&self.rgb())?;
        }
        writer.finish()?;
        Ok(out)
    }

    fn encode_jpeg(&self, dpi: f64, quality: u8) -> Result<Vec<u8>, String> {
        let side =
            |v: u32| u16::try_from(v).map_err(|_| format!("JPEG cannot hold a side of {v} pixels"));
        let density = dpi.round() as u16;
        let mut out = Vec::new();
        let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
        encoder.set_density(jpeg_encoder::PixelDensity {
            density: (density, density),
            unit: jpeg_encoder::PixelDensityUnit::Inches,
        });
        // JPEG has no alpha: clear corners turn white.
        encoder
            .encode(
                &self.rgb(),
                side(self.width)?,
                side(self.height)?,
                jpeg_encoder::ColorType::Rgb,
            )
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn encode_tiff(&self, dpi: f64) -> tiff::TiffResult<Vec<u8>> {
        use tiff::encoder::{Compression, Rational, TiffEncoder, colortype};
        use tiff::tags::{ExtraSamples, ResolutionUnit};

        let mut out = std::io::Cursor::new(Vec::new());
        let mut encoder = TiffEncoder::new(&mut out)?.with_compression(Compression::Lzw);
        let mut image = encoder.new_image::<colortype::RGB8>(self.width, self.height)?;
        image.resolution(
            ResolutionUnit::Inch,
            Rational {
                n: dpi.round() as u32,
                d: 1,
            },
        );
        if self.has_alpha() {
            // RGB plus one unassociated alpha sample: RGBA8 alone does not say what its
            // fourth sample is.
            image.extra_samples(&[ExtraSamples::UnassociatedAlpha])?;
            image.write_data(&self.pixels)?;
        } else {
            image.write_data(&self.rgb())?;
        }
        Ok(out.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        let at = (y * image.width + x) as usize * 4;
        image.pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn bgra_pixels_become_rgba_whatever_share_each_thread_has() {
        for width in [1, 3, 10] {
            let image = RgbaImage::from_bgra(width, 1, [3, 2, 1, 255].repeat(width as usize));
            assert_eq!(
                image.unwrap().shared_pixels().as_ref(),
                [1, 2, 3, 255].repeat(width as usize)
            );
        }
        assert!(RgbaImage::from_bgra(0, 0, Vec::new()).is_err());
    }

    #[test]
    fn shown_pixels_are_never_fully_opaque_and_leave_the_image_alone() {
        let image = RgbaImage::new(2, 1, vec![9, 8, 7, 255, 6, 5, 4, 255]).unwrap();
        assert_eq!(
            image.surface_pixels().as_ref(),
            [9, 8, 7, 254, 6, 5, 4, 255]
        );
        assert!(!image.has_alpha());

        let clear = RgbaImage::new(1, 1, vec![9, 8, 7, 0]).unwrap();
        assert!(Arc::ptr_eq(&clear.surface_pixels().0, &clear.pixels));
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
        assert_eq!(decoded, *cut.pixels);

        let tiff = cut.encode(ImageFormat::Tiff, 2.0, 92).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(tiff)).unwrap();
        assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::RGBA(8));
        let tiff::decoder::DecodingResult::U8(decoded) = decoder.read_image().unwrap() else {
            panic!("8-bit samples expected");
        };
        assert_eq!(decoded, *cut.pixels);

        assert_eq!(cut.rgb()[..6], [255, 255, 255, 127, 127, 227]);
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
    fn rejects_a_buffer_of_the_wrong_size() {
        assert!(RgbaImage::new(2, 2, vec![0; 15]).is_err());
        assert!(RgbaImage::new(0, 2, Vec::new()).is_err());
    }

    #[test]
    fn crop_takes_the_exact_pixels_and_refuses_to_leave_the_image() {
        let image = gradient(64, 48);
        let crop = image.crop(PixelRect::new(10, 12, 30, 20)).unwrap();
        assert_eq!((crop.width(), crop.height()), (30, 20));
        assert_eq!(crop.pixels[..4], [10, 12, 200, 255]);
        assert_eq!(crop.pixels[crop.pixels.len() - 4..], [39, 31, 200, 255]);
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
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded).unwrap();
        assert_eq!(decoded, image.rgb());
        assert!(reader.info().srgb.is_some());
        // 144 DPI in pixels per meter.
        assert_eq!(reader.info().pixel_dims.unwrap().xppu, 5669);
    }

    #[test]
    fn tiff_is_lossless_and_jpeg_carries_its_density() {
        let image = gradient(30, 20);
        let bytes = image.encode(ImageFormat::Tiff, 2.0, 92).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes)).unwrap();
        let tiff::decoder::DecodingResult::U8(decoded) = decoder.read_image().unwrap() else {
            panic!("8-bit samples expected");
        };
        assert_eq!(decoded, image.rgb());

        let jpeg = image.encode(ImageFormat::Jpeg, 2.0, 92).unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
        // JFIF header: unit 1 (inches), then 144 x 144.
        let jfif = jpeg.windows(5).position(|w| w == b"JFIF\0").unwrap();
        assert_eq!(jpeg[jfif + 7..jfif + 12], [1, 0, 144, 0, 144]);
    }
}
