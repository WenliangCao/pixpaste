//! NSH Headless UI integration tests + macOS native ImageIO verification tests.

use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;

#[test]
fn settings_tabs_selects_switches_and_reset_work_end_to_end() {
    let mut app = Headless::start(EngineConfig::new(Root::of::<
        nsh_app_pixpaste::SettingsPreview,
    >()))
    .expect("headless SettingsPreview should start");

    // 1. Default General & Shortcuts tab renders cleanly.
    app.wait_for("Pixpaste 偏好设置").unwrap();
    app.wait_for("触发截图快捷键").unwrap();
    app.wait_for("F1 (Snipaste 默认)").unwrap();

    // 2. Open the Global Shortcut Select and choose Option+A.
    app.press("label:截图快捷键").unwrap();
    app.wait_for("⌥A (Option + A)").unwrap();
    app.press("⌥A (Option + A)").unwrap();
    app.wait_for("已更新快捷键为 alt+a").unwrap();

    // 3. Switch to Smart Detection tab and toggle switches.
    app.press("智能识别").unwrap();
    app.wait_for("三层混合智能框选引擎").unwrap();
    app.wait_for("纯 Rust 视觉边界检测 (Tier 3)").unwrap();
    app.press("label:视觉边界检测").unwrap();
    app.press("label:像素级放大镜").unwrap();

    // 4. Switch to Save & Pin tab, test both Select popups and Pin switches.
    app.press("保存与贴图").unwrap();
    app.wait_for("本地图片保存").unwrap();
    app.press("label:图片格式").unwrap();
    app.wait_for("TIFF (无损)").unwrap();
    app.press("TIFF (无损)").unwrap();

    app.press("label:保存方式").unwrap();
    app.wait_for("快速保存到默认目录").unwrap();
    app.press("快速保存到默认目录").unwrap();

    app.press("label:贴图窗口阴影").unwrap();
    app.press("label:双击贴图关闭").unwrap();
    app.press("label:滚轮缩放贴图").unwrap();

    // 5. Switch to Permissions & About tab.
    app.press("权限与关于").unwrap();
    app.wait_for("macOS 系统权限").unwrap();
    app.wait_for("Pixpaste v0.1.0 (Phase 1)").unwrap();

    // 6. Reset defaults restores F1 and updates status footer.
    app.press("恢复默认").unwrap();
    app.wait_for("已恢复默认设置").unwrap();
    app.press("通用与快捷键").unwrap();
    app.wait_for("F1 (Snipaste 默认)").unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn macos_imageio_lossless_crop_and_encode_png_jpeg_tiff() {
    use objc2_core_foundation::CFData;
    use objc2_core_graphics::{
        CGBitmapInfo, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
        CGImageByteOrderInfo, CGColorRenderingIntent,
    };
    use nsh_app_pixpaste::platform::macos::image_io::{crop_cg_image, encode_cg_image};
    use pixpaste_core::config::ImageFormat;
    use pixpaste_core::geometry::PixelRect;

    // Create a synthetic 64x64 BGRA CGImage with an exact known color block.
    let (w, h) = (64usize, 64usize);
    let mut pixels = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let off = (y * w + x) * 4;
            pixels[off] = 255; // B
            pixels[off + 1] = 132; // G
            pixels[off + 2] = 10; // R
            pixels[off + 3] = 255; // A
        }
    }
    let cf_data = CFData::from_bytes(&pixels);
    let provider = CGDataProvider::with_cf_data(Some(&cf_data)).unwrap();
    let cs = CGColorSpace::new_device_rgb().unwrap();
    let bitmap_info = CGBitmapInfo(
        CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0,
    );
    let img = unsafe {
        CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            Some(&cs),
            bitmap_info,
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .expect("synthetic CGImage creation");

    let cropped = crop_cg_image(&img, PixelRect::new(10, 12, 30, 20)).unwrap();
    assert_eq!(CGImage::width(Some(&cropped)), 30);
    assert_eq!(CGImage::height(Some(&cropped)), 20);

    let png = encode_cg_image(&cropped, ImageFormat::Png, 2.0, 92).unwrap();
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));

    let jpg = encode_cg_image(&cropped, ImageFormat::Jpeg, 2.0, 92).unwrap();
    assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));

    let tiff = encode_cg_image(&cropped, ImageFormat::Tiff, 2.0, 92).unwrap();
    assert!(tiff.starts_with(b"II*\0") || tiff.starts_with(b"MM\0*"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_window_enumeration_is_fast_and_excludes_self() {
    use std::time::Instant;
    let my_pid = std::process::id() as i32;
    // First call establishes the Mach connection to WindowServer.
    let _ = nsh_app_pixpaste::platform::macos::windows::enumerate_visible_windows();
    let t0 = Instant::now();
    let wins = nsh_app_pixpaste::platform::macos::windows::enumerate_visible_windows();
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(
        elapsed_ms < 25.0,
        "warm window enumeration took {elapsed_ms:.2}ms"
    );
    assert!(wins.iter().all(|w| w.owner_pid != my_pid));
}
