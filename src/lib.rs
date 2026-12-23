//! Pixpaste — Ultra-lightweight native macOS screenshot & pinning tool
//! built with Rust and Native Shell (NSH).

pub mod platform;
pub mod screens;
pub mod session;
pub mod state;
pub mod ui;
pub mod update;

use nsh_core::JsonValue;
use nsh_core::access::Capabilities;
use nsh_core::desktop::{QuitMode, WindowAttributes, WindowKind, WindowPosition};
use nsh_core::element::desktop::{
    MenuItem, on_app_quit, on_reopen, quit, set_quit_mode, set_tray, tray,
    unregister_all_global_shortcuts, window as app_window,
};
use nsh_core::prelude::*;

use crate::state::AppStore;
use crate::ui::icon::{TRAY_ICON_SVG, svg_data_uri};
use crate::ui::shortcut_label;
use crate::update::UpdateState;

/// NSH native module registration (`nsh.json` `"rust"`).
#[native_module("pixpaste/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// What `nsh.json` grants the app. `nsh` reads the file itself; a plain `cargo run` and the
/// tests take it from here.
pub fn capabilities() -> Capabilities {
    serde_json::from_str(include_str!("../nsh.json"))
        .map_err(|e: serde_json::Error| e.to_string())
        .and_then(|manifest: JsonValue| Capabilities::from_json(&manifest["capabilities"]))
        .expect("nsh.json is part of the build and its capabilities are valid")
}

/// Application root: owns the menu bar tray, global shortcut, and on-demand windows.
///
/// While idle, **zero windows** are open and **zero image buffers** are resident.
#[component]
pub fn App() -> impl IntoElement {
    set_quit_mode(QuitMode::Explicit);

    platform::disable_window_animations();
    let store = AppStore::new();
    // First, so that the shortcut works while the system looks up the permissions.
    store.register_configured_shortcut();
    store.refresh_permissions();
    if store.permissions.with_untracked(|p| p.screen_recording) {
        std::thread::spawn(platform::prepare_capture);
    }

    store
        .updater
        .check_daily(move || store.config.with_untracked(|c| c.auto_check_updates));

    let tray_icon_uri = svg_data_uri(TRAY_ICON_SVG);

    // Reactive menu bar tray: updates shortcut label and active pin count cleanly.
    effect(move || {
        let shortcut_label = store.config.with(|c| shortcut_label(&c.capture_shortcut));
        let pins = store.pin_count.get();

        let mut items = vec![
            MenuItem::new(format!("截图  ({shortcut_label})")).on_select(move || {
                store.start_capture();
            }),
            MenuItem::separator(),
        ];

        if pins > 0 {
            items.push(
                MenuItem::new(format!("关闭全部贴图 ({pins})")).on_select(move || {
                    store.close_all_pins();
                }),
            );
            items.push(MenuItem::separator());
        }

        if matches!(
            store.updater.state.get(),
            UpdateState::Found { .. } | UpdateState::Ready
        ) {
            let version = store.updater.new_version.with(|v| v.version.clone());
            items.push(
                MenuItem::new(format!("更新到 {version}…")).on_select(move || {
                    store.open_settings();
                }),
            );
        }
        items.push(MenuItem::new("偏好设置…").on_select(move || {
            store.open_settings();
        }));
        items.push(MenuItem::separator());
        items.push(MenuItem::new("退出 Pixpaste").on_select(quit));

        set_tray(
            tray()
                .icon(tray_icon_uri.clone())
                .tooltip("Pixpaste")
                .menu(items),
        );
    });

    on_reopen(move || {
        store.open_settings();
    });

    on_app_quit(move || async move {
        unregister_all_global_shortcuts();
        store.cancel_capture();
    });

    let mut settings_attrs = WindowAttributes::default();
    settings_attrs.resizable = Some(false);
    settings_attrs.maximizable = Some(false);
    settings_attrs.close_on_escape = Some(true);

    // Open the Permission guidance dialog imperatively when needed.
    effect(move || {
        if store.permission_prompt_open.get() {
            let mut perm_attrs = WindowAttributes::default();
            perm_attrs.resizable = Some(false);
            perm_attrs.maximizable = Some(false);
            perm_attrs.minimizable = Some(false);
            perm_attrs.close_on_escape = Some(true);
            let _ = nsh_core::element::desktop::open_window(
                app_window()
                    .id("permission-prompt")
                    .kind(WindowKind::Dialog)
                    .title("屏幕录制权限")
                    .default_size(size(px(460.0), px(150.0)))
                    .default_position(WindowPosition::Center)
                    .attributes(perm_attrs)
                    .on_open_change(move |e| {
                        if !e.open {
                            store.permission_prompt_open.set(false);
                        }
                    })
                    .content(move || screens::permission_prompt::permission_prompt_view(store)),
            );
        }
    });

    // Declare on-demand Preferences window (closed at startup -> zero idle windows!).
    app_window()
        .id("settings")
        .kind(WindowKind::Normal)
        .title("Pixpaste 偏好设置")
        .default_size(size(px(560.0), px(512.0)))
        .default_position(WindowPosition::Center)
        .attributes(settings_attrs)
        .open(store.settings_open)
        .on_open_change(move |e| store.settings_open.set(e.open))
        .content(move || screens::settings::settings_view(store))
}

/// Standalone Settings window component for `Headless` UI testing and Light/Dark visual verification.
#[component]
pub fn SettingsPreview() -> impl IntoElement {
    let store = AppStore::new();
    store.refresh_permissions();
    let mut attrs = WindowAttributes::default();
    attrs.resizable = Some(false);
    attrs.maximizable = Some(false);
    app_window()
        .id("settings-preview")
        .kind(WindowKind::Normal)
        .title("Pixpaste 偏好设置")
        .default_size(size(px(560.0), px(512.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .content(move || screens::settings::settings_view(store))
}
