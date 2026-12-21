//! macOS backend: screen capture, window list, Accessibility and permissions, all through
//! crates that offer safe interfaces.

mod accessibility;
mod capture;
mod permissions;
mod relaunch;
mod save_panel;
mod windows;

use std::time::Instant;

use objc2_core_graphics::CGEvent;
use pixpaste_core::Point2f;
use pixpaste_core::platform::CaptureMetrics;
use screencapturekit::shareable_content::SCShareableContent;

pub use accessibility::AxProbeWorker;
pub use capture::capture_window;
pub use permissions::{
    check_permissions, open_accessibility_settings, open_screen_recording_settings,
    request_accessibility_prompt, request_screen_recording,
};
pub use relaunch::reopen_after_quit;
pub use save_panel::ask_save_path;

use super::Screens;

/// Freezes every display and lists the visible windows of other apps.
pub fn capture_screens() -> Result<Screens, String> {
    let started = Instant::now();
    // Two services answer; neither needs to wait for the other.
    let (content, order) = std::thread::scope(|scope| {
        let order = scope.spawn(windows::stacking_order);
        let content = SCShareableContent::create()
            .with_on_screen_windows_only(true)
            .with_exclude_desktop_windows(true)
            .get();
        (content, order.join().unwrap_or_default())
    });
    let content = content.map_err(|e| e.to_string())?;
    let windows = content.snapshot().map_or_else(Vec::new, |snapshot| {
        windows::candidates(&snapshot, &order, std::process::id() as i32)
    });
    let window_enum_ms = started.elapsed().as_secs_f64() * 1000.0;

    let started = Instant::now();
    let displays = capture::capture_displays(&content)?;
    Ok(Screens {
        metrics: CaptureMetrics {
            display_count: displays.len(),
            capture_ms: started.elapsed().as_secs_f64() * 1000.0,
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
