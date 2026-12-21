//! Native macOS backend: ScreenCaptureKit, CoreGraphics, ImageIO, Accessibility,
//! NSPasteboard, and zero-copy AppKit/CoreAnimation `NativeComponent` views.

pub mod accessibility;
pub mod capture;
pub mod capture_view;
pub mod clipboard;
pub mod image_io;
pub mod permissions;
pub mod pin_view;
pub mod windows;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use pixpaste_core::config::ImageFormat;
use pixpaste_core::detect::WindowCandidate;
use pixpaste_core::geometry::{DisplayInfo, Rect2f};
use pixpaste_core::platform::CaptureMetrics;

pub use capture::{CapturedDisplay, SafeCGImage};
pub use clipboard::{copy_cg_image_to_clipboard, copy_text_to_clipboard};
pub use permissions::{
    check_permissions, open_accessibility_settings, open_screen_recording_settings,
    request_accessibility_prompt, request_screen_recording,
};

/// Active frozen capture session stored in memory ONLY while the overlay is open.
pub struct CaptureSessionData {
    pub id: u64,
    pub displays: Vec<Arc<CapturedDisplay>>,
    pub windows: Vec<WindowCandidate>,
    pub metrics: CaptureMetrics,
}

/// One active floating pinned image stored by ID. Dropped immediately when its pin closes.
#[derive(Clone)]
pub struct PinImageData {
    pub id: u64,
    pub image: SafeCGImage,
    pub scale_factor: f64,
    /// Original global logical frame where the screenshot was captured.
    pub initial_bounds: Rect2f,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_CAPTURE: OnceLock<Mutex<Option<Arc<CaptureSessionData>>>> = OnceLock::new();
static ACTIVE_PINS: OnceLock<Mutex<HashMap<u64, PinImageData>>> = OnceLock::new();

fn capture_slot() -> &'static Mutex<Option<Arc<CaptureSessionData>>> {
    ACTIVE_CAPTURE.get_or_init(|| Mutex::new(None))
}

fn pin_map() -> &'static Mutex<HashMap<u64, PinImageData>> {
    ACTIVE_PINS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Freeze all active displays and enumerate visible windows for a new capture session.
///
/// Spawns background visual-edge integral-table prewarming so capture-to-overlay
/// latency stays minimal while smart visual region detection is ready within ~5 ms.
pub fn begin_capture_session(prewarm_visual: bool) -> Result<Arc<CaptureSessionData>, String> {
    let t_win = Instant::now();
    let windows = windows::enumerate_visible_windows();
    let window_enum_ms = t_win.elapsed().as_secs_f64() * 1000.0;

    let (displays, capture_ms) = capture::capture_all_displays()?;

    // Prewarm visual edge indices in the background so overlay shows immediately!
    if prewarm_visual {
        for d in &displays {
            let d_bg = Arc::clone(d);
            std::thread::Builder::new()
                .name("pixpaste-edge-warm".into())
                .spawn(move || {
                    let _ = d_bg.visual_index();
                })
                .ok();
        }
    }

    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let session = Arc::new(CaptureSessionData {
        id,
        metrics: CaptureMetrics {
            display_count: displays.len(),
            capture_ms,
            window_enum_ms,
            visual_index_ms: 0.0,
        },
        displays,
        windows,
    });

    if let Ok(mut guard) = capture_slot().lock() {
        *guard = Some(Arc::clone(&session));
    }
    log::info!(
        "Capture session #{id}: {} display(s) in {:.1}ms (windows {:.1}ms)",
        session.displays.len(),
        capture_ms,
        window_enum_ms
    );
    Ok(session)
}

/// Look up the active capture session if its ID matches.
pub fn get_capture_session(session_id: u64) -> Option<Arc<CaptureSessionData>> {
    capture_slot()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|s| s.id == session_id)
}

/// Immediately drop the active capture session and all full-screen `CGImage` / `CFData` / SAT buffers!
pub fn clear_capture_session() {
    if let Ok(mut guard) = capture_slot().lock() {
        *guard = None;
    }
}

/// Crop the exact physical pixels for `local_rect` on `display_index` of `session_id`.
pub fn crop_from_session(
    session_id: u64,
    display_index: usize,
    local_rect: Rect2f,
) -> Result<(SafeCGImage, DisplayInfo, Rect2f), String> {
    let session = get_capture_session(session_id)
        .ok_or_else(|| "capture session is no longer active".to_owned())?;
    let disp = session
        .displays
        .get(display_index)
        .ok_or_else(|| "invalid display index".to_owned())?;
    let pixel_rect = disp.info.local_rect_to_pixels(local_rect);
    let cropped = image_io::crop_cg_image(disp.image.as_cg_image(), pixel_rect)?;
    let global_rect = disp.info.local_to_global_rect(local_rect);
    Ok((SafeCGImage(cropped), disp.info.clone(), global_rect))
}

/// Copy a selection from the active capture session to the system clipboard (lossless PNG + TIFF).
pub fn copy_selection(
    session_id: u64,
    display_index: usize,
    local_rect: Rect2f,
) -> Result<(u32, u32), String> {
    let (cropped, info, _) = crop_from_session(session_id, display_index, local_rect)?;
    let dims = (cropped.width(), cropped.height());
    copy_cg_image_to_clipboard(cropped.as_cg_image(), info.scale_factor)?;
    Ok(dims)
}

/// Create a new floating pin from the active capture session and register its cropped `CGImage`.
pub fn create_pin_from_selection(
    session_id: u64,
    display_index: usize,
    local_rect: Rect2f,
) -> Result<PinImageData, String> {
    let (cropped, info, global_rect) = crop_from_session(session_id, display_index, local_rect)?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let pin = PinImageData {
        id,
        image: cropped,
        scale_factor: info.scale_factor,
        initial_bounds: global_rect,
    };
    if let Ok(mut map) = pin_map().lock() {
        map.insert(id, pin.clone());
    }
    Ok(pin)
}

/// Retrieve a registered pin image by ID.
pub fn get_pin_image(pin_id: u64) -> Option<PinImageData> {
    pin_map().lock().ok().and_then(|m| m.get(&pin_id).cloned())
}

/// Remove a pin image and immediately reclaim its `CGImage` memory.
pub fn remove_pin_image(pin_id: u64) {
    if let Ok(mut map) = pin_map().lock() {
        map.remove(&pin_id);
    }
}

/// Remove all active pin images.
pub fn clear_all_pin_images() {
    if let Ok(mut map) = pin_map().lock() {
        map.clear();
    }
}

/// Save a `SafeCGImage` to disk in the chosen format with lossless ICC & DPI metadata.
pub fn save_image(
    image: &SafeCGImage,
    path: &Path,
    format: ImageFormat,
    scale_factor: f64,
    jpeg_quality: u8,
) -> Result<usize, String> {
    image_io::save_cg_image(
        image.as_cg_image(),
        path,
        format,
        scale_factor,
        jpeg_quality,
    )
}

/// Default save directory on macOS (`~/Desktop`).
pub fn default_save_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .map(|h| h.join("Desktop"))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// Register Pixpaste's zero-copy macOS native views on NSH's component registry.
pub fn register_native_components(components: &nsh_platform_macos::Components) {
    capture_view::register(components);
    pin_view::register(components);
}
