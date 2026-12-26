//! The real UI, headless, and the macOS window list.

use std::cell::RefCell;
use std::sync::{Arc, Weak};
use std::time::Duration;

use nsh_app_pixpaste::screens::settings::settings_view;
use nsh_app_pixpaste::session::{CaptureSession, CapturedDisplay, PinImageData};
use nsh_app_pixpaste::state::AppStore;
use nsh_app_pixpaste::update::{NewVersion, UpdateState};
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::DragOptions;
use nsh_testing::Headless;
use pixpaste_core::{
    DisplayInfo, ImageFormat, Point2f, Rect2f, RgbaImage, SaveBehavior, WindowCandidate,
};

#[test]
fn settings_tabs_selects_switches_and_reset_work_end_to_end() {
    let mut app = Headless::start(EngineConfig::new(Root::of::<
        nsh_app_pixpaste::SettingsPreview,
    >()))
    .expect("headless SettingsPreview should start");

    // 1. Default General & Shortcuts tab renders cleanly.
    app.wait_for("登录时启动").unwrap();
    app.wait_for("F1").unwrap();

    // 2. Switch to the capture tab and toggle its switches.
    app.press("截图").unwrap();
    app.wait_for("自动识别").unwrap();
    app.wait_for("画面区域").unwrap();
    app.press("label:识别画面区域").unwrap();
    app.press("label:放大镜").unwrap();

    // 3. Switch to Save & Pin tab, test both Select popups and Pin switches.
    app.press("保存与贴图").unwrap();
    app.wait_for("默认位置").unwrap();
    app.press("label:图片格式").unwrap();
    app.wait_for("TIFF").unwrap();
    app.press("TIFF").unwrap();

    app.press("label:保存方式").unwrap();
    app.wait_for("直接存到默认位置").unwrap();
    app.press("直接存到默认位置").unwrap();

    app.press("label:贴图阴影").unwrap();
    app.press("label:双击贴图关闭").unwrap();
    app.press("label:滚轮缩放贴图").unwrap();

    // 4. Switch to the Permissions tab.
    app.press("权限").unwrap();
    app.wait_for("屏幕录制").unwrap();

    // 5. Reset defaults restores F1.
    app.press("通用").unwrap();
    app.press("恢复所有默认设置").unwrap();
    app.wait_for("F1").unwrap();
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

/// One 300 x 200 pt pin at (500, 300), and the last error of the store.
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
            "{} pins, error: {:?}",
            store.pin_count.get(),
            store.last_error.get()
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
    app.wait_for("1 pins, error: None").unwrap();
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
    app.wait_for("1 pins, error: None").unwrap();

    app.right_click("label:贴图").unwrap();
    app.choose_menu_item("关闭贴图").unwrap();
    app.wait_for_gone("label:贴图", Duration::from_secs(2))
        .unwrap();
    app.wait_for("0 pins, error: None").unwrap();
}

/// A pin of a strip of 100 x 10 pt at (200, 150).
#[component]
fn StripPin() -> impl IntoElement {
    AppStore::new().open_pin_window(PinImageData {
        id: 1,
        image: RgbaImage::new(200, 20, vec![200; 200 * 20 * 4]).unwrap(),
        scale_factor: 2.0,
        initial_bounds: Rect2f::new(200.0, 150.0, 100.0, 10.0),
    });
    view()
}

#[test]
fn a_pin_of_a_thin_strip_keeps_its_size_and_proportions() {
    let strip = (200.0, 150.0, 100.0, 10.0);
    let mut app = start_desktop::<StripPin>();
    app.wait_for("label:贴图").unwrap();
    assert_eq!(window_frame(&mut app, PIN_WINDOW), strip);
    app.press("label:贴图").unwrap();
    // It is as small as a pin gets already.
    app.press_key("-").unwrap();
    assert_eq!(window_frame(&mut app, PIN_WINDOW), strip);
    app.press_key("=").unwrap();
    let (_, _, width, height) = window_frame(&mut app, PIN_WINDOW);
    assert!((width - 112.0).abs() < 0.01 && (height - 11.2).abs() < 0.01);
    app.press_key("0").unwrap();
    assert_eq!(window_frame(&mut app, PIN_WINDOW), strip);
}

thread_local! {
    /// The frozen display of [`OverlayPreview`], as long as anything holds it.
    static FROZEN: RefCell<Option<Weak<CapturedDisplay>>> = const { RefCell::new(None) };
}

const OVERLAY: &str = "label:截图选区";

/// A frozen 400 x 300 pt Retina display with one 220 x 140 pt window at (40, 30), and the
/// pointer over that window.
#[component]
fn OverlayPreview() -> impl IntoElement {
    frozen_overlay(AppStore::new())
}

fn frozen_overlay(store: AppStore) -> impl IntoElement {
    // Only the test's own window counts, not what is really on the screen.
    store.config.update(|c| {
        c.detect_accessibility = false;
        c.save_behavior = SaveBehavior::AskEveryTime;
    });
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
        // No real window has it: taking it must not wait for ScreenCaptureKit.
        id: u32::MAX,
        owner_pid: 1,
        owner_name: "App".to_owned(),
        title: String::new(),
        bounds: Rect2f::new(40.0, 30.0, 220.0, 140.0),
        layer: 0,
        alpha: 1.0,
    };
    let session = CaptureSession::new(vec![display], vec![window]);
    FROZEN.with_borrow_mut(|f| *f = Some(Arc::downgrade(&session.displays[0])));
    store.open_overlay(session, Some(Point2f::new(100.0, 80.0)));
    let held = signal(true);
    view()
        .child(text(move || format!("error: {:?}", store.last_error.get())))
        .child(text(move || format!("pixels held: {}", held.get())))
        .child(
            view()
                .label("look at the pixels")
                .on_press(move |_: &PressEvent| {
                    held.set(FROZEN.with_borrow(|f| f.as_ref().unwrap().strong_count() > 0));
                })
                .child(text("look")),
        )
}

/// A red display of 400 x 300 pt and a blue one on its right, and the pointer on the first
/// column of the blue one.
#[component]
fn TwoDisplays() -> impl IntoElement {
    let store = AppStore::new();
    store.config.update(|c| c.detect_accessibility = false);
    let display = |id: u32, x: f64, color: [u8; 4]| {
        let info = DisplayInfo {
            id,
            name: format!("Test {id}"),
            bounds: Rect2f::new(x, 0.0, 400.0, 300.0),
            scale_factor: 2.0,
            pixel_width: 800,
            pixel_height: 600,
            is_primary: id == 1,
        };
        CapturedDisplay::new(
            info,
            RgbaImage::new(800, 600, color.repeat(800 * 600)).unwrap(),
        )
    };
    let displays = vec![
        display(1, 0.0, [255, 0, 0, 255]),
        display(2, 400.0, [0, 0, 255, 255]),
    ];
    store.open_overlay(
        CaptureSession::new(displays, Vec::new()),
        Some(Point2f::new(400.0, 80.0)),
    );
    view()
}

#[test]
fn only_the_display_under_the_pointer_shows_the_magnifier_and_has_the_keys() {
    let mut app = start_desktop::<TwoDisplays>();
    app.wait_for("#0000FF").unwrap();
    app.wait_for("0, 160").unwrap();
    assert!(!app.shows("#FF0000"));
    let focused: Vec<_> = app
        .window_ids()
        .unwrap()
        .into_iter()
        .filter(|id| id.starts_with("pixpaste-capture-"))
        .map(|id| app.window_state(&id).unwrap().unwrap().focused)
        .collect();
    assert_eq!(focused, [false, true]);
}

#[test]
fn a_closed_capture_frees_its_frozen_pixels() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for(OVERLAY).unwrap();
    app.press_key("escape").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
    app.press("label:look at the pixels").unwrap();
    app.wait_for("pixels held: false").unwrap();
}

#[test]
fn a_capture_picks_the_window_under_the_pointer_and_copies_it() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for("窗口 · 440 × 280  1/2").unwrap();
    app.wait_for("#0B84FF").unwrap();
    app.wait_for("200, 160").unwrap();

    // Tab goes out to the display and back.
    app.press_key("tab").unwrap();
    app.wait_for("屏幕 · 800 × 600  2/2").unwrap();
    app.press_key("tab").unwrap();
    app.press_key("c").unwrap();
    app.wait_for("text:error: None").unwrap();
    assert_eq!(app.screen().clipboard(), Some("#0B84FF"));

    // A click takes the window; the arrows move it, and with Shift resize it.
    app.drag(OVERLAY, Point::default(), DragOptions::default())
        .unwrap();
    app.wait_for("440 × 280").unwrap();
    app.wait_for("贴图").unwrap();
    app.press_key("shift+right").unwrap();
    app.wait_for("442 × 280").unwrap();

    app.press("复制").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
    app.wait_for("text:error: None").unwrap();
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
fn the_mosaic_tool_covers_a_dragged_area_until_command_z() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for(OVERLAY).unwrap();
    // A click takes the window.
    app.drag(OVERLAY, Point::default(), DragOptions::default())
        .unwrap();
    app.wait_for("440 × 280").unwrap();

    app.press("打码").unwrap();
    // From the center (200, 150), inside the window, to (240, 165).
    app.drag(OVERLAY, point(px(40.0), px(15.0)), DragOptions::default())
        .unwrap();
    app.wait_for("label:打码区域").unwrap();
    // The drag covered an area; the selection stayed.
    app.wait_for("440 × 280").unwrap();
    app.press_key("cmd+z").unwrap();
    app.wait_for_gone("label:打码区域", Duration::from_secs(2))
        .unwrap();

    app.drag(OVERLAY, point(px(40.0), px(15.0)), DragOptions::default())
        .unwrap();
    app.wait_for("label:打码区域").unwrap();
    app.press("复制").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
    app.wait_for("text:error: None").unwrap();
}

#[test]
fn a_press_on_the_toolbar_leaves_the_keys_to_the_capture() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for(OVERLAY).unwrap();
    app.drag(OVERLAY, Point::default(), DragOptions::default())
        .unwrap();
    app.press("打码").unwrap();
    // The first clears the selection, the second leaves.
    app.press_key("escape").unwrap();
    app.wait_for_gone("打码", Duration::from_secs(2)).unwrap();
    app.press_key("escape").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
}

#[test]
fn saving_asks_where_and_takes_the_format_from_the_name_chosen() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("saved-capture-{}.jpg", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = start_desktop::<OverlayPreview>();
    app.on_save_dialog(Some(path.clone())).unwrap();
    app.wait_for(OVERLAY).unwrap();
    app.drag(OVERLAY, Point::default(), DragOptions::default())
        .unwrap();
    app.wait_for("440 × 280").unwrap();
    app.press("保存").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !path.exists() && std::time::Instant::now() < deadline {
        app.wait(Duration::from_millis(50)).unwrap();
    }
    let bytes = std::fs::read(&path).expect("the capture was not saved");
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "not a JPEG");
    let Some(nsh_core::file_dialog::FileRequest::SaveDialog(dialog)) =
        app.screen().file_requests().first().cloned()
    else {
        panic!("no save dialog was shown");
    };
    let name = dialog.file_name.unwrap();
    assert!(
        name.starts_with("Pixpaste_") && name.ends_with(".png") && name.len() == 32,
        "{name}"
    );
    std::fs::remove_file(&path).unwrap();
}

/// Two pictures and a button that saves both, one right after the other.
#[component]
fn TwoSaves() -> impl IntoElement {
    let store = AppStore::new();
    store.config.update(|c| {
        c.save_behavior = SaveBehavior::QuickSave;
        c.save_directory = Some(two_saves_dir().to_string_lossy().into_owned());
    });
    view()
        .child(
            view()
                .label("save both")
                .on_press(move |_: &PressEvent| {
                    for shade in [10, 20] {
                        store.save_cropped_image(flat(shade), 2.0);
                    }
                })
                .child(text("save")),
        )
        .child(text(move || format!("error: {:?}", store.last_error.get())))
}

fn two_saves_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("two-saves-{}", std::process::id()))
}

fn flat(shade: u8) -> RgbaImage {
    RgbaImage::new(6, 4, [shade, shade, shade, 255].repeat(24)).unwrap()
}

#[test]
fn captures_saved_within_one_second_are_all_kept() {
    let dir = two_saves_dir();
    let mut app = start_desktop::<TwoSaves>();
    app.wait_for("save").unwrap();
    app.press("label:save both").unwrap();
    app.wait_for("text:error: None").unwrap();
    let saved: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|file| std::fs::read(file.unwrap().path()).unwrap())
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(saved.len(), 2);
    for shade in [10, 20] {
        let png = flat(shade).encode(ImageFormat::Png, 2.0, 92).unwrap();
        assert!(saved.contains(&png), "the picture of shade {shade} is gone");
    }
}

#[test]
fn pinning_a_region_leaves_it_where_it_was() {
    let mut app = start_desktop::<OverlayPreview>();
    app.wait_for(OVERLAY).unwrap();
    app.press_key("t").unwrap();
    app.wait_for("label:贴图").unwrap();
    app.wait_for_gone(OVERLAY, Duration::from_secs(2)).unwrap();
    let id = pin_id(&mut app);
    assert_eq!(window_frame(&mut app, &id), (40.0, 30.0, 220.0, 140.0));
}

fn pin_id(app: &mut Headless) -> String {
    let ids = app.window_ids().unwrap();
    ids.into_iter()
        .find(|id| id.starts_with("pixpaste-pin-"))
        .unwrap()
}

/// [`OverlayPreview`] where a double click does not copy.
#[component]
fn SingleClickPreview() -> impl IntoElement {
    let store = AppStore::new();
    store.config.update(|c| c.double_click_to_copy = false);
    frozen_overlay(store)
}

#[test]
fn a_quick_drag_after_a_click_moves_the_selection_when_a_double_click_does_not_copy() {
    let mut app = start_desktop::<SingleClickPreview>();
    app.wait_for(OVERLAY).unwrap();
    // The press of the drag is the second within the time of a double click.
    app.drag(OVERLAY, Point::default(), DragOptions::default())
        .unwrap();
    app.drag(OVERLAY, point(px(20.0), px(0.0)), DragOptions::default())
        .unwrap();
    app.press_key("t").unwrap();
    app.wait_for("label:贴图").unwrap();
    let id = pin_id(&mut app);
    assert_eq!(window_frame(&mut app, &id), (60.0, 30.0, 220.0, 140.0));
}

#[test]
fn the_arrow_keys_move_through_the_pages_of_the_settings() {
    let mut app = start_desktop::<nsh_app_pixpaste::SettingsPreview>();
    app.wait_for("F1").unwrap();
    // Tab goes to the sidebar first, and the arrows stay in it.
    app.press_key("tab").unwrap();
    app.press_key("down").unwrap();
    app.press_key("enter").unwrap();
    app.wait_for("自动识别").unwrap();
    app.press_key("up").unwrap();
    app.press_key("enter").unwrap();
    app.wait_for("登录时启动").unwrap();
    app.wait_for_gone("自动识别", Duration::from_secs(2))
        .unwrap();
}

/// What the menu bar does, on a press.
#[component]
fn SettingsOpener() -> impl IntoElement {
    let store = AppStore::new();
    nsh_base::button()
        .on_press(move || store.open_settings())
        .child(text("设置…"))
}

#[test]
fn the_settings_take_the_focus_each_time_they_are_opened() {
    let mut app = start_desktop::<SettingsOpener>();
    app.wait_for("设置…").unwrap();
    // The press gives the focus to the window it is in. The second time, the settings are
    // open already.
    for _ in 0..2 {
        app.press("设置…").unwrap();
        app.wait_for("登录时启动").unwrap();
        assert!(app.window_state("settings").unwrap().unwrap().focused);
    }
}

#[component]
fn PermissionPrompt() -> impl IntoElement {
    AppStore::new().open_permission_prompt();
    view()
}

#[test]
fn the_permission_prompt_closes() {
    let mut app = start_desktop::<PermissionPrompt>();
    app.wait_for("打开系统设置").unwrap();
    assert!(
        app.window_state("permission-prompt")
            .unwrap()
            .unwrap()
            .focused
    );
    app.press("关闭").unwrap();
    app.wait_for_gone("打开系统设置", Duration::from_secs(2))
        .unwrap();
}

#[test]
fn a_shortcut_is_recorded_from_the_keys_pressed() {
    let mut app = start_desktop::<nsh_app_pixpaste::SettingsPreview>();
    let field = "label:截图快捷键";
    app.wait_for("F1").unwrap();

    // A bare letter would be taken from every other app. Escape keeps the old keys.
    app.press(field).unwrap();
    app.wait_for("按下快捷键").unwrap();
    app.press_key("k").unwrap();
    app.wait_for("需要加 ⌃、⌥ 或 ⌘").unwrap();
    app.press_key("escape").unwrap();
    app.wait_for("F1").unwrap();

    app.press(field).unwrap();
    app.press_key("alt+shift+k").unwrap();
    app.wait_for("Alt+Shift+K").unwrap();
    app.press(field).unwrap();
    app.press_key("f6").unwrap();
    app.wait_for("F6").unwrap();

    // Going elsewhere ends a recording too.
    app.press(field).unwrap();
    app.wait_for("按下快捷键").unwrap();
    app.press("权限").unwrap();
    app.press("通用").unwrap();
    app.wait_for("F6").unwrap();
}

#[test]
fn recording_again_before_the_system_answered_is_no_conflict() {
    // No system answers a headless app, so the keys recorded first stay unanswered.
    let mut app = start_desktop::<nsh_app_pixpaste::SettingsPreview>();
    let field = "label:截图快捷键";
    app.wait_for("F1").unwrap();
    app.press(field).unwrap();
    app.press_key("f6").unwrap();
    app.wait_for("F6").unwrap();
    app.press(field).unwrap();
    app.wait_for("按下快捷键").unwrap();
    app.wait(Duration::from_millis(200)).unwrap();
    assert!(!app.shows("已被占用"));
}

#[test]
fn closing_the_window_during_a_recording_ends_it_cleanly() {
    // The engine catches a panic in a binding and goes on, so watch for one.
    static PANICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICKED.store(true, std::sync::atomic::Ordering::SeqCst);
        report(info);
    }));

    let mut app = start_desktop::<nsh_app_pixpaste::SettingsPreview>();
    app.wait_for("F1").unwrap();
    app.press("label:截图快捷键").unwrap();
    app.wait_for("按下快捷键").unwrap();
    app.press_window_close("settings-preview").unwrap();
    app.wait_for_gone("按下快捷键", Duration::from_secs(2))
        .unwrap();
    assert!(!PANICKED.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn the_versions_of_the_package_and_the_crate_agree() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../nsh.json")).unwrap();
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
}

/// The settings of an installed release that found version 9.9.9, and a button for each
/// step of the update after that.
#[component]
fn UpdatePreview() -> impl IntoElement {
    let store = AppStore::new();
    let updater = store.updater;
    updater.new_version.set(NewVersion {
        version: "9.9.9".to_owned(),
        notes: "贴图更清楚".to_owned(),
    });
    updater.state.set(UpdateState::Idle);
    let steps = [
        ("found", UpdateState::Found { installable: true }),
        ("read-only", UpdateState::Found { installable: false }),
        ("downloading", UpdateState::Downloading { percent: 43 }),
        ("ready", UpdateState::Ready),
        ("newest", UpdateState::UpToDate),
    ];
    view()
        .flex_1()
        .child(view().flex_row().children(steps.map(|(name, state)| {
            view()
                .label(name)
                .on_press(move |_: &PressEvent| updater.state.set(state.clone()))
                .child(text(name))
        })))
        .child(settings_view(store))
}

#[test]
fn an_update_offers_what_can_be_done_at_each_step() {
    let mut app = Headless::start(EngineConfig::new(Root::of::<UpdatePreview>())).unwrap();
    app.wait_for("检查更新").unwrap();
    app.wait_for("label:自动检查更新").unwrap();
    let gone = Duration::from_secs(2);

    app.press("label:read-only").unwrap();
    app.wait_for("要更新到 9.9.9，先把 Pixpaste 移到「应用程序」文件夹")
        .unwrap();
    app.wait_for_gone("检查更新", gone).unwrap();
    app.press("label:found").unwrap();
    app.wait_for("更新到 9.9.9").unwrap();
    app.wait_for("贴图更清楚").unwrap();
    app.press("label:downloading").unwrap();
    app.wait_for("正在下载 43%").unwrap();
    app.wait_for_gone("更新到 9.9.9", gone).unwrap();
    app.press("label:ready").unwrap();
    app.wait_for("重新启动以更新").unwrap();
    app.press("label:newest").unwrap();
    app.wait_for("已是最新版本").unwrap();
    app.wait_for("检查更新").unwrap();
    app.wait_for_gone("贴图更清楚", gone).unwrap();
}
