//! Central reactive application store (`AppStore`) owning configuration,
//! permissions, capture session lifecycle, floating pin windows, and global shortcuts.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Local;
use nsh_core::desktop::{
    WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowPointerEvents,
    WindowPosition, Workspaces,
};
use nsh_core::element::desktop::{
    WindowRef, launch_at_login, open_window, register_global_shortcut, set_launch_at_login,
    unregister_all_global_shortcuts, window as app_window,
};
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use pixpaste_core::RgbaImage;
use pixpaste_core::config::{AppConfig, ImageFormat, SaveBehavior};
use pixpaste_core::geometry::{Point2f, Rect2f, display_under};
use pixpaste_core::pin::PinView;
use pixpaste_core::platform::PermissionStatus;

use crate::platform;
use crate::screens;
use crate::session::{CaptureSession, CapturedDisplay, Mosaic, PinImageData, default_save_dir};
use crate::update::Updater;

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

/// What to do with the selected region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureAction {
    Copy,
    Pin,
    Save,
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
    /// As last asked; none before `refresh_permissions`, which takes some milliseconds.
    pub permissions: Signal<PermissionStatus>,
    pub shortcut_status: Signal<ShortcutStatus>,
    pub launch_at_login_enabled: Signal<bool>,
    /// What went wrong last, until the next capture or change of a setting.
    pub last_error: Signal<Option<SharedString>>,
    pub pin_count: Signal<usize>,
    pub updater: Updater,
    active_overlay: Signal<Option<ActiveOverlay>>,
    active_pins: Signal<Vec<ActivePin>>,
    /// The latest registration of the capture shortcut; earlier ones answer late.
    shortcut_attempt: Signal<u64>,
    /// The app: what must outlive the window it was started from belongs to it.
    owner: Owner,
}

impl AppStore {
    pub fn new() -> Self {
        let initial_config = load_saved_config();
        let store = Self {
            config: signal(initial_config),
            permissions: signal(PermissionStatus::default()),
            shortcut_status: signal(ShortcutStatus::Pending),
            launch_at_login_enabled: signal(false),
            last_error: signal(None),
            pin_count: signal(0),
            updater: Updater::new(),
            active_overlay: signal(None),
            active_pins: signal(Vec::new()),
            shortcut_attempt: signal(0),
            owner: Owner::current(),
        };

        spawn(async move {
            store.launch_at_login_enabled.set(launch_at_login().await);
        });

        store
    }

    /// Refresh Screen Recording & Accessibility permission flags.
    pub fn refresh_permissions(self) {
        self.permissions.set(platform::check_permissions());
    }

    /// Mutate and persist `AppConfig`. Re-registers global shortcut if changed.
    pub fn update_config(self, mutate: impl FnOnce(&mut AppConfig)) {
        self.last_error.set(None);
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
        self.last_error.set(None);
    }

    /// Toggle launch at login via NSH desktop API.
    pub fn toggle_launch_at_login(self, enabled: bool) {
        spawn(async move {
            if let Err(err) = set_launch_at_login(enabled).await {
                log::warn!("set_launch_at_login({enabled}) failed: {err}");
            }
            self.launch_at_login_enabled.set(launch_at_login().await);
        });
    }

    /// Look for a newer version now.
    pub fn check_for_update(self) {
        self.last_error.set(None);
        self.updater
            .check(move |e| self.report_error(format!("检查更新失败: {e}")));
    }

    /// Download the version found.
    pub fn download_update(self) {
        self.last_error.set(None);
        self.updater
            .download(move |e| self.report_error(format!("下载更新失败: {e}")));
    }

    /// Install the downloaded version and restart into it.
    pub fn install_update(self) {
        self.last_error.set(None);
        self.updater
            .install_and_restart(move |e| self.report_error(format!("安装更新失败: {e}")));
    }

    /// Open folder picker to set the default save directory.
    pub fn pick_save_directory(self) {
        let current = self
            .config
            .with_untracked(|c| c.save_directory.as_ref().map(PathBuf::from))
            .unwrap_or_else(default_save_dir);
        spawn(async move {
            let chosen = file_dialog()
                .title("选择默认截图保存位置")
                .button_label("选择")
                .directory(current)
                .open_folder()
                .await;
            if let Ok(Some(dir)) = chosen {
                let s = dir.to_string_lossy().into_owned();
                self.update_config(|c| c.save_directory = Some(s));
            }
        });
    }

    /// Lets the keys of the capture shortcut through while another one is recorded.
    pub fn pause_shortcut(self) {
        // Taking back a registration answers it with `false`, which is no conflict.
        self.next_shortcut_attempt();
        unregister_all_global_shortcuts();
    }

    /// The number of a new attempt; the answers to those before it no longer count.
    fn next_shortcut_attempt(self) -> u64 {
        let attempt = self.shortcut_attempt.get_untracked() + 1;
        self.shortcut_attempt.set(attempt);
        attempt
    }

    /// Takes `new` as the capture shortcut, if there is one, and listens again.
    pub fn resume_shortcut(self, new: Option<String>) {
        match new {
            // Registers the new keys.
            Some(new) if self.config.with_untracked(|c| c.capture_shortcut != new) => {
                self.update_config(|c| c.capture_shortcut = new);
            }
            _ => self.register_configured_shortcut(),
        }
    }

    /// Register the configured global capture shortcut via NSH (Carbon `RegisterEventHotKey` on macOS).
    pub fn register_configured_shortcut(self) {
        unregister_all_global_shortcuts();
        let stroke = self.config.with_untracked(|c| c.capture_shortcut.clone());
        let answer = self
            .owner
            .run(|| register_global_shortcut(&stroke, move || self.start_capture()));
        // A registration taken back before the system answered reports `false` too.
        let attempt = self.next_shortcut_attempt();
        spawn(async move {
            let ok = answer.await;
            if self.shortcut_attempt.get_untracked() != attempt {
                return;
            }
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

    /// Open the settings window, or bring the open one to the front. It is created on demand
    /// and destroyed on close.
    pub fn open_settings(self) {
        self.refresh_permissions();
        let mut attrs = screens::settings::window_attributes();
        attrs.close_on_escape = Some(true);
        let window = open_window(
            app_window()
                .id("settings")
                .kind(WindowKind::Normal)
                .title("Pixpaste 设置")
                .default_size(screens::settings::window_size())
                .default_position(WindowPosition::Center)
                .attributes(attrs)
                .content(move || screens::settings::settings_view(self)),
        );
        // A window only shown from the menu bar leaves the keyboard with the app in front.
        if let Some(window) = window {
            window.focus();
        }
    }

    /// Say which permission a capture needs, in a window of its own.
    pub fn open_permission_prompt(self) {
        let mut attrs = WindowAttributes::default();
        attrs.resizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.minimizable = Some(false);
        attrs.close_on_escape = Some(true);
        let window = open_window(
            app_window()
                .id("permission-prompt")
                .kind(WindowKind::Dialog)
                .title("屏幕录制权限")
                .default_size(size(px(460.0), px(150.0)))
                .default_position(WindowPosition::Center)
                .attributes(attrs)
                .content(move || screens::permission_prompt::permission_prompt_view(self)),
        );
        if let Some(window) = window {
            window.focus();
        }
    }

    /// Begin a new multi-display frozen screenshot capture session.
    pub fn start_capture(self) {
        // If already capturing, ignore duplicate triggers.
        if self.active_overlay.with_untracked(|o| o.is_some()) {
            return;
        }

        self.last_error.set(None);
        // Asking the system takes 20 ms every time. A permission it gave stays until the user
        // takes it back, which makes the capture fail.
        if !self.may_capture() && !self.may_capture_now() {
            self.open_permission_prompt();
            return;
        }

        let visual_regions = self.config.with_untracked(|c| c.detect_visual_regions);
        match CaptureSession::capture(visual_regions) {
            Ok(session) => {
                self.open_overlay(session, platform::pointer_position());
            }
            Err(err) => {
                log::error!("Capture failed: {err}");
                if self.may_capture_now() {
                    self.report_error(format!("截图失败: {err}"));
                } else {
                    self.open_permission_prompt();
                }
            }
        }
    }

    fn may_capture(self) -> bool {
        self.permissions.with_untracked(|p| p.screen_recording)
    }

    fn may_capture_now(self) -> bool {
        self.refresh_permissions();
        self.may_capture()
    }

    /// Cover every display of `session` with its frozen picture, to select a region.
    /// The keyboard goes to the display `pointer` (in global points) is on.
    pub fn open_overlay(self, session: CaptureSession, pointer: Option<Point2f>) {
        let under =
            pointer.and_then(|at| display_under(session.displays.iter().map(|d| &d.info), at));
        let focused = under.map_or(0, |(index, _)| index);
        let mut opened_windows = Vec::with_capacity(session.displays.len());

        for (index, display) in session.displays.iter().enumerate() {
            let info = &display.info;
            let display = Arc::clone(display);
            let pointer = under.and_then(|(on, at)| (on == index).then_some(at));
            let windows = Arc::clone(&session.windows);
            let win_id = format!("pixpaste-capture-{}-{index}", session.id);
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
            // The app in front stays as it was captured, and the overlay shows sooner.
            attrs.activate = Some(false);
            attrs.close_on_escape = Some(false); // The first Esc only clears the selection.
            attrs.close_on_blur = Some(false);

            let win = open_window(
                app_window()
                    .id(win_id)
                    .kind(WindowKind::Panel)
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
                            Arc::clone(&display),
                            Arc::clone(&windows),
                            pointer,
                        )
                    }),
            );
            if let Some(w) = win {
                if index == focused {
                    w.focus();
                }
                opened_windows.push(w);
            }
        }

        if !opened_windows.is_empty() {
            self.active_overlay.set(Some(ActiveOverlay {
                session_id: session.id,
                windows: opened_windows,
            }));
        }
    }

    /// Close every overlay window, which frees the frozen pictures.
    pub fn cancel_capture(self) {
        if let Some(overlay) = self.active_overlay.get_untracked() {
            self.active_overlay.set(None);
            for w in overlay.windows {
                w.close();
            }
        }
    }

    /// Copy, pin or save `rect` of `display` and end the capture. `window` is the window
    /// whose whole frame `rect` is, to cut it out; `mosaics` cover parts of it.
    pub fn finish_capture(
        self,
        display: &CapturedDisplay,
        rect: Rect2f,
        window: Option<u32>,
        mosaics: &[Mosaic],
        action: CaptureAction,
    ) {
        let done = match action {
            CaptureAction::Copy => display
                .crop(rect, window, mosaics)
                .and_then(|image| copy_image(&image, display.info.scale_factor)),
            CaptureAction::Pin => display
                .pin(rect, window, mosaics)
                .map(|pin| self.open_pin_window(pin)),
            CaptureAction::Save => display
                .crop(rect, window, mosaics)
                .map(|image| self.save_cropped_image(image, display.info.scale_factor)),
        };
        self.cancel_capture();
        if let Err(e) = done {
            log::error!("{action:?} failed: {e}");
            let what = match action {
                CaptureAction::Copy => "复制",
                CaptureAction::Pin => "贴图",
                CaptureAction::Save => "保存",
            };
            self.report_error(format!("{what}失败: {e}"));
        }
    }

    /// Save a cropped image via Quick Save or native macOS Save dialog.
    pub fn save_cropped_image(self, image: RgbaImage, scale_factor: f64) {
        let cfg = self.config.get_untracked();
        let taken = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let file_name = cfg.default_filename(&taken);
        let dir = cfg
            .save_directory
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_save_dir);

        if cfg.save_behavior == SaveBehavior::QuickSave {
            let target = dir.join(&file_name);
            // Two captures within a second have the same name.
            if let Err(e) =
                image.save_new(&target, cfg.image_format, scale_factor, cfg.jpeg_quality)
            {
                self.report_error(format!("保存失败: {e}"));
            }
            return;
        }

        // macOS's own panel has a menu of formats. Elsewhere (and in tests, which run as
        // another system) NSH's dialog takes the format from the name, the default first.
        let panel = if os() == Os::MacOs {
            platform::ask_save_path("保存截图", &file_name, &dir, cfg.image_format)
        } else {
            Err("NSH's dialog".to_owned())
        };
        let formats = std::iter::once(cfg.image_format).chain(
            ImageFormat::ALL
                .into_iter()
                .filter(|f| *f != cfg.image_format),
        );
        let dialog = formats.fold(
            file_dialog()
                .title("保存截图")
                .button_label("保存")
                .file_name(file_name)
                .directory(dir),
            |dialog, f| {
                dialog.filter(FileFilter::new(
                    f.display_name(),
                    f.extensions().iter().copied(),
                ))
            },
        );
        // The app's own owner: the capture's windows close at once, and the task and the
        // dialog would go with them.
        self.owner.run(|| {
            spawn(async move {
                let chosen = match panel {
                    Ok(answer) => answer.await.unwrap_or(Ok(None)),
                    Err(_) => dialog.save_file().await,
                };
                match chosen {
                    Ok(Some(path)) => {
                        let format = ImageFormat::from_path(&path).unwrap_or(cfg.image_format);
                        if let Err(e) = image.save(&path, format, scale_factor, cfg.jpeg_quality) {
                            self.report_error(format!("保存失败: {e}"));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => self.report_error(format!("打开保存对话框失败: {e}")),
                }
            });
        });
    }

    /// Open a floating always-on-top borderless pin window at the exact captured coordinates.
    pub fn open_pin_window(self, pin: PinImageData) {
        let pin_id = pin.id;
        let bounds = pin.initial_bounds;
        let (width, height) = (bounds.width as f32, bounds.height as f32);
        let least = PinView::new(bounds.size()).least_size();
        let pin_shadow = self.config.with_untracked(|c| c.pin_shadow);

        let mut attrs = WindowAttributes::default();
        attrs.frame = Some(WindowFrameStyle::None);
        attrs.level = Some(WindowLevel::Floating);
        attrs.workspaces = Some(Workspaces::All);
        attrs.shadow = Some(pin_shadow);
        attrs.transparent = Some(true); // The view fades, so the window itself must be clear.
        attrs.resizable = Some(true);
        attrs.movable = Some(true);
        attrs.minimizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.closable = Some(true);
        attrs.focusable = Some(true);
        attrs.activate = Some(false);
        attrs.aspect_ratio = Some(Some(width / height));
        attrs.min_size = Some(Some(size(px(least.width as f32), px(least.height as f32))));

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
                .content(move || screens::pin_window::pin_window_view(self, &pin)),
        );

        if let Some(w) = win {
            self.active_pins.update(|list| {
                list.push(ActivePin { pin_id, window: w });
            });
            self.pin_count
                .set(self.active_pins.with_untracked(Vec::len));
        }
    }

    /// Close a specific floating pin window, which frees its image.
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
    }

    fn cleanup_closed_pin(self, pin_id: u64) {
        self.active_pins
            .update(|list| list.retain(|p| p.pin_id != pin_id));
        self.pin_count
            .set(self.active_pins.with_untracked(Vec::len));
    }

    /// Copy an active pin's image back to the clipboard.
    pub fn copy_pin(self, pin: &PinImageData) {
        match copy_image(&pin.image, pin.scale_factor) {
            Ok(()) => {}
            Err(e) => self.report_error(format!("复制贴图失败: {e}")),
        }
    }

    /// Save an active pin's image to disk.
    pub fn save_pin(self, pin: &PinImageData) {
        self.save_cropped_image(pin.image.clone(), pin.scale_factor);
    }

    pub fn report_error(self, msg: impl Into<SharedString>) {
        self.last_error.set(Some(msg.into()));
    }
}

impl Default for AppStore {
    fn default() -> Self {
        Self::new()
    }
}

/// Put `image` on the system clipboard, losslessly.
fn copy_image(image: &RgbaImage, scale_factor: f64) -> Result<(), String> {
    if os() == Os::MacOs {
        let png = image.encode(ImageFormat::Png, scale_factor, 100)?;
        platform::write_clipboard_png(png)
    } else {
        set_clipboard_image(image.png_data_uri(scale_factor)?);
        Ok(())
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
