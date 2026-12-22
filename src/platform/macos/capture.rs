//! Freezes every display through ScreenCaptureKit (macOS 14 and later).
//!
//! On macOS 15.2+ each display is captured directly via `SCScreenshotManager::capture_image_in_rect`,
//! which preserves window shadows and requires no `SCShareableContent` round-trip. Display frames
//! come from `NSScreen` + `CGDisplayBounds` in < 0.1 ms with zero `xcap` dependency.
//! On macOS 14–15.1, capture falls back to `SCShareableContent` + `SCContentFilter`.

use std::sync::{Arc, Mutex, PoisonError, mpsc};

use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_core_graphics::{CGDisplayBounds, CGMainDisplayID};
use objc2_foundation::{NSNumber, ns_string};
use pixpaste_core::{DisplayInfo, Rect2f, RgbaImage};
use screencapturekit::CGImage;
use screencapturekit::cg::CGRect;
use screencapturekit::screenshot_manager::{CGImageExt, SCScreenshotManager};
use screencapturekit::shareable_content::{SCDisplay, SCShareableContent};
use screencapturekit::stream::configuration::{SCStreamConfiguration, color_space};
use screencapturekit::stream::content_filter::SCContentFilter;

use crate::session::CapturedDisplay;

/// The window `window_id` alone, `width` x `height` pixels, without its shadow and with
/// whatever is behind it left clear. Fails if the window is gone or the size differs.
pub fn capture_window(window_id: u32, width: u32, height: u32) -> Result<RgbaImage, String> {
    let content = SCShareableContent::create()
        .with_on_screen_windows_only(true)
        .get()
        .map_err(|e| e.to_string())?;
    let window = content
        .windows()
        .into_iter()
        .find(|w| w.window_id() == window_id)
        .ok_or_else(|| format!("window {window_id} is no longer on screen"))?;
    let filter = SCContentFilter::create()
        .with_window(&window)
        .build()
        .map_err(|e| e.to_string())?;
    let config = SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_shows_cursor(false)
        .with_ignores_shadows_single_window(true)
        .map_err(|e| e.to_string())?;
    let image = SCScreenshotManager::capture_image(&filter, &config).map_err(|e| e.to_string())?;
    let size = (image.width() as u32, image.height() as u32);
    if size != (width, height) {
        return Err(format!(
            "the window came as {}x{}, not {width}x{height}",
            size.0, size.1
        ));
    }
    // Core Graphics draws it premultiplied.
    RgbaImage::from_premultiplied(width, height, image.rgba_data().map_err(|e| e.to_string())?)
}

/// Geometry of an active display read instantaneously from AppKit / CoreGraphics.
#[derive(Debug, Clone)]
struct ScreenDescriptor {
    id: u32,
    name: String,
    bounds: Rect2f,
    scale_factor: f64,
    is_primary: bool,
}

/// Queries active displays via `NSScreen` + `CGDisplayBounds`, primary display first.
fn active_screens() -> Vec<ScreenDescriptor> {
    let read = |mtm: MainThreadMarker| {
        let primary_id = CGMainDisplayID();
        let screens = NSScreen::screens(mtm);
        let mut list = Vec::with_capacity(screens.len());
        for (index, screen) in screens.iter().enumerate() {
            let desc = screen.deviceDescription();
            let Some(num) = desc
                .objectForKey(ns_string!("NSScreenNumber"))
                .and_then(|v| v.downcast::<NSNumber>().ok())
            else {
                continue;
            };
            let id = num.unsignedIntValue();
            let rect = CGDisplayBounds(id);
            if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
                continue;
            }
            let is_primary = id == primary_id;
            let raw_name = screen.localizedName().to_string();
            let name = if !raw_name.is_empty() {
                raw_name
            } else if is_primary {
                "Main Display".to_owned()
            } else {
                format!("Display {}", index + 1)
            };
            list.push(ScreenDescriptor {
                id,
                name,
                bounds: Rect2f::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.width,
                    rect.size.height,
                ),
                scale_factor: screen.backingScaleFactor().max(1.0),
                is_primary,
            });
        }
        list.sort_by_key(|s| !s.is_primary);
        list
    };

    if let Some(mtm) = MainThreadMarker::new() {
        read(mtm)
    } else {
        let mut out = Vec::new();
        DispatchQueue::main().exec_sync(|| {
            if let Some(mtm) = MainThreadMarker::new() {
                out = read(mtm);
            }
        });
        out
    }
}

/// Cached `SCDisplay` list for the macOS < 15.2 fallback path (`freeze_with_filter`).
static FALLBACK_DISPLAYS: Mutex<Option<Arc<[SCDisplay]>>> = Mutex::new(None);

fn fallback_sc_display(display_id: u32) -> Result<SCDisplay, String> {
    let find = |list: &[SCDisplay]| list.iter().find(|d| d.display_id() == display_id).cloned();
    {
        let guard = FALLBACK_DISPLAYS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = guard.as_deref().and_then(find) {
            return Ok(found);
        }
    }
    let content = SCShareableContent::get().map_err(|e| e.to_string())?;
    let displays: Arc<[SCDisplay]> = content.displays().into();
    let found = find(&displays)
        .ok_or_else(|| format!("display {display_id} not found in SCShareableContent"))?;
    *FALLBACK_DISPLAYS
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(displays);
    Ok(found)
}

/// Warms system services ahead of the first capture.
pub fn prepare_capture() {
    super::windows::warm_window_list();
}

/// Pictures of every display, taken at the same time, the primary one first.
pub struct Frozen(Vec<(DisplayInfo, CGImage)>);

impl Frozen {
    /// Global logical bounds of every captured display.
    pub fn display_bounds(&self) -> Vec<Rect2f> {
        self.0.iter().map(|(info, _)| info.bounds).collect()
    }

    /// Reads the pixels out of the pictures.
    pub fn into_displays(self) -> Result<Vec<CapturedDisplay>, String> {
        at_once(self.0.into_iter().map(|(info, image)| {
            move || {
                // The order they are in already, which is the quickest to read.
                let pixels = image.bgra_data().map_err(|e| e.to_string())?;
                let image = RgbaImage::from_bgra(info.pixel_width, info.pixel_height, pixels)?;
                Ok(CapturedDisplay::new(info, image))
            }
        }))
    }
}

pub fn freeze_displays() -> Result<Frozen, String> {
    let screens = active_screens();
    if screens.is_empty() {
        return Err("no active displays detected".to_owned());
    }
    at_once(
        screens
            .into_iter()
            .enumerate()
            .map(|(index, screen)| move || freeze_display(index, screen)),
    )
    .map(Frozen)
}

/// Runs `jobs` at the same time and waits for them all. The user waits too, so they have
/// the priority for that, which goes along to the system services they call.
fn at_once<T: Send + 'static, F: FnOnce() -> Result<T, String> + Send + 'static>(
    jobs: impl Iterator<Item = F>,
) -> Result<Vec<T>, String> {
    let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
        DispatchQoS::UserInteractive,
    ));
    let running: Vec<_> = jobs
        .map(|job| {
            let (done, result) = mpsc::channel();
            queue.exec_async(move || {
                let _ = done.send(job());
            });
            result
        })
        .collect();
    running
        .into_iter()
        .map(|r| {
            r.recv()
                .unwrap_or_else(|_| Err("the capture stopped unexpectedly".to_owned()))
        })
        .collect()
}

fn freeze_display(
    index: usize,
    screen: ScreenDescriptor,
) -> Result<(DisplayInfo, CGImage), String> {
    let frame = CGRect::new(
        screen.bounds.x,
        screen.bounds.y,
        screen.bounds.width,
        screen.bounds.height,
    );
    // As the screen shows it: a content filter leaves the shadows of windows out, whatever
    // `ignoreShadowsDisplay` says, so overlapping windows run together. It is slower too.
    let image = SCScreenshotManager::capture_image_in_rect(frame).or_else(|e| {
        log::info!("Capturing display {} without shadows: {e}", index + 1);
        let sc_display = fallback_sc_display(screen.id)?;
        freeze_with_filter(&sc_display)
    })?;
    let scale = (image.width() as f64 / screen.bounds.width).max(screen.scale_factor);

    let info = DisplayInfo {
        id: screen.id,
        name: screen.name,
        bounds: screen.bounds,
        scale_factor: scale,
        pixel_width: image.width() as u32,
        pixel_height: image.height() as u32,
        is_primary: screen.is_primary,
    };
    Ok((info, image))
}

/// The picture of `display` before macOS 15.2.
fn freeze_with_filter(display: &SCDisplay) -> Result<CGImage, String> {
    let filter = SCContentFilter::create()
        .with_display(display)
        .with_excluding_windows(&[])
        .build()
        .map_err(|e| e.to_string())?;
    let size = display.frame().size;
    let scale = f64::from(filter.point_pixel_scale()).max(1.0);
    let pixels = |points: f64| (points * scale).round() as u32;
    let config = SCStreamConfiguration::new()
        .with_width(pixels(size.width))
        .with_height(pixels(size.height))
        .with_shows_cursor(false)
        // Whatever the display's own color space is; converting the image later is slower.
        .with_color_space_name(color_space::SRGB)
        .map_err(|e| e.to_string())?;
    SCScreenshotManager::capture_image(&filter, &config).map_err(|e| e.to_string())
}
