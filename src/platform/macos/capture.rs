//! Freezes every display through ScreenCaptureKit (macOS 14 and later).
//!
//! On macOS 15.2+ each display is captured directly via `SCScreenshotManager::capture_image_in_rect`,
//! which preserves window shadows and requires no `SCShareableContent` round-trip. Display frames
//! come directly from CoreGraphics (`CGDisplay::active_displays` / `CGDisplay::bounds`) on any
//! thread without touching the AppKit main thread or `xcap`.
//! On macOS 14–15.1, capture falls back to `SCShareableContent` + `SCContentFilter`.

use std::sync::mpsc;

use apple_cf::cg::CGContext;
use core_graphics::display::{CGDisplay, kCGNullDirectDisplayID};
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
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
    let gone = || format!("window {window_id} is no longer on screen");
    // Asked of the window server first, which answers at once: ScreenCaptureKit takes long
    // to describe the screen, up to 30 s when the system is busy, and the user waits.
    if !super::windows::is_on_screen(window_id)? {
        return Err(gone());
    }
    let content = SCShareableContent::create()
        .with_on_screen_windows_only(true)
        .get()
        .map_err(|e| e.to_string())?;
    let window = content
        .windows()
        .into_iter()
        .find(|w| w.window_id() == window_id)
        .ok_or_else(gone)?;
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

/// Geometry of an active drawable display read directly from CoreGraphics on any thread.
#[derive(Debug, Clone, PartialEq)]
struct ScreenDescriptor {
    id: u32,
    bounds: Rect2f,
    is_primary: bool,
    mirrors_display: u32,
}

/// Filters out secondary mirrored displays and empty frames, placing the primary display first.
fn select_drawable_displays(screens: Vec<ScreenDescriptor>) -> Vec<ScreenDescriptor> {
    let mut list: Vec<ScreenDescriptor> = screens
        .into_iter()
        .filter(|s| {
            s.mirrors_display == kCGNullDirectDisplayID
                && s.bounds.width > 0.0
                && s.bounds.height > 0.0
        })
        .collect();
    list.sort_by_key(|s| !s.is_primary);
    list
}

/// Queries active drawable displays via CoreGraphics (`CGGetActiveDisplayList` /
/// `CGDisplayBounds`), safe to call from any thread without hopping to the AppKit main queue.
fn active_screens() -> Result<Vec<ScreenDescriptor>, String> {
    let ids = CGDisplay::active_displays()
        .map_err(|err| format!("CGGetActiveDisplayList failed with code {err}"))?;
    let raw = ids
        .into_iter()
        .map(|id| {
            let display = CGDisplay::new(id);
            let rect = display.bounds();
            ScreenDescriptor {
                id,
                bounds: Rect2f::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.width,
                    rect.size.height,
                ),
                is_primary: display.is_main(),
                mirrors_display: display.mirrors_display(),
            }
        })
        .collect();
    Ok(select_drawable_displays(raw))
}

fn fallback_sc_display(display_id: u32) -> Result<SCDisplay, String> {
    let content = SCShareableContent::get().map_err(|e| e.to_string())?;
    content
        .displays()
        .into_iter()
        .find(|d| d.display_id() == display_id)
        .ok_or_else(|| format!("display {display_id} not found in SCShareableContent"))
}

/// Warms both the CoreGraphics window-list IPC path and ScreenCaptureKit ahead of the first
/// capture, without holding any locks that could block an immediate capture.
pub fn prepare_capture() {
    super::windows::warm_window_list();
    if let Err(e) = SCShareableContent::get() {
        log::warn!("ScreenCaptureKit prewarm failed: {e}");
    }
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
                let image = read_pixels(&image)?;
                Ok(CapturedDisplay::new(info, image))
            }
        }))
    }
}

/// The pixels of `image` in sRGB. Core Graphics converts the colors on the core that asks,
/// which takes one core 15 ms or more for a display, so all of them ask, each for a strip.
fn read_pixels(image: &CGImage) -> Result<RgbaImage, String> {
    let (width, height) = (image.width(), image.height());
    RgbaImage::draw(width as u32, height as u32, |first, strip| {
        let rows = strip.len() / (width * 4);
        let context = CGContext::new_premultiplied_last(width, rows).map_err(|e| e.to_string())?;
        // Its origin is the bottom left corner. What lies outside is not converted.
        let below = height - first as usize - rows;
        context.draw_image(0.0, -(below as f64), width as f64, height as f64, image);
        let drawn = context
            .snapshot_to_image()
            .ok_or("Core Graphics did not draw the picture")?;
        drawn.rgba_data_into(strip).map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn freeze_displays() -> Result<Frozen, String> {
    let screens = active_screens()?;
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
    let scale = (image.width() as f64 / screen.bounds.width).max(1.0);

    let info = DisplayInfo {
        id: screen.id,
        name: if screen.is_primary {
            "Main Display".to_owned()
        } else {
            format!("Display {}", index + 1)
        },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_mirrored_displays_and_puts_primary_first() {
        let screens = vec![
            ScreenDescriptor {
                id: 2,
                bounds: Rect2f::new(-1920.0, 0.0, 1920.0, 1080.0),
                is_primary: false,
                mirrors_display: kCGNullDirectDisplayID,
            },
            ScreenDescriptor {
                id: 3,
                bounds: Rect2f::new(0.0, 0.0, 1470.0, 956.0),
                is_primary: false,
                mirrors_display: 1, // secondary mirrored display -> must be skipped
            },
            ScreenDescriptor {
                id: 1,
                bounds: Rect2f::new(0.0, 0.0, 1470.0, 956.0),
                is_primary: true,
                mirrors_display: kCGNullDirectDisplayID,
            },
        ];
        let ids: Vec<u32> = select_drawable_displays(screens)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, [1, 2]);
    }

    #[test]
    fn active_screens_works_off_main_thread_and_matches_cg_main_display() {
        // Run explicitly on a worker thread to prove no main-thread dispatch is needed.
        let screens = std::thread::spawn(active_screens)
            .join()
            .expect("worker thread should not panic")
            .expect("CGDisplay::active_displays should succeed");
        assert!(!screens.is_empty());
        let main = CGDisplay::main();
        let main_bounds = main.bounds();
        assert_eq!(screens[0].id, main.id);
        assert!(screens[0].is_primary);
        assert_eq!(screens[0].bounds.x, main_bounds.origin.x);
        assert_eq!(screens[0].bounds.y, main_bounds.origin.y);
        assert_eq!(screens[0].bounds.width, main_bounds.size.width);
        assert_eq!(screens[0].bounds.height, main_bounds.size.height);
    }
}
