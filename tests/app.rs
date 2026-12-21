//! NSH Headless UI integration tests + macOS window list test.

use std::time::Duration;

use nsh_app_pixpaste::platform::PinImageData;
use nsh_app_pixpaste::state::AppStore;
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use pixpaste_core::{Rect2f, RgbaImage};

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
/// only system whose key presses the headless driver gives to a focused view.
fn start_desktop<C: Component>() -> Headless
where
    C::Props: Default,
{
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<C>());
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

fn pin_frame(app: &mut Headless) -> (f32, f32, f32, f32) {
    let b = app.window_state(PIN_WINDOW).unwrap().unwrap().bounds;
    (b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0)
}

#[test]
fn a_pin_zooms_around_its_center_copies_and_closes() {
    let mut app = start_desktop::<PinPreview>();
    app.wait_for("label:贴图").unwrap();
    app.wait_for("1 pins, ").unwrap();
    assert_eq!(pin_frame(&mut app), (500.0, 300.0, 300.0, 200.0));

    // A wheel turned up (negative, as in the DOM) zooms in, 0 goes back.
    app.wheel("label:贴图", point(px(0.0), px(-20.0))).unwrap();
    assert_eq!(pin_frame(&mut app), (485.0, 290.0, 330.0, 220.0));
    app.press("label:贴图").unwrap();
    app.press_key("0").unwrap();
    assert_eq!(pin_frame(&mut app), (500.0, 300.0, 300.0, 200.0));

    app.press_key("meta+c").unwrap();
    app.wait_for("1 pins, 已复制贴图到剪贴板").unwrap();

    app.right_click("label:贴图").unwrap();
    app.choose_menu_item("关闭贴图").unwrap();
    app.wait_for_gone("label:贴图", Duration::from_secs(2))
        .unwrap();
    app.wait_for("0 pins, 已复制贴图到剪贴板").unwrap();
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
