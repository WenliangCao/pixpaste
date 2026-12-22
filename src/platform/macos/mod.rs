//! macOS backend: screen capture, window list, Accessibility and permissions, all through
//! crates that offer safe interfaces.

mod accessibility;
mod appkit_windows;
mod capture;
mod permissions;
mod relaunch;
mod save_panel;
mod windows;

use objc2_core_graphics::CGEvent;
use pixpaste_core::{Point2f, WindowCandidate};
use screencapturekit::shareable_content::SCShareableContent;

pub use accessibility::AxProbeWorker;
pub use appkit_windows::{disable_window_animations, drag_window_under_pointer};
pub use capture::{Frozen, capture_window, freeze_displays, prepare_capture};
pub use permissions::{
    check_permissions, open_accessibility_settings, open_screen_recording_settings,
    request_accessibility_prompt, request_screen_recording,
};
pub use relaunch::reopen_after_quit;
pub use save_panel::ask_save_path;

/// The visible windows of other apps, front to back, in global points.
pub fn list_windows() -> Result<Vec<WindowCandidate>, String> {
    let order = windows::stacking_order();
    let content = SCShareableContent::create()
        .with_on_screen_windows_only(true)
        .with_exclude_desktop_windows(true)
        .get()
        .map_err(|e| e.to_string())?;
    Ok(content.snapshot().map_or_else(Vec::new, |snapshot| {
        windows::candidates(&snapshot, &order, std::process::id() as i32)
    }))
}

/// The pointer in global points, from the top left of the primary display.
pub fn pointer_position() -> Option<Point2f> {
    let event = CGEvent::new(None)?;
    let at = CGEvent::location(Some(&event));
    Some(Point2f::new(at.x, at.y))
}
