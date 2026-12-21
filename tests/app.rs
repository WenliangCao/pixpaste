//! The real UI, headless, and the macOS window list.

use std::time::Duration;

use nsh_app_pixpaste::session::{CaptureSession, CapturedDisplay, PinImageData};
use nsh_app_pixpaste::state::AppStore;
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::DragOptions;
use nsh_testing::Headless;
use pixpaste_core::{DisplayInfo, Point2f, Rect2f, RgbaImage, WindowCandidate};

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

/// Starts `C` in a desktop window, where the app can open more windows. As Linux: the
/// only system whose key presses the headless driver gives to a focused view. It may do
/// what `nsh.json` grants the app.
fn start_desktop<C: Component>() -> Headless
where
    C::Props: Default,
{
    let granted = nsh_app_pixpaste::capabilities();
    let root = nsh_testing::windowed_root::<C>().capabilities(granted);
    let mut config = EngineConfig::new(root);
    config.environment.os = Os::Linux;
    Headless::start(config).unwrap()
}

const PIN_WINDOW: &str = "pixpaste-pin-1";

/// One 300 x 200 pt pin at (500, 300), and what the store last reported.
#[component]
fn PinPreview() -> impl IntoElement {
    let store = AppStore::new();
    store.open_pin_window(PinImageData {
        id: 1,
        image: RgbaImage::new(600, 400, vec![200; 600 * 400 * 4]).unwrap(),
        scale_factor: 2.0,
        initial_bounds: Rect2f::new(500.0, 300.0, 300.0, 200.0),
    });
    view().child(text(move || {
        format!(
            "{} pins, {}",
            store.pin_count.get(),
            store.last_status.get().unwrap_or_default()
        )
    }))
}

fn window_frame(app: &mut Headless, id: &str) -> (f32, f32, f32, f32) {
    let b = app.window_state(id).unwrap().unwrap().bounds;
    (b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0)
}

#[test]
fn a_pin_zooms_around_its_center_copies_and_closes() {
    let mut app = start_desktop::<PinPreview>();
    app.wait_for("label:贴图").unwrap();
    app.wait_for("1 pins, ").unwrap();
    assert_eq!(
        window_frame(&mut app, PIN_WINDOW),
        (500.0, 300.0, 300.0, 200.0)
    );

    // A wheel turned up (negative, as in the DOM) zooms in, 0 goes back.
    app.wheel("label:贴图", point(px(0.0), px(-20.0))).unwrap();
    assert_eq!(
        window_frame(&mut app, PIN_WINDOW),
        (485.0, 290.0, 330.0, 220.0)
    );
    app.press("label:贴图").unwrap();
    app.press_key("0").unwrap();
    assert_eq!(
        window_frame(&mut app, PIN_WINDOW),
        (500.0, 300.0, 300.0, 200.0)
    );

    app.press_key("meta+c").unwrap();
    app.wait_for("1 pins, 已复制贴图到剪贴板").unwrap();

    app.right_click("label:贴图").unwrap();
    app.choose_menu_item("关闭贴图").unwrap();
    app.wait_for_gone("label:贴图", Duration::from_secs(2))
        .unwrap();
    app.wait_for("0 pins, 已复制贴图到剪贴板").unwrap();
}

const OVERLAY: &str = "label:截图选区";

/// A frozen 400 x 300 pt Retina display with one 220 x 140 pt window at (40, 30), and the
/// pointer over that window.
#[component]
fn OverlayPreview() -> impl IntoElement {
    let store = AppStore::new();
    // Only the test's own window counts, not what is really on the screen.
    store.config.update(|c| c.detect_accessibility = false);
    let info = DisplayInfo {
        id: 1,
        name: "Test".to_owned(),
        bounds: Rect2f::new(0.0, 0.0, 400.0, 300.0),
        scale_factor: 1.0,
        pixel_width: 0,
        pixel_height: 0,
        is_primary: true,
    };
    let pixels = [11, 132, 255, 255].repeat(800 * 600);
    let display = CapturedDisplay::new(info, RgbaImage::new(800, 600, pixels).unwrap());
    let window = WindowCandidate {
        id: 1,
        owner_pid: 1,
        owner_name: "App".to_owned(),
        title: String::new(),
        bounds: Rect2f::new(40.0, 30.0, 220.0, 140.0),
        layer: 0,
        alpha: 1.0,
    };
    let session = CaptureSession::new(vec![display], vec![window], Default::default());
    store.open_overlay(session, Some(Point2f::new(100.0, 80.0)));
    view().child(text(move || {
        format!("status {}", store.last_status.get().unwrap_or_default())
    }))
}

#[test]
fn a_capture_picks_the_window_under_the_pointer_and_copies_it() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for("窗口 · 440 × 280  [Tab 1/2]").unwrap();
    app.wait_for("#0B84FF").unwrap();
    app.wait_for("200, 160  ·  C 复制色值").unwrap();

    // Tab goes out to the display and back.
    app.press_key("tab").unwrap();
    app.wait_for("屏幕 · 800 × 600  [Tab 2/2]").unwrap();
    app.press_key("tab").unwrap();
    app.press_key("c").unwrap();
    app.wait_for("status 已复制色值 #0B84FF").unwrap();
    assert_eq!(app.screen().clipboard(), Some("#0B84FF"));

    // A click takes the window; the arrows move it, and with Shift resize it.
    app.drag(OVERLAY, Point::default(), DragOptions::default())
        .unwrap();
    app.wait_for("440 × 280").unwrap();
    app.wait_for("贴图").unwrap();
    app.press_key("shift+right").unwrap();
    app.wait_for("442 × 280").unwrap();

    app.press("复制").unwrap();
    app.wait_for("status 已复制 442 × 280 到剪贴板").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
}

#[test]
fn a_drag_selects_a_region_and_cancelling_takes_two_steps() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for(OVERLAY).unwrap();
    // From the center (200, 150) to (300, 210).
    app.drag(OVERLAY, point(px(100.0), px(60.0)), DragOptions::default())
        .unwrap();
    app.wait_for("200 × 120").unwrap();
    app.wait_for("贴图").unwrap();

    app.press_key("escape").unwrap();
    app.wait_for_gone("贴图", Duration::from_secs(2)).unwrap();
    app.wait_for(OVERLAY).unwrap();
    app.right_click(OVERLAY).unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
}

#[test]
fn pinning_a_region_leaves_it_where_it_was() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for(OVERLAY).unwrap();
    app.press_key("t").unwrap();
    app.wait_for("label:贴图").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
    let id = app
        .window_ids()
        .unwrap()
        .into_iter()
        .find(|id| id.starts_with("pixpaste-pin-"))
        .unwrap();
    assert_eq!(window_frame(&mut app, &id), (40.0, 30.0, 220.0, 140.0));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_window_enumeration_excludes_self() {
    let my_pid = std::process::id() as i32;
    let windows = nsh_app_pixpaste::platform::macos::windows::enumerate_visible_windows();
    assert!(windows.iter().all(|w| w.owner_pid != my_pid));
}
