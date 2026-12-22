//! Versioned persistent application configuration for Pixpaste.

use serde::{Deserialize, Serialize};

use crate::detect::DetectionConfig;

/// Output image file format for local saves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    /// Lossless PNG tagged as sRGB, with Retina DPI metadata (default).
    #[default]
    Png,
    /// High-quality JPEG.
    Jpeg,
    /// Lossless TIFF.
    Tiff,
}

impl ImageFormat {
    pub const ALL: [Self; 3] = [Self::Png, Self::Jpeg, Self::Tiff];

    /// The format a file name's extension asks for, any case.
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "tif" | "tiff" => Some(Self::Tiff),
            _ => None,
        }
    }

    /// The extensions a file of this format may have, the usual one first.
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
            Self::Tiff => &["tiff", "tif"],
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Tiff => "tiff",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Tiff => "tiff",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "jpeg" | "jpg" => Self::Jpeg,
            "tiff" | "tif" => Self::Tiff,
            _ => Self::Png,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Tiff => "TIFF",
        }
    }
}

/// Behavior when clicking Save or pressing `⌘S` in capture mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveBehavior {
    /// Open native macOS Save dialog (default, lets user pick location/name).
    #[default]
    AskEveryTime,
    /// Instantly save to `save_directory` with timestamp filename without interrupting flow.
    QuickSave,
}

impl SaveBehavior {
    pub const fn id(self) -> &'static str {
        match self {
            Self::AskEveryTime => "ask",
            Self::QuickSave => "quick",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "quick" => Self::QuickSave,
            _ => Self::AskEveryTime,
        }
    }
}

/// Persistent user configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    /// Global shortcut keystroke (NSH keystroke syntax, e.g. `"f1"`, `"alt+a"`, `"mod+shift+a"`).
    pub capture_shortcut: String,
    /// Output image format for saved screenshots.
    pub image_format: ImageFormat,
    /// JPEG compression quality (60..=100).
    pub jpeg_quality: u8,
    /// Save dialog vs instant quick save.
    pub save_behavior: SaveBehavior,
    /// Optional custom save directory (falls back to Desktop when empty/None).
    pub save_directory: Option<String>,
    /// Smart detection: detect visible application windows (`CGWindowList`).
    pub detect_windows: bool,
    /// Smart detection: detect Accessibility UI sub-elements (`AXUIElement`).
    pub detect_accessibility: bool,
    /// Smart detection: pure-Rust visual boundary / card / image detector.
    pub detect_visual_regions: bool,
    /// Show Snipaste-style pixel magnifier loupe while hovering/resizing.
    pub show_magnifier: bool,
    /// Copy immediately when double-clicking inside a selection.
    pub double_click_to_copy: bool,
    /// Show native drop shadow around floating pinned screenshots.
    pub pin_shadow: bool,
    /// Double-click a pinned image to close it.
    pub pin_double_click_close: bool,
    /// Allow scroll wheel to zoom pinned images.
    pub pin_scroll_zoom: bool,
    /// Look for a new version at start and once a day.
    pub auto_check_updates: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            capture_shortcut: "f1".to_owned(),
            image_format: ImageFormat::Png,
            jpeg_quality: 92,
            save_behavior: SaveBehavior::AskEveryTime,
            save_directory: None,
            detect_windows: true,
            detect_accessibility: true,
            detect_visual_regions: true,
            show_magnifier: true,
            double_click_to_copy: true,
            pin_shadow: true,
            pin_double_click_close: true,
            pin_scroll_zoom: true,
            auto_check_updates: true,
        }
    }
}

impl AppConfig {
    pub fn detection_config(&self) -> DetectionConfig {
        DetectionConfig {
            detect_windows: self.detect_windows,
            detect_accessibility: self.detect_accessibility,
            detect_visual_regions: self.detect_visual_regions,
        }
    }

    /// The name a capture is saved under, as Snipaste names them, from the local time it
    /// was taken written as `2026-12-21_18-05-30`: `Pixpaste_2026-12-21_18-05-30.png`.
    pub fn default_filename(&self, taken: &str) -> String {
        format!("Pixpaste_{taken}.{}", self.image_format.extension())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_capture_as_snipaste_does_and_reads_the_format_from_a_name() {
        let cfg = AppConfig {
            image_format: ImageFormat::Jpeg,
            ..AppConfig::default()
        };
        assert_eq!(
            cfg.default_filename("2026-12-21_18-05-30"),
            "Pixpaste_2026-12-21_18-05-30.jpg"
        );
        let format = |name: &str| ImageFormat::from_path(std::path::Path::new(name));
        assert_eq!(format("/a/b.PNG"), Some(ImageFormat::Png));
        assert_eq!(format("b.jpeg"), Some(ImageFormat::Jpeg));
        assert_eq!(format("b.tif"), Some(ImageFormat::Tiff));
        assert_eq!(format("b.gif"), None);
        assert_eq!(format("b"), None);
    }

    #[test]
    fn round_trips_json_and_defaults_missing_fields() {
        let cfg = AppConfig::default();
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(cfg, parsed);

        // Partial JSON fills defaults cleanly.
        let partial: AppConfig = serde_json::from_str(r#"{"capture_shortcut":"alt+a"}"#).unwrap();
        assert_eq!(partial.capture_shortcut, "alt+a");
        assert!(partial.detect_visual_regions);
        assert_eq!(partial.image_format, ImageFormat::Png);
    }
}
