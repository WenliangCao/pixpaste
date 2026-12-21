//! Systems without a capture backend yet.

use std::sync::Arc;

use pixpaste_core::platform::PermissionStatus;
use pixpaste_core::{Point2f, Rect2f, RgbaImage};

use super::Screens;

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

pub fn reopen_after_quit() -> Result<(), String> {
    Err("Reopening is only available on macOS for now".into())
}

pub fn capture_screens() -> Result<Screens, String> {
    Err("Screen capture is only available on macOS for now".into())
}

pub fn capture_window(_window_id: u32, _width: u32, _height: u32) -> Result<RgbaImage, String> {
    Err("Window capture is only available on macOS for now".into())
}

pub fn pointer_position() -> Option<Point2f> {
    None
}

/// Never runs: there is no accessibility backend.
pub struct AxProbeWorker(std::convert::Infallible);

impl AxProbeWorker {
    pub fn start(_on_update: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        None
    }

    pub fn request_at(&self, _global: Point2f) {}

    pub fn cached_near(&self, _global: Point2f) -> Vec<(Rect2f, Option<String>)> {
        Vec::new()
    }
}
