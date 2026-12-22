//! Freezes every display through ScreenCaptureKit (macOS 14 and later).

use std::sync::{Arc, Mutex, PoisonError, mpsc};

use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use pixpaste_core::{DisplayInfo, Rect2f, RgbaImage};
use screencapturekit::CGImage;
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

/// The displays as they were when last asked for. ScreenCaptureKit takes tens of
/// milliseconds to describe them, which a capture need not wait for while they stay the same.
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

#[derive(Clone)]
struct Known {
    layout: Vec<DisplayLayout>,
    /// The primary one first.
    displays: Arc<[SCDisplay]>,
}

/// Id, origin, size in points and scale, from the window server at once.
type DisplayLayout = (u32, i32, i32, u32, u32, f32);

fn current_layout() -> Result<Vec<DisplayLayout>, String> {
    let layout = |m: &xcap::Monitor| {
        Ok((
            m.id()?,
            m.x()?,
            m.y()?,
            m.width()?,
            m.height()?,
            m.scale_factor()?,
        ))
    };
    xcap::Monitor::all()
        .and_then(|monitors| monitors.iter().map(layout).collect())
        .map_err(|e: xcap::XCapError| e.to_string())
}

/// The displays to capture, from [`KNOWN`] if nothing about them changed.
fn displays() -> Result<Arc<[SCDisplay]>, String> {
    let layout = current_layout()?;
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = known.as_ref().filter(|k| k.layout == layout) {
        return Ok(Arc::clone(&known.displays));
    }
    let content = SCShareableContent::get().map_err(|e| e.to_string())?;
    let mut displays = content.displays();
    if displays.is_empty() {
        return Err("no active displays detected".to_owned());
    }
    // The primary display holds the origin of the global coordinates.
    displays.sort_by_key(|d| !is_primary(d));
    let displays: Arc<[SCDisplay]> = displays.into();
    *known = Some(Known {
        layout,
        displays: Arc::clone(&displays),
    });
    Ok(displays)
}

/// Looks the displays up ahead of the first capture. Needs the screen recording permission.
pub fn prepare_capture() {
    if let Err(e) = displays() {
        log::warn!("The displays are not known yet: {e}");
    }
}

/// Pictures of every display, taken at the same time, the primary one first.
pub struct Frozen(Vec<(DisplayInfo, CGImage)>);

pub fn freeze_displays() -> Result<Frozen, String> {
    let freeze = |displays: Arc<[SCDisplay]>| {
        at_once((0..displays.len()).map(|index| {
            let displays = Arc::clone(&displays);
            move || freeze_display(index, &displays[index])
        }))
        .map(Frozen)
    };
    freeze(displays()?).or_else(|e| {
        log::warn!("Looking the displays up again: {e}");
        *KNOWN.lock().unwrap_or_else(PoisonError::into_inner) = None;
        freeze(displays()?)
    })
}

impl Frozen {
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

fn is_primary(display: &SCDisplay) -> bool {
    let origin = display.frame().origin;
    origin.x == 0.0 && origin.y == 0.0
}

fn freeze_display(index: usize, display: &SCDisplay) -> Result<(DisplayInfo, CGImage), String> {
    let frame = display.frame();
    // As the screen shows it: a content filter leaves the shadows of windows out, whatever
    // `ignoreShadowsDisplay` says, so overlapping windows run together. It is slower too.
    let image = SCScreenshotManager::capture_image_in_rect(frame).or_else(|e| {
        log::info!("Capturing display {} without shadows: {e}", index + 1);
        freeze_with_filter(display)
    })?;
    let scale = (image.width() as f64 / frame.size.width).max(1.0);

    let is_primary = is_primary(display);
    let info = DisplayInfo {
        id: display.display_id(),
        name: if is_primary {
            "Main Display".to_owned()
        } else {
            format!("Display {}", index + 1)
        },
        bounds: Rect2f::new(
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
        ),
        scale_factor: scale,
        pixel_width: image.width() as u32,
        pixel_height: image.height() as u32,
        is_primary,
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
