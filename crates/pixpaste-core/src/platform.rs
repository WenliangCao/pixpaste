//! Facts a platform backend reports to the app.

/// System permission status relevant to screen capture & smart element detection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PermissionStatus {
    /// Required to capture other applications' windows and desktop pixels.
    pub screen_recording: bool,
    /// Optional; unlocks OS Accessibility UI sub-element detection (Tier 2).
    pub accessibility: bool,
}

/// Result metrics recorded for each capture session (used for telemetry & benchmarks).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CaptureMetrics {
    pub display_count: usize,
    pub capture_ms: f64,
    pub window_enum_ms: f64,
}
