//! Lossless macOS `NSPasteboard` integration (PNG + TIFF + plain text color copy).

use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::NSData;
use pixpaste_core::config::ImageFormat;

use super::image_io::encode_cg_image;

/// Copy a `CGImage` losslessly to the system clipboard as both PNG and TIFF.
///
/// Writing PNG preserves exact lossless pixels, alpha, Display P3 ICC profile, and Retina DPI
/// while keeping clipboard payload compact; also adding TIFF guarantees compatibility with older
/// native AppKit apps (Preview, Mail, Keynote).
pub fn copy_cg_image_to_clipboard(image: &CGImage, scale_factor: f64) -> Result<(), String> {
    let png_bytes = encode_cg_image(image, ImageFormat::Png, scale_factor, 100)?;
    let tiff_bytes = encode_cg_image(image, ImageFormat::Tiff, scale_factor, 100)?;

    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();

    let png_data = NSData::with_bytes(&png_bytes);
    let tiff_data = NSData::with_bytes(&tiff_bytes);

    let ok_png = unsafe { pb.setData_forType(Some(&png_data), NSPasteboardTypePNG) };
    let ok_tiff = unsafe { pb.setData_forType(Some(&tiff_data), NSPasteboardTypeTIFF) };
    if ok_png || ok_tiff {
        Ok(())
    } else {
        Err("NSPasteboard failed to accept PNG/TIFF image data".to_owned())
    }
}

/// Copy plain UTF-8 text (e.g. `#0A84FF` color code) to the system clipboard.
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    use objc2_foundation::NSString;
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let ns = NSString::from_str(text);
    let ok = unsafe { pb.setString_forType(&ns, NSPasteboardTypeString) };
    if ok {
        Ok(())
    } else {
        Err("NSPasteboard failed to write string".to_owned())
    }
}
