//! macOS backend: screen capture, window list, Accessibility and permissions, all through
//! crates that offer safe interfaces.

mod accessibility;
mod appkit_windows;
mod capture;
mod clipboard;
mod permissions;
mod relaunch;
mod save_panel;
mod windows;

use objc2_core_graphics::CGEvent;
use pixpaste_core::Point2f;

pub use accessibility::AxProbeWorker;
pub use appkit_windows::{disable_window_animations, drag_window_under_pointer};
pub use capture::{Frozen, capture_window, freeze_displays, prepare_capture};
pub use clipboard::write_clipboard_png;
pub use permissions::{
    check_permissions, open_accessibility_settings, open_screen_recording_settings,
    request_accessibility_prompt, request_screen_recording,
};
pub use relaunch::reopen_after_quit;
pub use save_panel::ask_save_path;
pub use windows::list_windows;

/// The pointer in global points, from the top left of the primary display.
pub fn pointer_position() -> Option<Point2f> {
    let event = CGEvent::new(None)?;
    let at = CGEvent::location(Some(&event));
    Some(Point2f::new(at.x, at.y))
}
