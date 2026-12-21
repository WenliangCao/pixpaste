//! Native macOS Screen Recording & Accessibility permission checks + System Settings deep links.

use std::ffi::c_void;

use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::CFDictionary;
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSString, NSURL};
use pixpaste_core::platform::PermissionStatus;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const CFDictionary) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

/// Non-intrusive check of Screen Recording and Accessibility permissions.
pub fn check_permissions() -> PermissionStatus {
    let screen_recording = CGPreflightScreenCaptureAccess();
    let accessibility = unsafe { AXIsProcessTrusted() };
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
    use objc2_core_foundation::{
        CFBoolean, CFDictionary as CfDict, kCFTypeDictionaryKeyCallBacks,
        kCFTypeDictionaryValueCallBacks,
    };
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let true_val: *const c_void =
            std::ptr::from_ref(CFBoolean::new(true)).cast::<c_void>();
        let values = [true_val];
        let dict = CfDict::new(
            None,
            keys.as_ptr().cast_mut(),
            values.as_ptr().cast_mut(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        if let Some(d) = dict {
            AXIsProcessTrustedWithOptions(std::ptr::from_ref(&*d))
        } else {
            AXIsProcessTrusted()
        }
    }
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
