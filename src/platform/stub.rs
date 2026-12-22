//! Systems without a capture backend yet.

use std::sync::Arc;

use pixpaste_core::platform::PermissionStatus;
use pixpaste_core::{Point2f, Rect2f, RgbaImage, WindowCandidate};

use crate::session::CapturedDisplay;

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

pub fn prepare_capture() {}

/// Never made: there is no capture backend.
pub struct Frozen(std::convert::Infallible);

pub fn freeze_displays() -> Result<Frozen, String> {
    Err("Screen capture is only available on macOS for now".into())
}

impl Frozen {
    pub fn display_bounds(&self) -> Vec<Rect2f> {
        match self.0 {}
    }

    pub fn into_displays(self) -> Result<Vec<CapturedDisplay>, String> {
        match self.0 {}
    }
}

pub fn list_windows(_display_bounds: &[Rect2f]) -> Result<Vec<WindowCandidate>, String> {
    Err("The window list is only available on macOS for now".into())
}

pub fn capture_window(_window_id: u32, _width: u32, _height: u32) -> Result<RgbaImage, String> {
    Err("Window capture is only available on macOS for now".into())
}

/// There is no save panel of the app's own: NSH's save dialog is used.
pub fn ask_save_path(
    _title: &str,
    _file_name: &str,
    _directory: &std::path::Path,
    _format: pixpaste_core::config::ImageFormat,
) -> Result<tokio::sync::oneshot::Receiver<Result<Option<std::path::PathBuf>, String>>, String> {
    Err("no save panel of the app's own here".into())
}

pub fn disable_window_animations() {}
pub fn drag_window_under_pointer() {}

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

pub fn write_clipboard_png(_png: Vec<u8>) -> Result<(), String> {
    Err("Direct pasteboard PNG write is macOS-only".into())
}
