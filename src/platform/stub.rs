//! Non-macOS platform stub so headless tests and cross-platform builds compile cleanly.

use std::path::PathBuf;
use std::sync::Arc;

use pixpaste_core::RgbaImage;
use pixpaste_core::detect::WindowCandidate;
use pixpaste_core::geometry::{DisplayInfo, Rect2f};
use pixpaste_core::platform::{CaptureMetrics, PermissionStatus};

pub struct CapturedDisplay {
    pub info: DisplayInfo,
}

pub struct CaptureSessionData {
    pub id: u64,
    pub displays: Vec<Arc<CapturedDisplay>>,
    pub windows: Vec<WindowCandidate>,
    pub metrics: CaptureMetrics,
}

#[derive(Clone)]
pub struct PinImageData {
    pub id: u64,
    pub image: RgbaImage,
    pub scale_factor: f64,
    pub initial_bounds: Rect2f,
}

pub fn check_permissions() -> PermissionStatus {
    PermissionStatus {
        screen_recording: true,
        accessibility: false,
    }
}

pub fn request_screen_recording() -> bool {
    false
}

pub fn request_accessibility_prompt() -> bool {
    false
}

pub fn open_screen_recording_settings() {}
pub fn open_accessibility_settings() {}

pub fn begin_capture_session(_prewarm_visual: bool) -> Result<Arc<CaptureSessionData>, String> {
    Err("Screen capture backend is currently implemented for macOS".into())
}

pub fn clear_capture_session() {}

pub fn crop_from_session(
    _session_id: u64,
    _display_index: usize,
    _local_rect: Rect2f,
) -> Result<(RgbaImage, DisplayInfo, Rect2f), String> {
    Err("Not available on this platform".into())
}

pub fn create_pin_from_selection(
    _session_id: u64,
    _display_index: usize,
    _local_rect: Rect2f,
) -> Result<PinImageData, String> {
    Err("Not available on this platform".into())
}

pub fn default_save_dir() -> PathBuf {
    PathBuf::from(".")
}
