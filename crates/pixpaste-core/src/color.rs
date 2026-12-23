//! Pixel sampling, magnifier grid extraction, and color formatting.

use serde::{Deserialize, Serialize};

use crate::detect::{PixelBufferRef, PixelFormat};

/// 8-bit sRGB pixel sample.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Output text format when pressing `C` during capture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorFormat {
    #[default]
    HexUpper,
    HexLower,
    Rgb,
    Hsl,
}

impl ColorFormat {
    #[inline]
    pub fn toggle_primary(self) -> Self {
        match self {
            Self::HexUpper | Self::HexLower => Self::Rgb,
            Self::Rgb => Self::HexUpper,
            Self::Hsl => Self::HexUpper,
        }
    }
}

impl RgbColor {
    #[inline]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Format color string according to `format`.
    pub fn format(self, format: ColorFormat) -> String {
        match format {
            ColorFormat::HexUpper => format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b),
            ColorFormat::HexLower => format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b),
            ColorFormat::Rgb => format!("{}, {}, {}", self.r, self.g, self.b),
            ColorFormat::Hsl => {
                let (h, s, l) = self.to_hsl();
                format!("hsl({}, {}%, {}%)", h, s, l)
            }
        }
    }

    /// Perceived brightness `[0.0, 1.0]` (Rec. 709 luma) for choosing dark/light crosshair contrast.
    #[inline]
    pub fn luma(self) -> f32 {
        (0.2126 * self.r as f32 + 0.7152 * self.g as f32 + 0.0722 * self.b as f32) / 255.0
    }

    /// Returns `(hue_deg 0..360, sat_pct 0..100, light_pct 0..100)`.
    pub fn to_hsl(self) -> (u16, u8, u8) {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) * 0.5;
        let d = max - min;
        if d < 1e-6 {
            return (0, 0, (l * 100.0).round() as u8);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let mut h = if (max - r).abs() < 1e-6 {
            ((g - b) / d) % 6.0
        } else if (max - g).abs() < 1e-6 {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
        (
            h.round() as u16 % 360,
            (s * 100.0).round().clamp(0.0, 100.0) as u8,
            (l * 100.0).round().clamp(0.0, 100.0) as u8,
        )
    }
}

/// Sample a single pixel from a raw buffer, returning `None` if out of bounds.
#[inline]
pub fn sample_pixel(buf: &PixelBufferRef<'_>, x: u32, y: u32) -> Option<RgbColor> {
    if x >= buf.width || y >= buf.height {
        return None;
    }
    let off = y as usize * buf.bytes_per_row + x as usize * 4;
    if off + 3 >= buf.data.len() {
        return None;
    }
    let (r, g, b) = match buf.format {
        PixelFormat::Bgra8 => (buf.data[off + 2], buf.data[off + 1], buf.data[off]),
        PixelFormat::Rgba8 => (buf.data[off], buf.data[off + 1], buf.data[off + 2]),
        PixelFormat::Argb8 => (buf.data[off + 1], buf.data[off + 2], buf.data[off + 3]),
    };
    Some(RgbColor::new(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_hex_rgb_hsl() {
        let c = RgbColor::new(0x0A, 0x84, 0xFF);
        assert_eq!(c.format(ColorFormat::HexUpper), "#0A84FF");
        assert_eq!(c.format(ColorFormat::HexLower), "#0a84ff");
        assert_eq!(c.format(ColorFormat::Rgb), "10, 132, 255");
        let (h, s, l) = c.to_hsl();
        assert!((208..=212).contains(&h));
        assert!(s >= 95);
        assert!((50..=54).contains(&l));
    }

    #[test]
    fn samples_a_bgra_pixel_and_nothing_beyond_the_edge() {
        let mut data = vec![0u8; 4 * 4 * 4];
        // Pixel (0, 0) in BGRA = (B=30, G=20, R=10, A=255)
        data[0] = 30;
        data[1] = 20;
        data[2] = 10;
        data[3] = 255;
        let buf = PixelBufferRef {
            data: &data,
            width: 4,
            height: 4,
            bytes_per_row: 16,
            format: PixelFormat::Bgra8,
        };
        assert_eq!(sample_pixel(&buf, 0, 0), Some(RgbColor::new(10, 20, 30)));
        assert_eq!(sample_pixel(&buf, 4, 0), None);
        assert_eq!(sample_pixel(&buf, 0, 4), None);
    }
}
