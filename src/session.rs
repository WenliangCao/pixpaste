//! One frozen capture: the pixels of every display and the windows on them.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use crate::platform;
use pixpaste_core::mosaic::{BLOCK_POINTS, mosaic, random_seed};
use pixpaste_core::{DisplayInfo, PixelRect, Rect2f, RgbaImage, VisualEdgeIndex, WindowCandidate};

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

    /// A mosaic over `rect`, in points of this display.
    pub fn mosaic(&self, rect: Rect2f) -> Result<Mosaic, String> {
        let pixels = self.info.local_rect_to_pixels(rect);
        let block = (BLOCK_POINTS * self.info.scale_factor).round() as u32;
        Ok(Mosaic {
            id: next_id(),
            rect,
            patch: mosaic(&self.image, pixels, block, random_seed())?,
            pixels,
        })
    }

    /// The pixels of `rect`, in points of this display, with `mosaics` over them. When
    /// `rect` is the frame of `window`, the window is cut out, clear outside its rounded
    /// corners; if that fails, the frozen pixels are taken as they are.
    pub fn crop(
        &self,
        rect: Rect2f,
        window: Option<u32>,
        mosaics: &[Mosaic],
    ) -> Result<RgbaImage, String> {
        let area = self.info.local_rect_to_pixels(rect);
        let mut image = self.cut(area, window)?;
        // Over the cut-out, which takes the window's edge from a second capture.
        for m in mosaics {
            let at = |m: u32, a: u32| i64::from(m) - i64::from(a);
            image = image.overlaid(&m.patch, at(m.pixels.x, area.x), at(m.pixels.y, area.y));
        }
        Ok(image)
    }

    fn cut(&self, area: PixelRect, window: Option<u32>) -> Result<RgbaImage, String> {
        let frozen = self.image.crop(area)?;
        let Some(window) = window else {
            return Ok(frozen);
        };
        // The screen draws a window's border over its outermost point.
        let edge = self.info.scale_factor.ceil() as u32;
        platform::capture_window(window, frozen.width(), frozen.height())
            .and_then(|alone| frozen.cut_out(&alone, edge))
            .or_else(|e| {
                log::warn!("Window {window} is taken with what is behind it: {e}");
                Ok(frozen)
            })
    }

    /// The pixels of `rect` as a new pin over the place they came from, made as
    /// [`Self::crop`] makes them.
    pub fn pin(
        &self,
        rect: Rect2f,
        window: Option<u32>,
        mosaics: &[Mosaic],
    ) -> Result<PinImageData, String> {
        Ok(PinImageData {
            id: next_id(),
            image: self.crop(rect, window, mosaics)?,
            scale_factor: self.info.scale_factor,
            initial_bounds: self.info.local_to_global_rect(rect),
        })
    }
}

/// An area of a frozen display covered with a mosaic, as it shows and as it is copied.
#[derive(Clone)]
pub struct Mosaic {
    pub id: u64,
    /// In points of the display.
    pub rect: Rect2f,
    pub pixels: PixelRect,
    pub patch: RgbaImage,
}

impl PartialEq for Mosaic {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// A frozen capture. The overlay windows own it, so closing them frees it.
pub struct CaptureSession {
    pub id: u64,
    pub displays: Vec<Arc<CapturedDisplay>>,
    /// The windows on the screen when captured, front to back in global points.
    pub windows: Arc<[WindowCandidate]>,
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
        let started = Instant::now();
        let frozen = platform::freeze_displays()?;
        let bounds = frozen.display_bounds();
        // Enumerate windows (~0.35 ms warm) concurrently with pixel readback so windows are
        // ready on the very first frame with zero added latency.
        let (displays, windows) = std::thread::scope(|scope| {
            let win_job = scope.spawn(|| platform::list_windows(&bounds));
            let displays = frozen.into_displays();
            let windows = win_job.join().unwrap_or_else(|_| Ok(Vec::new()));
            (displays, windows)
        });
        let windows = match windows {
            Ok(w) => w,
            Err(e) => {
                log::warn!("Windows are not suggested: {e}");
                Vec::new()
            }
        };
        let session = Self::new(displays?, windows);
        if visual_regions {
            for display in &session.displays {
                let display = Arc::clone(display);
                spawn_worker("pixpaste-edges", move || {
                    display.build_visual_index();
                });
            }
        }
        log::info!(
            "Capture #{}: {} display(s), {} window(s) in {:.1} ms",
            session.id,
            session.displays.len(),
            session.windows.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        Ok(session)
    }

    pub fn new(displays: Vec<CapturedDisplay>, windows: Vec<WindowCandidate>) -> Self {
        Self {
            id: next_id(),
            displays: displays.into_iter().map(Arc::new).collect(),
            windows: windows.into(),
        }
    }
}

/// Runs `job` on a thread of its own. Without it, less is suggested to select, no more.
fn spawn_worker(name: &str, job: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(job) {
        log::warn!("{name} did not start: {e}");
    }
}

/// Where captures are saved until the user picks a directory.
pub fn default_save_dir() -> PathBuf {
    std::env::var_os("HOME").map_or_else(
        || PathBuf::from("."),
        |home| PathBuf::from(home).join("Desktop"),
    )
}
