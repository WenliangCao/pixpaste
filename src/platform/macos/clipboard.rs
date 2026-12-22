//! Direct macOS pasteboard PNG writer through safe AppKit wrappers.
//!
//! Writes raw PNG bytes under `"public.png"` with `NSData::from_vec` (zero copy), avoiding
//! NSH's Base64 encode -> IPC -> Base64 decode -> `NSBitmapImageRep` PNG decode ->
//! uncompressed TIFF re-encode round-trip. macOS's pasteboard server synthesizes
//! `"public.tiff"` and legacy image representations on demand when a pasting app requests them.
//!
//! Note on threading: `write_clipboard_png` is called on NSH's engine thread (while plain text
//! copies still go through NSH on the main thread). Neither Apple's SDK headers nor `objc2`
//! document a main-thread requirement for `NSPasteboard`.

use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, ns_string};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Writes encoded PNG bytes directly to the macOS general pasteboard.
pub fn write_clipboard_png(png: Vec<u8>) -> Result<(), String> {
    let pasteboard = NSPasteboard::generalPasteboard();
    write_png_to_pasteboard(&pasteboard, png)
}

fn write_png_to_pasteboard(pasteboard: &NSPasteboard, png: Vec<u8>) -> Result<(), String> {
    // Validate and stage on an off-board `NSPasteboardItem` before calling `clearContents()`.
    // This preserves the existing clipboard on invalid input or item staging failure without
    // reading the user's clipboard (which would trigger macOS paste privacy prompts). Note that
    // if `writeObjects` itself fails after `clearContents()`, the prior contents are still lost.
    if !png.starts_with(&PNG_SIGNATURE) {
        return Err("clipboard payload is not valid PNG data".to_owned());
    }
    let item = NSPasteboardItem::new();
    let data = NSData::from_vec(png);
    if !item.setData_forType(&data, ns_string!("public.png")) {
        return Err("failed to stage PNG data on NSPasteboardItem".to_owned());
    }
    let objects =
        NSArray::from_retained_slice(&[ProtocolObject::<dyn NSPasteboardWriting>::from_retained(
            item,
        )]);

    pasteboard.clearContents();
    if pasteboard.writeObjects(&objects) {
        Ok(())
    } else {
        Err("failed to write PNG item to NSPasteboard".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSString;
    use pixpaste_core::config::ImageFormat;
    use pixpaste_core::image::RgbaImage;

    // `objc2-app-kit` 0.3.2 does not bind `-[NSPasteboard releaseGlobally]`, and this repo
    // forbids `unsafe`. Scoping each test's named pasteboard by process ID keeps concurrent
    // `cargo test` runs across worktrees isolated while `clearContents()` drops the payload.
    fn test_board(suffix: &str) -> objc2::rc::Retained<NSPasteboard> {
        let name = NSString::from_str(&format!(
            "io.pixpaste.test.clipboard.{suffix}.{}",
            std::process::id()
        ));
        NSPasteboard::pasteboardWithName(&name)
    }

    fn types_of(board: &NSPasteboard) -> Vec<String> {
        board
            .types()
            .map(|types| types.iter().map(|t| t.to_string()).collect())
            .unwrap_or_default()
    }

    fn has_tiff_header(bytes: &[u8]) -> bool {
        bytes.starts_with(&[b'I', b'I', 42, 0]) || bytes.starts_with(&[b'M', b'M', 0, 42])
    }

    #[test]
    fn writing_opaque_and_transparent_png_exposes_png_and_synthesizes_tiff() {
        let board = test_board("roundtrip");

        // 1. Opaque capture
        let opaque = RgbaImage::new(4, 4, [10, 132, 255, 255].repeat(16)).unwrap();
        let opaque_png = opaque.encode(ImageFormat::Png, 2.0, 100).unwrap();

        write_png_to_pasteboard(&board, opaque_png.clone()).unwrap();

        let types = types_of(&board);
        assert!(
            types.iter().any(|t| t == "public.png"),
            "missing public.png in {types:?}"
        );
        assert!(
            types.iter().any(|t| t == "public.tiff"),
            "macOS did not synthesize public.tiff in {types:?}"
        );
        assert_eq!(
            board
                .dataForType(ns_string!("public.png"))
                .expect("public.png readable")
                .to_vec(),
            opaque_png
        );
        let tiff = board
            .dataForType(ns_string!("public.tiff"))
            .expect("synthesized public.tiff readable")
            .to_vec();
        assert!(
            has_tiff_header(&tiff),
            "synthesized public.tiff lacks TIFF header"
        );

        // 2. Transparent rounded-corner window capture (alpha == 0 at corners)
        let mut pixels = [20, 120, 240, 255].repeat(16);
        pixels[..4].copy_from_slice(&[0, 0, 0, 0]);
        pixels[4..8].copy_from_slice(&[20, 120, 240, 128]);
        let alpha_img = RgbaImage::new(4, 4, pixels).unwrap();
        let alpha_png = alpha_img.encode(ImageFormat::Png, 2.0, 100).unwrap();

        write_png_to_pasteboard(&board, alpha_png.clone()).unwrap();
        assert_eq!(
            board
                .dataForType(ns_string!("public.png"))
                .expect("transparent public.png readable")
                .to_vec(),
            alpha_png
        );
        let alpha_tiff = board
            .dataForType(ns_string!("public.tiff"))
            .expect("synthesized transparent public.tiff readable")
            .to_vec();
        assert!(has_tiff_header(&alpha_tiff));

        board.clearContents();
    }

    #[test]
    fn invalid_payload_reports_error_and_preserves_existing_clipboard() {
        let board = test_board("preserve");
        board.clearContents();
        let original = NSString::from_str("keep-my-clipboard");
        assert!(board.setString_forType(&original, ns_string!("public.utf8-plain-text")));

        // Empty or invalid bytes fail before `clearContents()` is ever called.
        assert!(write_png_to_pasteboard(&board, Vec::new()).is_err());
        assert!(write_png_to_pasteboard(&board, b"not-a-png".to_vec()).is_err());

        let preserved = board
            .stringForType(ns_string!("public.utf8-plain-text"))
            .expect("existing clipboard text must stay intact");
        assert_eq!(preserved.to_string(), "keep-my-clipboard");

        board.clearContents();
    }

    #[test]
    fn works_from_worker_thread_as_called_by_nsh_engine() {
        let img = RgbaImage::new(4, 4, [255, 128, 0, 255].repeat(16)).unwrap();
        let png = img.encode(ImageFormat::Png, 2.0, 100).unwrap();
        let expected = png.clone();

        let read_back = std::thread::spawn(move || {
            let board = test_board("worker");
            write_png_to_pasteboard(&board, png).unwrap();
            let got = board
                .dataForType(ns_string!("public.png"))
                .expect("public.png readable")
                .to_vec();
            board.clearContents();
            got
        })
        .join()
        .expect("worker thread should not panic");

        assert_eq!(read_back, expected);
    }
}
