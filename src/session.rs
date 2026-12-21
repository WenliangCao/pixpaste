//! One frozen capture: the pixels of every display and the windows on them.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use pixpaste_core::platform::CaptureMetrics;
use pixpaste_core::{DisplayInfo, Rect2f, RgbaImage, VisualEdgeIndex, WindowCandidate};

use crate::platform;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// One frozen display.
pub struct CapturedDisplay {
    pub info: DisplayInfo,
    pub image: RgbaImage,
    visual_index: OnceLock<Arc<VisualEdgeIndex>>,
}

impl CapturedDisplay {
    /// `info` takes its pixel size and scale from `image`.
    pub fn new(mut info: DisplayInfo, image: RgbaImage) -> Self {
        info.pixel_width = image.width();
        info.pixel_height = image.height();
        if info.bounds.width > 0.0 {
            info.scale_factor = (f64::from(image.width()) / info.bounds.width).max(1.0);
        }
        Self {
            info,
            image,
            visual_index: OnceLock::new(),
        }
    }

    /// The index of visual edges, built the first time.
    pub fn build_visual_index(&self) -> &Arc<VisualEdgeIndex> {
        self.visual_index.get_or_init(|| {
            Arc::new(VisualEdgeIndex::build(
                &self.image.as_buffer(),
                self.info.scale_factor,
            ))
        })
    }

    /// The index of visual edges, if it is built.
    pub fn visual_index(&self) -> Option<&Arc<VisualEdgeIndex>> {
        self.visual_index.get()
    }

    /// The pixels of `rect`, in points of this display.
    pub fn crop(&self, rect: Rect2f) -> Result<RgbaImage, String> {
        self.image.crop(self.info.local_rect_to_pixels(rect))
    }

    /// The pixels of `rect` as a new pin over the place they came from.
    pub fn pin(&self, rect: Rect2f) -> Result<PinImageData, String> {
        Ok(PinImageData {
            id: next_id(),
            image: self.crop(rect)?,
            scale_factor: self.info.scale_factor,
            initial_bounds: self.info.local_to_global_rect(rect),
        })
    }
}

/// A frozen capture. The overlay windows own it, so closing them frees it.
pub struct CaptureSession {
    pub id: u64,
    pub displays: Vec<Arc<CapturedDisplay>>,
    /// Front to back, in global points.
    pub windows: Vec<WindowCandidate>,
    pub metrics: CaptureMetrics,
}

/// One floating pinned image. Its window owns it, so closing the pin frees it.
#[derive(Clone)]
pub struct PinImageData {
    pub id: u64,
    pub image: RgbaImage,
    pub scale_factor: f64,
    /// Where it was captured, in global points.
    pub initial_bounds: Rect2f,
}

impl CaptureSession {
    /// Freezes every display. With `visual_regions`, their edge indexes are built in the
    /// background, so the overlay shows without waiting for them.
    pub fn capture(visual_regions: bool) -> Result<Self, String> {
        let platform::Screens {
            displays,
            windows,
            metrics,
        } = platform::capture_screens()?;
        let session = Self::new(displays, windows, metrics);
        if visual_regions {
            for display in &session.displays {
                let display = Arc::clone(display);
                // Without the thread, regions are only not suggested.
                if let Err(e) = std::thread::Builder::new()
                    .name("pixpaste-edges".into())
                    .spawn(move || {
                        display.build_visual_index();
                    })
                {
                    log::warn!("Visual regions are unavailable: {e}");
                }
            }
        }
        log::info!(
            "Capture #{}: {} display(s) in {:.1} ms, windows in {:.1} ms",
            session.id,
            session.displays.len(),
            session.metrics.capture_ms,
            session.metrics.window_enum_ms
        );
        Ok(session)
    }

    pub fn new(
        displays: Vec<CapturedDisplay>,
        windows: Vec<WindowCandidate>,
        metrics: CaptureMetrics,
    ) -> Self {
        Self {
            id: next_id(),
            displays: displays.into_iter().map(Arc::new).collect(),
            windows,
            metrics,
        }
    }
}

/// Where captures are saved until the user picks a directory.
pub fn default_save_dir() -> PathBuf {
    std::env::var_os("HOME").map_or_else(
        || PathBuf::from("."),
        |home| PathBuf::from(home).join("Desktop"),
    )
}
