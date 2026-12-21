//! macOS backend: screen capture, window list, Accessibility and permissions, all through
//! crates that offer safe interfaces.

mod accessibility;
mod capture;
mod permissions;
pub mod windows;

use std::time::Instant;

use objc2_core_graphics::CGEvent;
use pixpaste_core::Point2f;
use pixpaste_core::platform::CaptureMetrics;

pub use accessibility::AxProbeWorker;
pub use permissions::{
    check_permissions, open_accessibility_settings, open_screen_recording_settings,
    request_accessibility_prompt, request_screen_recording,
};

use super::Screens;

/// Freezes every display and lists the visible windows.
pub fn capture_screens() -> Result<Screens, String> {
    let started = Instant::now();
    let windows = windows::enumerate_visible_windows();
    let window_enum_ms = started.elapsed().as_secs_f64() * 1000.0;
    let (displays, capture_ms) = capture::capture_all_displays()?;
    Ok(Screens {
        metrics: CaptureMetrics {
            display_count: displays.len(),
            capture_ms,
            window_enum_ms,
        },
        displays,
        windows,
    })
}

/// The pointer in global points, from the top left of the primary display.
pub fn pointer_position() -> Option<Point2f> {
    let event = CGEvent::new(None)?;
    let at = CGEvent::location(Some(&event));
    Some(Point2f::new(at.x, at.y))
}
