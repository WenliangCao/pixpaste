//! Platform backend dispatch.
//!
//! Phase 1 implements the full native macOS engine (`ScreenCaptureKit`,
//! `CoreGraphics`, `ImageIO`, `Accessibility`, `AppKit` / `CoreAnimation`).
//! Non-macOS targets compile cleanly against a lightweight stub so headless
//! UI tests and future Windows/Linux backends stay decoupled.

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(not(target_os = "macos"))]
pub mod stub;

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
pub use stub::*;
