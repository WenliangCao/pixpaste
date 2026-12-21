//! Freezes every display through ScreenCaptureKit (macOS 14 and later).

use pixpaste_core::{DisplayInfo, Rect2f, RgbaImage};
use screencapturekit::screenshot_manager::{CGImageExt, SCScreenshotManager};
use screencapturekit::shareable_content::{SCDisplay, SCShareableContent};
use screencapturekit::stream::configuration::SCStreamConfiguration;
use screencapturekit::stream::content_filter::SCContentFilter;

use crate::session::CapturedDisplay;

/// Freezes the displays of `content` at the same time, the primary one first.
pub fn capture_displays(content: &SCShareableContent) -> Result<Vec<CapturedDisplay>, String> {
    let mut displays = content.displays();
    if displays.is_empty() {
        return Err("no active displays detected".to_owned());
    }
    // The primary display holds the origin of the global coordinates.
    displays.sort_by_key(|d| !is_primary(d));

    std::thread::scope(|scope| {
        let captures: Vec<_> = displays
            .iter()
            .enumerate()
            .map(|(index, display)| scope.spawn(move || capture_display(index, display)))
            .collect();
        captures
            .into_iter()
            .map(|c| {
                c.join()
                    .unwrap_or_else(|_| Err("the capture stopped unexpectedly".to_owned()))
            })
            .collect()
    })
}

fn is_primary(display: &SCDisplay) -> bool {
    let origin = display.frame().origin;
    origin.x == 0.0 && origin.y == 0.0
}

fn capture_display(index: usize, display: &SCDisplay) -> Result<CapturedDisplay, String> {
    let filter = SCContentFilter::create()
        .with_display(display)
        .with_excluding_windows(&[])
        .build()
        .map_err(|e| e.to_string())?;
    let frame = display.frame();
    let scale = f64::from(filter.point_pixel_scale()).max(1.0);
    let pixels = |points: f64| (points * scale).round() as u32;
    let config = SCStreamConfiguration::new()
        .with_width(pixels(frame.size.width))
        .with_height(pixels(frame.size.height))
        .with_shows_cursor(false);

    // The pixels come in sRGB, whatever the display's own color space is.
    let image = SCScreenshotManager::capture_image(&filter, &config).map_err(|e| e.to_string())?;
    let (width, height) = (image.width() as u32, image.height() as u32);
    let rgba = image.rgba_data().map_err(|e| e.to_string())?;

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
        pixel_width: width,
        pixel_height: height,
        is_primary,
    };
    Ok(CapturedDisplay::new(
        info,
        RgbaImage::new(width, height, rgba)?,
    ))
}
