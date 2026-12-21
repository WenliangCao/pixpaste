//! Cross-platform trait contracts for future Windows & Linux backends.
//!
//! Phase 1 implements these capabilities natively on macOS in `src/platform/macos/`.
//! Keeping these traits in `pixpaste-core` ensures the capture workflow, smart detection,
//! and pinning state machine stay cleanly decoupled from OS-specific APIs.

use crate::config::ImageFormat;
use crate::detect::WindowCandidate;
use crate::geometry::{DisplayInfo, PixelRect, Point2f, Rect2f};

/// System permission status relevant to screen capture & smart element detection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PermissionStatus {
    /// Required to capture other applications' windows and desktop pixels.
    pub screen_recording: bool,
    /// Optional; unlocks OS Accessibility UI sub-element detection (Tier 2).
    pub accessibility: bool,
}

/// Result metrics recorded for each capture session (used for telemetry & benchmarks).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CaptureMetrics {
    pub display_count: usize,
    pub capture_ms: f64,
    pub window_enum_ms: f64,
    pub visual_index_ms: f64,
}

/// Abstract platform image handle for cross-platform export/clipboard pipelines.
pub trait PlatformImage {
    fn pixel_width(&self) -> u32;
    fn pixel_height(&self) -> u32;
    fn scale_factor(&self) -> f64;
    fn crop(&self, rect: PixelRect) -> Result<Self, String>
    where
        Self: Sized;
    fn encode(&self, format: ImageFormat, jpeg_quality: u8) -> Result<Vec<u8>, String>;
}

/// Abstract platform capture & OS integration contract.
pub trait PlatformBackend {
    type Image: PlatformImage;

    fn permissions(&self) -> PermissionStatus;
    fn capture_all_displays(&self) -> Result<Vec<(DisplayInfo, Self::Image)>, String>;
    fn enumerate_windows(&self) -> Vec<WindowCandidate>;
    fn accessibility_elements_at(&self, global_pos: Point2f) -> Vec<(Rect2f, Option<String>)>;
    fn copy_image_to_clipboard(&self, image: &Self::Image) -> Result<(), String>;
    fn copy_text_to_clipboard(&self, text: &str) -> Result<(), String>;
}
