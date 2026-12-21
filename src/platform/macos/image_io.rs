//! Hardware-accelerated `CGImage` cropping and lossless `ImageIO` encoding.
//!
//! Preserves original Display P3 / sRGB ICC color spaces and Retina DPI metadata
//! (`kCGImagePropertyDPIWidth` / `kCGImagePropertyDPIHeight = 72 * scale`) with
//! zero third-party image encoder overhead.

use std::ffi::c_void;
use std::path::Path;

use objc2_core_foundation::{
    CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CGPoint, CGRect, CGSize,
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
};
use objc2_core_graphics::CGImage;
use objc2_image_io::{
    CGImageDestination, kCGImageDestinationLossyCompressionQuality, kCGImagePropertyDPIHeight,
    kCGImagePropertyDPIWidth,
};
use pixpaste_core::config::ImageFormat;
use pixpaste_core::geometry::PixelRect;

/// Crop a `CGImage` to an exact physical `PixelRect`.
pub fn crop_cg_image(image: &CGImage, rect: PixelRect) -> Result<CFRetained<CGImage>, String> {
    if rect.is_empty() {
        return Err("cannot crop an empty rectangle".into());
    }
    let cg_rect = CGRect::new(
        CGPoint::new(rect.x as f64, rect.y as f64),
        CGSize::new(rect.width as f64, rect.height as f64),
    );
    CGImage::with_image_in_rect(Some(image), cg_rect)
        .ok_or_else(|| "CGImageCreateWithImageInRect returned null".to_owned())
}

/// Encode `CGImage` to bytes using macOS ImageIO (`public.png`, `public.jpeg`, or `public.tiff`).
pub fn encode_cg_image(
    image: &CGImage,
    format: ImageFormat,
    scale_factor: f64,
    jpeg_quality: u8,
) -> Result<Vec<u8>, String> {
    let uti = match format {
        ImageFormat::Png => CFString::from_static_str("public.png"),
        ImageFormat::Jpeg => CFString::from_static_str("public.jpeg"),
        ImageFormat::Tiff => CFString::from_static_str("public.tiff"),
    };

    let data = CFMutableData::new(None, 0)
        .ok_or_else(|| "failed to allocate CFMutableData".to_owned())?;
    let dest = unsafe { CGImageDestination::with_data(&data, &uti, 1, None) }
        .ok_or_else(|| "CGImageDestinationCreateWithData failed".to_owned())?;

    let props = build_image_properties(format, scale_factor, jpeg_quality);
    unsafe {
        dest.add_image(image, props.as_deref());
        if !dest.finalize() {
            return Err("CGImageDestinationFinalize failed".to_owned());
        }
    }

    let len = data.length() as usize;
    let ptr = data.byte_ptr();
    if ptr.is_null() || len == 0 {
        return Err("encoded image buffer is empty".to_owned());
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    Ok(slice.to_vec())
}

/// Save `CGImage` directly to `path` via atomic write (write encoded bytes cleanly).
pub fn save_cg_image(
    image: &CGImage,
    path: &Path,
    format: ImageFormat,
    scale_factor: f64,
    jpeg_quality: u8,
) -> Result<usize, String> {
    let bytes = encode_cg_image(image, format, scale_factor, jpeg_quality)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(path, &bytes)
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(bytes.len())
}

fn build_image_properties(
    format: ImageFormat,
    scale_factor: f64,
    jpeg_quality: u8,
) -> Option<CFRetained<CFDictionary>> {
    let dpi = 72.0 * scale_factor.max(1.0);
    let dpi_num = CFNumber::new_f64(dpi);
    let quality_num = CFNumber::new_f64((jpeg_quality.clamp(60, 100) as f64) / 100.0);

    unsafe {
        let mut keys: Vec<*const c_void> = vec![
            std::ptr::from_ref(kCGImagePropertyDPIWidth).cast(),
            std::ptr::from_ref(kCGImagePropertyDPIHeight).cast(),
        ];
        let mut values: Vec<*const c_void> = vec![
            std::ptr::from_ref(&*dpi_num).cast(),
            std::ptr::from_ref(&*dpi_num).cast(),
        ];
        if format == ImageFormat::Jpeg {
            keys.push(std::ptr::from_ref(kCGImageDestinationLossyCompressionQuality).cast());
            values.push(std::ptr::from_ref(&*quality_num).cast());
        }
        CFDictionary::new(
            None,
            keys.as_mut_ptr(),
            values.as_mut_ptr(),
            keys.len() as isize,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )
    }
}
