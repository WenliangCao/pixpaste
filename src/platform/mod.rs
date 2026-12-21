//! The system services behind the app. macOS has them; elsewhere a stub lets the app and
//! its headless tests build.

use pixpaste_core::WindowCandidate;
use pixpaste_core::platform::CaptureMetrics;

use crate::session::CapturedDisplay;

/// What a capture reads from the system.
pub struct Screens {
    pub displays: Vec<CapturedDisplay>,
    /// Front to back, in global points.
    pub windows: Vec<WindowCandidate>,
    pub metrics: CaptureMetrics,
}

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
mod stub;
#[cfg(not(target_os = "macos"))]
pub use stub::*;
