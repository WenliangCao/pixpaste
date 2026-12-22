//! Facts a platform backend reports to the app.

/// System permission status relevant to screen capture & smart element detection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PermissionStatus {
    /// Required to capture other applications' windows and desktop pixels.
    pub screen_recording: bool,
    /// Optional; unlocks OS Accessibility UI sub-element detection (Tier 2).
    pub accessibility: bool,
}
