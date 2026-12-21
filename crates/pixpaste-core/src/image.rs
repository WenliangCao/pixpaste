//! Owned sRGB pixels of a capture: cropping and PNG / JPEG / TIFF encoding.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use base64::prelude::*;

use crate::config::ImageFormat;
use crate::detect::{PixelBufferRef, PixelFormat};
use crate::geometry::PixelRect;

/// Opaque 8-bit sRGB RGBA pixels, rows top to bottom with no padding. Clones share them.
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
        let expected = width as usize * height as usize * 4;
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

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn shared_pixels(&self) -> SharedPixels {
        SharedPixels(Arc::clone(&self.pixels))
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
        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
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

    /// The color channels alone: captures are opaque, so alpha carries nothing.
    fn rgb(&self) -> Vec<u8> {
        self.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect()
    }

    fn encode_png(&self, dpi: f64) -> Result<Vec<u8>, png::EncodingError> {
        let per_meter = (dpi / 0.0254).round() as u32;
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: per_meter,
            yppu: per_meter,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgb())?;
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
        encoder
            .encode(
                &self.pixels,
                side(self.width)?,
                side(self.height)?,
                jpeg_encoder::ColorType::Rgba,
            )
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn encode_tiff(&self, dpi: f64) -> tiff::TiffResult<Vec<u8>> {
        use tiff::encoder::{Compression, Rational, TiffEncoder, colortype};
        use tiff::tags::ResolutionUnit;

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
        image.write_data(&self.rgb())?;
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
