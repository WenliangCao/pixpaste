//! Central reactive application store (`AppStore`) owning configuration,
//! permissions, capture session lifecycle, floating pin windows, and global shortcuts.

use std::path::PathBuf;

use chrono::Local;
use nsh_core::desktop::{
    WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowPointerEvents,
    WindowPosition, Workspaces,
};
use nsh_core::element::desktop::{
    WindowRef, launch_at_login, open_window, register_global_shortcut, set_launch_at_login,
    unregister_all_global_shortcuts, window as app_window,
};
use nsh_core::file_dialog::{FileFilter, OpenDialog, SaveDialog};
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use pixpaste_core::config::{AppConfig, SaveBehavior};
use pixpaste_core::geometry::{DisplayInfo, Rect2f};
use pixpaste_core::platform::PermissionStatus;

use crate::platform;
use crate::screens;

const CONFIG_STORAGE_KEY: &str = "pixpaste.config.v1";

/// Active capture overlay window refs so all displays close atomically.
#[derive(Clone)]
pub struct ActiveOverlay {
    pub session_id: u64,
    pub windows: Vec<WindowRef>,
}

impl PartialEq for ActiveOverlay {
    fn eq(&self, other: &Self) -> bool {
        self.session_id == other.session_id && self.windows.len() == other.windows.len()
    }
}

/// Active floating pin window entry.
#[derive(Clone)]
pub struct ActivePin {
    pub pin_id: u64,
    pub window: WindowRef,
}

impl PartialEq for ActivePin {
    fn eq(&self, other: &Self) -> bool {
        self.pin_id == other.pin_id
    }
}

/// Registration state of the global capture shortcut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShortcutStatus {
    #[default]
    Pending,
    Active,
    Conflict,
}

/// Single source of truth for Pixpaste's reactive desktop state.
#[derive(Clone, Copy)]
pub struct AppStore {
    pub config: Signal<AppConfig>,
    pub permissions: Signal<PermissionStatus>,
    pub shortcut_status: Signal<ShortcutStatus>,
    pub settings_open: Signal<bool>,
    pub permission_prompt_open: Signal<bool>,
    pub launch_at_login_enabled: Signal<bool>,
    pub last_status: Signal<Option<SharedString>>,
    pub pin_count: Signal<usize>,
    active_overlay: Signal<Option<ActiveOverlay>>,
    active_pins: Signal<Vec<ActivePin>>,
}

impl AppStore {
    pub fn new() -> Self {
        let initial_config = load_saved_config();
        let initial_perms = platform::check_permissions();
        let store = Self {
            config: signal(initial_config),
            permissions: signal(initial_perms),
            shortcut_status: signal(ShortcutStatus::Pending),
            settings_open: signal(false),
            permission_prompt_open: signal(false),
            launch_at_login_enabled: signal(false),
            last_status: signal(None),
            pin_count: signal(0),
            active_overlay: signal(None),
            active_pins: signal(Vec::new()),
        };

        spawn(async move {
            store
                .launch_at_login_enabled
                .set(launch_at_login().await);
        });

        store
    }

    /// Refresh Screen Recording & Accessibility permission flags.
    pub fn refresh_permissions(self) {
        self.permissions.set(platform::check_permissions());
    }

    /// Mutate and persist `AppConfig`. Re-registers global shortcut if changed.
    pub fn update_config(self, mutate: impl FnOnce(&mut AppConfig)) {
        let prev_shortcut = self.config.with_untracked(|c| c.capture_shortcut.clone());
        let mut next = self.config.get_untracked();
        mutate(&mut next);
        let shortcut_changed = next.capture_shortcut != prev_shortcut;
        save_config(&next);
        self.config.set(next);
        if shortcut_changed {
            self.register_configured_shortcut();
        }
    }

    /// Reset configuration back to defaults.
    pub fn reset_config(self) {
        let defaults = AppConfig::default();
        save_config(&defaults);
        self.config.set(defaults);
        self.register_configured_shortcut();
        self.set_status("已恢复默认设置");
    }

    /// Toggle launch at login via NSH desktop API.
    pub fn toggle_launch_at_login(self, enabled: bool) {
        spawn(async move {
            if let Err(err) = set_launch_at_login(enabled).await {
                log::warn!("set_launch_at_login({enabled}) failed: {err}");
            }
            self.launch_at_login_enabled
                .set(launch_at_login().await);
        });
    }

    /// Open folder picker to set the default save directory.
    pub fn pick_save_directory(self) {
        let current = self
            .config
            .with_untracked(|c| c.save_directory.as_ref().map(PathBuf::from))
            .unwrap_or_else(platform::default_save_dir);
        spawn(async move {
            let dialog = OpenDialog::folders()
                .title("选择默认截图保存位置")
                .button_label("选择")
                .directory(current);
            if let Ok(Some(paths)) = pick_paths(dialog).await {
                if let Some(dir) = paths.into_iter().next() {
                    let s = dir.to_string_lossy().into_owned();
                    self.update_config(|c| c.save_directory = Some(s));
                    self.set_status("已更新默认保存目录");
                }
            }
        });
    }

    /// Register the configured global capture shortcut via NSH (Carbon `RegisterEventHotKey` on macOS).
    pub fn register_configured_shortcut(self) {
        unregister_all_global_shortcuts();
        let stroke = self.config.with_untracked(|c| c.capture_shortcut.clone());
        let answer = register_global_shortcut(&stroke, move || {
            self.start_capture();
        });
        spawn(async move {
            let ok = answer.await;
            self.shortcut_status.set(if ok {
                ShortcutStatus::Active
            } else {
                ShortcutStatus::Conflict
            });
            if !ok {
                log::warn!("Global shortcut `{stroke}` could not be registered (already taken?)");
            }
        });
    }

    /// Open the Settings / Preferences window (created on demand, destroyed on close).
    pub fn open_settings(self) {
        self.refresh_permissions();
        self.settings_open.set(true);
    }

    /// Begin a new multi-display frozen screenshot capture session.
    pub fn start_capture(self) {
        // If already capturing, ignore duplicate triggers.
        if self.active_overlay.with_untracked(|o| o.is_some()) {
            return;
        }

        let perms = platform::check_permissions();
        self.permissions.set(perms);
        if !perms.screen_recording {
            self.permission_prompt_open.set(true);
            return;
        }

        let prewarm_visual = self.config.with_untracked(|c| c.detect_visual_regions);
        let session = match platform::begin_capture_session(prewarm_visual) {
            Ok(s) => s,
            Err(err) => {
                log::error!("Capture failed: {err}");
                self.set_status(format!("截图失败: {err}"));
                return;
            }
        };

        let session_id = session.id;
        let mut opened_windows = Vec::with_capacity(session.displays.len());

        for (display_index, disp) in session.displays.iter().enumerate() {
            let info: DisplayInfo = disp.info.clone();
            let win_id = format!("pixpaste-capture-{session_id}-{display_index}");
            let mut attrs = WindowAttributes::default();
            attrs.frame = Some(WindowFrameStyle::None);
            attrs.level = Some(WindowLevel::ScreenSaver);
            attrs.workspaces = Some(Workspaces::All);
            attrs.pointer_events = Some(WindowPointerEvents::Auto);
            attrs.transparent = Some(false);
            attrs.shadow = Some(false);
            attrs.resizable = Some(false);
            attrs.movable = Some(false);
            attrs.minimizable = Some(false);
            attrs.maximizable = Some(false);
            attrs.closable = Some(true);
            attrs.focusable = Some(true);
            attrs.activate = Some(true);
            attrs.close_on_escape = Some(false); // Capture surface owns two-step Esc!
            attrs.close_on_blur = Some(false);

            let win = open_window(
                app_window()
                    .id(win_id)
                    .kind(WindowKind::Overlay)
                    .default_position(WindowPosition::At(point(
                        px(info.bounds.x as f32),
                        px(info.bounds.y as f32),
                    )))
                    .default_size(size(
                        px(info.bounds.width as f32),
                        px(info.bounds.height as f32),
                    ))
                    .attributes(attrs)
                    .content(move || {
                        screens::capture_overlay::capture_overlay_view(
                            self,
                            session_id,
                            display_index,
                            info.clone(),
                        )
                    }),
            );
            if let Some(w) = win {
                if display_index == 0 {
                    w.focus();
                }
                opened_windows.push(w);
            }
        }

        if opened_windows.is_empty() {
            platform::clear_capture_session();
            return;
        }

        self.active_overlay.set(Some(ActiveOverlay {
            session_id,
            windows: opened_windows,
        }));
    }

    /// Close all capture overlay windows and immediately release all full-screen image buffers!
    pub fn cancel_capture(self) {
        let overlay = self.active_overlay.with_untracked(|o| o.clone());
        self.active_overlay.set(None);
        if let Some(ov) = overlay {
            for w in ov.windows {
                w.close();
            }
        }
        platform::clear_capture_session();
    }

    /// Execute Copy / Pin / Save / Cancel on a selected region.
    pub fn finish_capture_action(
        self,
        session_id: u64,
        display_index: usize,
        rect: Rect2f,
        action: &str,
    ) {
        match action {
            "copy" => {
                match platform::copy_selection(session_id, display_index, rect) {
                    Ok((w, h)) => {
                        self.set_status(format!("已复制 {w} × {h} 到剪贴板"));
                    }
                    Err(e) => {
                        log::error!("Copy failed: {e}");
                        self.set_status(format!("复制失败: {e}"));
                    }
                }
                self.cancel_capture();
            }
            "pin" => {
                match platform::create_pin_from_selection(session_id, display_index, rect) {
                    Ok(pin) => {
                        self.cancel_capture();
                        self.open_pin_window(pin);
                    }
                    Err(e) => {
                        log::error!("Pin failed: {e}");
                        self.set_status(format!("贴图失败: {e}"));
                        self.cancel_capture();
                    }
                }
            }
            "save" => {
                // Crop first, immediately drop full-screen capture buffers, then save!
                let cropped = platform::crop_from_session(session_id, display_index, rect);
                self.cancel_capture();
                match cropped {
                    Ok((img, info, _)) => {
                        self.save_cropped_image(img, info.scale_factor);
                    }
                    Err(e) => {
                        log::error!("Crop for save failed: {e}");
                        self.set_status(format!("保存失败: {e}"));
                    }
                }
            }
            _ => {
                self.cancel_capture();
            }
        }
    }

    /// Save a cropped image via Quick Save or native macOS Save dialog.
    pub fn save_cropped_image(self, image: platform::SafeCGImage, scale_factor: f64) {
        let cfg = self.config.get_untracked();
        let ts = Local::now().format("%Y%m%d_%H%M%S").to_string();
        let file_name = cfg.default_filename(&ts);
        let dir = cfg
            .save_directory
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(platform::default_save_dir);

        if cfg.save_behavior == SaveBehavior::QuickSave {
            let target = dir.join(&file_name);
            match platform::save_image(
                &image,
                &target,
                cfg.image_format,
                scale_factor,
                cfg.jpeg_quality,
            ) {
                Ok(_) => self.set_status(format!("已保存 {}", target.display())),
                Err(e) => self.set_status(format!("保存失败: {e}")),
            }
            return;
        }

        let ext = cfg.image_format.extension().to_owned();
        let filter_name = cfg.image_format.display_name().to_owned();
        spawn(async move {
            let dialog = SaveDialog::new()
                .title("保存截图")
                .button_label("保存")
                .file_name(file_name)
                .directory(dir)
                .filter(FileFilter::new(filter_name, [ext]));
            match pick_save_path(dialog).await {
                Ok(Some(path)) => {
                    match platform::save_image(
                        &image,
                        &path,
                        cfg.image_format,
                        scale_factor,
                        cfg.jpeg_quality,
                    ) {
                        Ok(_) => self.set_status(format!("已保存 {}", path.display())),
                        Err(e) => self.set_status(format!("保存失败: {e}")),
                    }
                }
                Ok(None) => {}
                Err(e) => self.set_status(format!("打开保存对话框失败: {e}")),
            }
        });
    }

    /// Open a floating always-on-top borderless pin window at the exact captured coordinates.
    pub fn open_pin_window(self, pin: platform::PinImageData) {
        let pin_id = pin.id;
        let bounds = pin.initial_bounds;
        let width = bounds.width.max(24.0) as f32;
        let height = bounds.height.max(24.0) as f32;
        let ratio = (width / height).max(0.05);
        let pin_shadow = self.config.with_untracked(|c| c.pin_shadow);

        let mut attrs = WindowAttributes::default();
        attrs.frame = Some(WindowFrameStyle::None);
        attrs.level = Some(WindowLevel::Floating);
        attrs.workspaces = Some(Workspaces::All);
        attrs.shadow = Some(pin_shadow);
        attrs.transparent = Some(false);
        attrs.resizable = Some(true);
        attrs.movable = Some(true);
        attrs.minimizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.closable = Some(true);
        attrs.focusable = Some(true);
        attrs.activate = Some(false);
        attrs.aspect_ratio = Some(Some(ratio));
        attrs.min_size = Some(Some(size(px(24.0), px(24.0))));

        let win = open_window(
            app_window()
                .id(format!("pixpaste-pin-{pin_id}"))
                .kind(WindowKind::Panel)
                .default_position(WindowPosition::At(point(
                    px(bounds.x as f32),
                    px(bounds.y as f32),
                )))
                .default_size(size(px(width), px(height)))
                .attributes(attrs)
                .on_open_change(move |e| {
                    if !e.open {
                        self.cleanup_closed_pin(pin_id);
                    }
                })
                .content(move || screens::pin_window::pin_window_view(self, pin_id)),
        );

        if let Some(w) = win {
            self.active_pins.update(|list| {
                list.push(ActivePin { pin_id, window: w });
            });
            self.pin_count.set(self.active_pins.with_untracked(Vec::len));
        } else {
            platform::remove_pin_image(pin_id);
        }
    }

    /// Close a specific floating pin window and immediately reclaim its image memory.
    pub fn close_pin(self, pin_id: u64) {
        let target = self
            .active_pins
            .with_untracked(|list| list.iter().find(|p| p.pin_id == pin_id).cloned());
        self.cleanup_closed_pin(pin_id);
        if let Some(p) = target {
            p.window.close();
        }
    }

    /// Close every open floating pin window.
    pub fn close_all_pins(self) {
        let pins = self.active_pins.with_untracked(Clone::clone);
        self.active_pins.set(Vec::new());
        self.pin_count.set(0);
        for p in pins {
            p.window.close();
        }
        platform::clear_all_pin_images();
    }

    fn cleanup_closed_pin(self, pin_id: u64) {
        self.active_pins.update(|list| list.retain(|p| p.pin_id != pin_id));
        self.pin_count.set(self.active_pins.with_untracked(Vec::len));
        platform::remove_pin_image(pin_id);
    }

    /// Copy an active pin's lossless `CGImage` back to the clipboard.
    pub fn copy_pin(self, pin_id: u64) {
        #[cfg(target_os = "macos")]
        if let Some(pin) = platform::get_pin_image(pin_id) {
            if let Err(e) =
                platform::copy_cg_image_to_clipboard(pin.image.as_cg_image(), pin.scale_factor)
            {
                self.set_status(format!("复制贴图失败: {e}"));
            } else {
                self.set_status("已复制贴图到剪贴板");
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = pin_id;
    }

    /// Save an active pin's lossless `CGImage` to disk.
    pub fn save_pin(self, pin_id: u64) {
        if let Some(pin) = platform::get_pin_image(pin_id) {
            self.save_cropped_image(pin.image, pin.scale_factor);
        }
    }

    pub fn set_status(self, msg: impl Into<SharedString>) {
        self.last_status.set(Some(msg.into()));
    }
}

fn load_saved_config() -> AppConfig {
    Storage::get_item(CONFIG_STORAGE_KEY)
        .and_then(|raw| serde_json::from_str::<AppConfig>(&raw).ok())
        .unwrap_or_default()
}

fn save_config(cfg: &AppConfig) {
    if let Ok(raw) = serde_json::to_string(cfg) {
        let _ = Storage::set_item(CONFIG_STORAGE_KEY, raw);
    }
}
