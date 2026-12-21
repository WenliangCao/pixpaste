//! High-speed parallel multi-display capture via `ScreenCaptureKit` (`SCScreenshotManager`).
//!
//! Uses:
//! - macOS 26+: `SCScreenshotManager.captureScreenshotWithRect:configuration:` (`showsCursor = false`, SDR local display color space)
//! - macOS 15.2+: `SCScreenshotManager.captureImageInRect:`
//! - macOS 14.0–15.1 fallback: `SCShareableContent` + `SCContentFilter` + `captureImageWithFilter:configuration:`
//!
//! Captured `CGImage`s are retained zero-copy (`SafeCGImage`) and exposed to `CALayer`
//! directly. Raw pixel data (`CFData`) and `VisualEdgeIndex` are computed lazily and
//! immediately freed when the capture session closes.

use std::ptr::NonNull;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, ClassType, msg_send, sel};
use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGDataProvider, CGDirectDisplayID, CGDisplayBounds, CGGetActiveDisplayList, CGImage,
    CGImageByteOrderInfo, CGMainDisplayID,
};
use objc2_foundation::{NSArray, NSError, NSInteger};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotConfiguration, SCScreenshotDisplayIntent,
    SCScreenshotDynamicRange, SCScreenshotManager, SCScreenshotOutput, SCShareableContent,
    SCStreamConfiguration,
};
use pixpaste_core::RgbaImage;
use pixpaste_core::color::sample_pixel;
use pixpaste_core::detect::{PixelBufferRef, PixelFormat, VisualEdgeIndex};
use pixpaste_core::geometry::{DisplayInfo, Rect2f};

/// Thread-safe wrapper around an immutable `CFRetained<CGImage>`.
///
/// Safety: Apple documents `CGImage` as immutable and safe to share across threads.
#[derive(Clone)]
pub struct SafeCGImage(pub CFRetained<CGImage>);

unsafe impl Send for SafeCGImage {}
unsafe impl Sync for SafeCGImage {}

impl SafeCGImage {
    #[inline]
    pub fn as_cg_image(&self) -> &CGImage {
        &self.0
    }

    #[inline]
    pub fn width(&self) -> u32 {
        CGImage::width(Some(&self.0)) as u32
    }

    #[inline]
    pub fn height(&self) -> u32 {
        CGImage::height(Some(&self.0)) as u32
    }

    /// Raw pointer suitable for `CALayer.setContents:` (toll-free bridged Objective-C object).
    #[inline]
    pub fn as_objc_ptr(&self) -> *mut AnyObject {
        std::ptr::from_ref(&*self.0).cast_mut().cast()
    }
}

/// Thread-safe wrapper around immutable `CFRetained<CFData>`.
struct SafeCFData(CFRetained<CFData>);

unsafe impl Send for SafeCFData {}
unsafe impl Sync for SafeCFData {}

/// One frozen display frame with lazy zero-copy pixel access & lazy visual edge index.
pub struct CapturedDisplay {
    pub info: DisplayInfo,
    pub image: SafeCGImage,
    bytes_per_row: usize,
    pixel_format: PixelFormat,
    raw_pixels: OnceLock<Option<SafeCFData>>,
    pixels: OnceLock<Result<RgbaImage, String>>,
    visual_index: OnceLock<VisualEdgeIndex>,
}

impl CapturedDisplay {
    pub fn new(mut info: DisplayInfo, image: SafeCGImage) -> Self {
        let w = image.width();
        let h = image.height();
        info.pixel_width = w;
        info.pixel_height = h;
        if info.bounds.width > 0.0 && w > 0 {
            info.scale_factor = (w as f64 / info.bounds.width).max(1.0);
        }
        let bytes_per_row = CGImage::bytes_per_row(Some(image.as_cg_image()));
        let bitmap_info = CGImage::bitmap_info(Some(image.as_cg_image()));
        let byte_order = CGImageByteOrderInfo(bitmap_info.0 & 0x7000);
        let pixel_format = if byte_order == CGImageByteOrderInfo::Order32Little {
            PixelFormat::Bgra8
        } else {
            PixelFormat::Rgba8
        };
        Self {
            info,
            image,
            bytes_per_row,
            pixel_format,
            raw_pixels: OnceLock::new(),
            pixels: OnceLock::new(),
            visual_index: OnceLock::new(),
        }
    }

    /// Borrow the `CGImage`'s immutable backing bytes lazily (zero extra full-screen copy).
    pub fn pixel_buffer(&self) -> Option<PixelBufferRef<'_>> {
        let cf_data = self
            .raw_pixels
            .get_or_init(|| {
                let provider = CGImage::data_provider(Some(self.image.as_cg_image()))?;
                let data = CGDataProvider::data(Some(&provider))?;
                Some(SafeCFData(data))
            })
            .as_ref()?;

        let len = cf_data.0.length() as usize;
        let ptr = cf_data.0.byte_ptr();
        if ptr.is_null() || len == 0 {
            return None;
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        Some(PixelBufferRef {
            data: slice,
            width: self.info.pixel_width,
            height: self.info.pixel_height,
            bytes_per_row: self.bytes_per_row,
            format: self.pixel_format,
        })
    }

    /// The frame as owned RGBA pixels.
    pub fn pixels(&self) -> Result<&RgbaImage, String> {
        self.pixels
            .get_or_init(|| {
                let buf = self
                    .pixel_buffer()
                    .ok_or_else(|| "the frame has no pixels".to_owned())?;
                let mut out = Vec::with_capacity(buf.width as usize * buf.height as usize * 4);
                for y in 0..buf.height {
                    for x in 0..buf.width {
                        let c = sample_pixel(&buf, x, y).unwrap_or_default();
                        out.extend_from_slice(&[c.r, c.g, c.b, 255]);
                    }
                }
                RgbaImage::new(buf.width, buf.height, out)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Build or return the cached integral-image `VisualEdgeIndex`.
    pub fn visual_index(&self) -> Option<&VisualEdgeIndex> {
        let idx = self.visual_index.get_or_init(|| {
            if let Some(buf) = self.pixel_buffer() {
                VisualEdgeIndex::build(&buf, self.info.scale_factor)
            } else {
                VisualEdgeIndex {
                    grid_w: 0,
                    grid_h: 0,
                    stride_px: 2,
                    sat_h: Vec::new(),
                    sat_v: Vec::new(),
                    edge_h: Vec::new(),
                    edge_v: Vec::new(),
                }
            }
        });
        if idx.grid_w > 0 && idx.grid_h > 0 {
            Some(idx)
        } else {
            None
        }
    }
}

/// Enumerate active online displays via CoreGraphics (global top-left origin, `+y` down).
pub fn active_displays() -> Vec<DisplayInfo> {
    let main_id = CGMainDisplayID();
    let mut ids = [0u32; 16];
    let mut count = 0u32;
    let err = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if err.0 != 0 || count == 0 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(count as usize);
    for (idx, &id) in ids[..count as usize].iter().enumerate() {
        let b = CGDisplayBounds(id);
        let is_primary = id == main_id;
        out.push(DisplayInfo {
            id,
            name: if is_primary {
                "Main Display".to_owned()
            } else {
                format!("Display {}", idx + 1)
            },
            bounds: Rect2f::new(b.origin.x, b.origin.y, b.size.width, b.size.height),
            scale_factor: 2.0, // refined from captured CGImage dimensions
            pixel_width: 0,
            pixel_height: 0,
            is_primary,
        });
    }
    // Primary display first.
    out.sort_by_key(|d| !d.is_primary);
    out
}

/// Capture all active displays in parallel using ScreenCaptureKit.
/// Returns `(captured_displays, elapsed_ms)`.
pub fn capture_all_displays() -> Result<(Vec<Arc<CapturedDisplay>>, f64), String> {
    let t0 = Instant::now();
    let displays = active_displays();
    if displays.is_empty() {
        return Err("no active displays detected".to_owned());
    }

    // Check which fast SCScreenshotManager selector is available at runtime.
    let cls = SCScreenshotManager::class();
    let has_v26_rect: bool = unsafe {
        msg_send![cls, respondsToSelector: sel!(captureScreenshotWithRect:configuration:completionHandler:)]
    };
    let has_v15_rect: bool =
        unsafe { msg_send![cls, respondsToSelector: sel!(captureImageInRect:completionHandler:)] };

    let mut results: Vec<Arc<CapturedDisplay>> = Vec::with_capacity(displays.len());

    if has_v26_rect || has_v15_rect {
        // Launch all display captures concurrently!
        let mut receivers = Vec::with_capacity(displays.len());
        for disp in displays {
            let rect = CGRect::new(
                CGPoint::new(disp.bounds.x, disp.bounds.y),
                CGSize::new(disp.bounds.width, disp.bounds.height),
            );
            let rx = if has_v26_rect {
                capture_rect_v26(rect)
            } else {
                capture_rect_v15(rect)
            };
            receivers.push((disp, rx));
        }

        for (disp, rx) in receivers {
            let img = rx
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| "ScreenCaptureKit timed out waiting for display frame".to_owned())??;
            results.push(Arc::new(CapturedDisplay::new(disp, img)));
        }
    } else {
        // Fallback for macOS 14.0–15.1 via SCShareableContent + SCContentFilter.
        let captured = capture_all_v14(&displays)?;
        results.extend(captured);
    }

    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((results, elapsed_ms))
}

/// macOS 26+ path: single-call `captureScreenshotWithRect:configuration:` with `showsCursor = NO`
/// and local display SDR color space (lossless Display P3 / sRGB).
fn capture_rect_v26(rect: CGRect) -> mpsc::Receiver<Result<SafeCGImage, String>> {
    let (tx, rx) = mpsc::channel();
    objc2::rc::autoreleasepool(|_| unsafe {
        let cfg = SCScreenshotConfiguration::new();
        cfg.setShowsCursor(false);
        cfg.setDisplayIntent(SCScreenshotDisplayIntent::Local);
        cfg.setDynamicRange(SCScreenshotDynamicRange::SDR);

        let block = RcBlock::new(
            move |output: *mut SCScreenshotOutput, error: *mut NSError| {
                objc2::rc::autoreleasepool(|_| {
                    let res = if !error.is_null() {
                        let err_ref = &*error;
                        Err(format!(
                            "ScreenCaptureKit error: {}",
                            err_ref.localizedDescription()
                        ))
                    } else if let Some(out_ref) = output.as_ref() {
                        match out_ref.sdrImage() {
                            Some(img) => {
                                let retained = CFRetained::retain(NonNull::from(&*img));
                                Ok(SafeCGImage(retained))
                            }
                            None => Err("SCScreenshotOutput contained no sdrImage".to_owned()),
                        }
                    } else {
                        Err("SCScreenshotManager returned null output".to_owned())
                    };
                    let _ = tx.send(res);
                });
            },
        );

        SCScreenshotManager::captureScreenshotWithRect_configuration_completionHandler(
            rect,
            &cfg,
            Some(&block),
        );
    });
    rx
}

/// macOS 15.2–15.x path: single-call `captureImageInRect:completionHandler:`.
fn capture_rect_v15(rect: CGRect) -> mpsc::Receiver<Result<SafeCGImage, String>> {
    let (tx, rx) = mpsc::channel();
    unsafe {
        let block = RcBlock::new(move |img_ptr: *mut CGImage, error: *mut NSError| {
            let res = if !error.is_null() {
                let err_ref = &*error;
                Err(format!(
                    "ScreenCaptureKit error: {}",
                    err_ref.localizedDescription()
                ))
            } else if let Some(nn) = NonNull::new(img_ptr) {
                let retained = CFRetained::retain(nn);
                Ok(SafeCGImage(retained))
            } else {
                Err("SCScreenshotManager returned null CGImage".to_owned())
            };
            let _ = tx.send(res);
        });

        SCScreenshotManager::captureImageInRect_completionHandler(rect, Some(&block));
    }
    rx
}

/// macOS 14.0–15.1 fallback path via `SCShareableContent` + `SCContentFilter`.
fn capture_all_v14(displays: &[DisplayInfo]) -> Result<Vec<Arc<CapturedDisplay>>, String> {
    let (tx_sc, rx_sc) = mpsc::channel::<Result<Retained<SCShareableContent>, String>>();
    unsafe {
        let block = RcBlock::new(
            move |content: *mut SCShareableContent, error: *mut NSError| {
                let res = if !error.is_null() {
                    let err_ref = &*error;
                    Err(format!(
                        "SCShareableContent error: {}",
                        err_ref.localizedDescription()
                    ))
                } else if let Some(nn) = NonNull::new(content) {
                    Ok(Retained::retain(nn.as_ptr()).expect("valid SCShareableContent"))
                } else {
                    Err("SCShareableContent returned null".to_owned())
                };
                let _ = tx_sc.send(res);
            },
        );
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            false,
            true,
            &block,
        );
    }

    let content = rx_sc
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "SCShareableContent timed out".to_owned())??;

    let sc_displays = unsafe { content.displays() };
    let empty_windows = NSArray::new();
    let mut receivers = Vec::new();

    for disp in displays {
        let target_sc = sc_displays
            .iter()
            .find(|sc| unsafe { sc.displayID() } == disp.id as CGDirectDisplayID);
        let Some(sc_disp) = target_sc else { continue };

        let (tx, rx) = mpsc::channel();
        unsafe {
            let filter = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &sc_disp,
                &empty_windows,
            );
            let cfg = SCStreamConfiguration::new();
            cfg.setShowsCursor(false);
            let w = (disp.bounds.width * 2.0).round() as usize;
            let h = (disp.bounds.height * 2.0).round() as usize;
            cfg.setWidth(w);
            cfg.setHeight(h);

            let block = RcBlock::new(move |img_ptr: *mut CGImage, error: *mut NSError| {
                let res = if !error.is_null() {
                    let err_ref = &*error;
                    Err(format!(
                        "SCScreenshotManager error: {}",
                        err_ref.localizedDescription()
                    ))
                } else if let Some(nn) = NonNull::new(img_ptr) {
                    Ok(SafeCGImage(CFRetained::retain(nn)))
                } else {
                    Err("SCScreenshotManager returned null CGImage".to_owned())
                };
                let _ = tx.send(res);
            });
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filter,
                &cfg,
                Some(&block),
            );
        }
        receivers.push((disp.clone(), rx));
    }

    let mut out = Vec::with_capacity(receivers.len());
    for (disp, rx) in receivers {
        let img = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "SCScreenshotManager timed out".to_owned())??;
        out.push(Arc::new(CapturedDisplay::new(disp, img)));
    }
    Ok(out)
}

/// Helper to read `NSInteger` cleanly (avoids unused import warning).
#[allow(dead_code)]
fn _keep_ns_integer(_: NSInteger) {}
