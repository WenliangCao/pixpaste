//! Native macOS Screen Recording & Accessibility permission checks + System Settings deep links.

use axuielement::{is_process_trusted, is_process_trusted_with_prompt};
use objc2_app_kit::NSWorkspace;
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSString, NSURL};
use pixpaste_core::platform::PermissionStatus;

/// Non-intrusive check of Screen Recording and Accessibility permissions.
pub fn check_permissions() -> PermissionStatus {
    let screen_recording = CGPreflightScreenCaptureAccess();
    let accessibility = is_process_trusted();
    PermissionStatus {
        screen_recording,
        accessibility,
    }
}

/// Trigger the system Screen Recording permission prompt (if not yet granted).
pub fn request_screen_recording() -> bool {
    CGRequestScreenCaptureAccess()
}

/// Trigger the system Accessibility permission prompt (if not yet granted).
pub fn request_accessibility_prompt() -> bool {
    is_process_trusted_with_prompt()
}

/// Open macOS System Settings directly to the Screen Recording privacy pane.
pub fn open_screen_recording_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
}

/// Open macOS System Settings directly to the Accessibility privacy pane.
pub fn open_accessibility_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
}

fn open_url(raw: &str) {
    let ns_str = NSString::from_str(raw);
    if let Some(url) = NSURL::URLWithString(&ns_str) {
        let workspace = NSWorkspace::sharedWorkspace();
        workspace.openURL(&url);
    }
}
