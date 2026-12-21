//! Pixpaste — Ultra-lightweight native macOS screenshot & pinning tool
//! built with Rust and Native Shell (NSH).

pub mod platform;
pub mod screens;
pub mod state;
pub mod ui;

use nsh_core::desktop::{QuitMode, WindowAttributes, WindowKind, WindowPosition};
use nsh_core::element::desktop::{
    MenuItem, on_app_quit, on_reopen, quit, set_quit_mode, set_tray, tray,
    unregister_all_global_shortcuts, window as app_window,
};
use nsh_core::prelude::*;

use crate::state::AppStore;
use crate::ui::icon::{TRAY_ICON_SVG, svg_data_uri};

/// NSH native module registration (`nsh.json` `"rust"`).
#[native_module("pixpaste/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// Register Pixpaste's zero-copy macOS `NSView` / `CALayer` components for `nsh run` & `nsh package`.
#[cfg(target_os = "macos")]
#[native_components(macos)]
fn components(components: &nsh_platform_macos::Components) {
    platform::register_native_components(components);
}

/// Application root: owns the menu bar tray, global shortcut, and on-demand windows.
///
/// While idle, **zero windows** are open and **zero image buffers** are resident.
#[component]
pub fn App() -> impl IntoElement {
    set_quit_mode(QuitMode::Explicit);

    let store = AppStore::new();
    store.register_configured_shortcut();

    let tray_icon_uri = svg_data_uri(TRAY_ICON_SVG);

    // Reactive menu bar tray: updates shortcut label and active pin count cleanly.
    effect(move || {
        let shortcut_label = store.config.with(|c| c.capture_shortcut.to_uppercase());
        let pins = store.pin_count.get();

        let mut items = vec![
            MenuItem::new(format!("截屏  ({shortcut_label})")).on_select(move || {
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

        items.push(MenuItem::new("偏好设置…").on_select(move || {
            store.open_settings();
        }));
        items.push(MenuItem::separator());
        items.push(MenuItem::new("退出 Pixpaste").on_select(quit));

        set_tray(
            tray()
                .icon(tray_icon_uri.clone())
                .tooltip("Pixpaste — 点击或按快捷键开始截屏")
                .menu(items),
        );
    });

    on_reopen(move || {
        store.open_settings();
    });

    on_app_quit(move || async move {
        unregister_all_global_shortcuts();
        platform::clear_capture_session();
        platform::clear_all_pin_images();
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
                    .default_size(size(px(460.0), px(250.0)))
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
        .default_size(size(px(620.0), px(580.0)))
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
    let mut attrs = WindowAttributes::default();
    attrs.resizable = Some(false);
    attrs.maximizable = Some(false);
    app_window()
        .id("settings-preview")
        .kind(WindowKind::Normal)
        .title("Pixpaste 偏好设置")
        .default_size(size(px(620.0), px(580.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .content(move || screens::settings::settings_view(store))
}

