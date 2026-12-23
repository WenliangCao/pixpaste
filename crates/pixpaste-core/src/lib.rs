//! Platform-independent core engine for Pixpaste.
//!
//! Contains multi-display DPI geometry, the interactive selection state machine,
//! pixel color sampling, 3-tier smart region detection (window occlusion + AX
//! hierarchy + visual boundary detector), configuration schema,
//! and cross-platform trait contracts.

pub mod color;
pub mod config;
pub mod detect;
mod encode;
pub mod geometry;
pub mod image;
pub mod mosaic;
pub mod overlay;
pub mod parallel;
pub mod pin;
pub mod platform;
pub mod selection;

pub use color::{ColorFormat, MagnifierGrid, RgbColor};
pub use config::{AppConfig, ImageFormat, SaveBehavior};
pub use detect::{
    CandidateSource, DetectionCandidate, DetectionConfig, DisplayDetector, PixelBufferRef,
    PixelFormat, VisualEdgeIndex, WindowCandidate,
};
pub use geometry::{DisplayInfo, PixelRect, Point2f, Rect2f, Size2f};
pub use image::RgbaImage;
pub use overlay::OverlayState;
pub use selection::{CursorHint, ResizeHandle, SelectionAction, SelectionMode, SelectionState};
