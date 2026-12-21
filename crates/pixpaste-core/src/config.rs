//! Versioned persistent application configuration for Pixpaste.

use serde::{Deserialize, Serialize};

use crate::detect::DetectionConfig;

/// Output image file format for local saves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    /// Lossless PNG with ICC color profile & Retina DPI metadata (default).
    #[default]
    Png,
    /// High-quality JPEG.
    Jpeg,
    /// Lossless TIFF.
    Tiff,
}

impl ImageFormat {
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
            Self::Png => "PNG (无损)",
            Self::Jpeg => "JPEG (高质量)",
            Self::Tiff => "TIFF (无损)",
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

    /// Generate a deterministic timestamped default filename (e.g. `Pixpaste_20261221_180530.png`).
    pub fn default_filename(&self, timestamp_str: &str) -> String {
        format!("Pixpaste_{timestamp_str}.{}", self.image_format.extension())
    }
}

/// Curated, ergonomic macOS global shortcut presets.
pub const SHORTCUT_PRESETS: &[(&str, &str)] = &[
    ("f1", "F1 (Snipaste 默认)"),
    ("alt+a", "⌥A (Option + A)"),
    ("mod+shift+1", "⌘⇧1"),
    ("mod+shift+a", "⌘⇧A"),
    ("ctrl+shift+a", "⌃⇧A"),
    ("f2", "F2"),
];

#[cfg(test)]
mod tests {
    use super::*;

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
