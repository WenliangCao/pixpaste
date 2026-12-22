//! Central reactive application store (`AppStore`) owning configuration,
//! permissions, capture session lifecycle, floating pin windows, and global shortcuts.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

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
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use pixpaste_core::config::{AppConfig, ImageFormat, SaveBehavior};
use pixpaste_core::geometry::{Point2f, Rect2f};
use pixpaste_core::platform::PermissionStatus;
use pixpaste_core::{RgbaImage, WindowCandidate};
use tokio::sync::oneshot;

use crate::platform;
use crate::screens;
use crate::session::{CaptureSession, CapturedDisplay, Mosaic, PinImageData, default_save_dir};

const CONFIG_STORAGE_KEY: &str = "pixpaste.config.v1";

/// How long the app is left alone before it gives freed memory back.
const MEMORY_REST: Duration = Duration::from_secs(2);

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
    pub permissions: Signal<PermissionStatus>,
    pub shortcut_status: Signal<ShortcutStatus>,
    pub settings_open: Signal<bool>,
    pub permission_prompt_open: Signal<bool>,
    pub launch_at_login_enabled: Signal<bool>,
    /// What went wrong last, until the next capture or change of a setting.
    pub last_error: Signal<Option<SharedString>>,
    pub pin_count: Signal<usize>,
    /// The windows on the screen when the current capture froze it, front to back in global
    /// points. They come a moment after its overlay opens.
    pub windows: Signal<Vec<WindowCandidate>>,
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
        let initial_perms = platform::check_permissions();
        let store = Self {
            config: signal(initial_config),
            permissions: signal(initial_perms),
            shortcut_status: signal(ShortcutStatus::Pending),
            settings_open: signal(false),
            permission_prompt_open: signal(false),
            launch_at_login_enabled: signal(false),
            last_error: signal(None),
            pin_count: signal(0),
            windows: signal(Vec::new()),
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

    /// Open folder picker to set the default save directory.
    pub fn pick_save_directory(self) {
        let current = self
            .config
            .with_untracked(|c| c.save_directory.as_ref().map(PathBuf::from))
            .unwrap_or_else(default_save_dir);
        spawn(async move {
            let dialog = OpenDialog::folders()
                .title("选择默认截图保存位置")
                .button_label("选择")
                .directory(current);
            if let Ok(Some(paths)) = pick_paths(dialog).await
                && let Some(dir) = paths.into_iter().next()
            {
                let s = dir.to_string_lossy().into_owned();
                self.update_config(|c| c.save_directory = Some(s));
            }
        });
    }

    /// Lets the keys of the capture shortcut through while another one is recorded.
    pub fn pause_shortcut(self) {
        unregister_all_global_shortcuts();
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
        let attempt = self.shortcut_attempt.get_untracked() + 1;
        self.shortcut_attempt.set(attempt);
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

        self.last_error.set(None);
        let perms = platform::check_permissions();
        self.permissions.set(perms);
        if !perms.screen_recording {
            self.permission_prompt_open.set(true);
            return;
        }

        let visual_regions = self.config.with_untracked(|c| c.detect_visual_regions);
        match CaptureSession::capture(visual_regions) {
            Ok(mut session) => {
                let (id, windows) = (session.id, session.windows.take());
                self.windows.set(Vec::new());
                self.open_overlay(session, platform::pointer_position());
                if let Some(windows) = windows {
                    self.suggest_windows(id, windows);
                }
            }
            Err(err) => {
                log::error!("Capture failed: {err}");
                self.report_error(format!("截图失败: {err}"));
            }
        }
    }

    /// Suggests `windows` in capture `session_id` once they are listed.
    fn suggest_windows(
        self,
        session_id: u64,
        windows: oneshot::Receiver<Result<Vec<WindowCandidate>, String>>,
    ) {
        self.owner.run(|| {
            spawn(async move {
                let is_open = |o: &Option<ActiveOverlay>| {
                    o.as_ref().is_some_and(|o| o.session_id == session_id)
                };
                match windows.await {
                    Ok(Ok(windows)) if self.active_overlay.with_untracked(is_open) => {
                        self.windows.set(windows);
                    }
                    Ok(Err(e)) => log::warn!("Windows are not suggested: {e}"),
                    _ => {}
                }
            });
        });
    }

    /// Cover every display of `session` with its frozen picture, to select a region.
    /// The keyboard goes to the display `pointer` (in global points) is on.
    pub fn open_overlay(self, session: CaptureSession, pointer: Option<Point2f>) {
        let focused = pointer
            .and_then(|at| {
                let on_it = |d: &Arc<CapturedDisplay>| d.info.bounds.contains(at);
                session.displays.iter().position(on_it)
            })
            .unwrap_or(0);
        let mut opened_windows = Vec::with_capacity(session.displays.len());

        for (index, display) in session.displays.iter().enumerate() {
            let info = &display.info;
            let display = Arc::clone(display);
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
            self.give_back_memory();
        }
    }

    /// Hands the pages of the freed images back to the system, which the allocator would
    /// keep, once no capture has followed for a moment: the next one would fault them in.
    fn give_back_memory(self) {
        self.owner.run(|| {
            set_timeout(MEMORY_REST, move || {
                if self.active_overlay.with_untracked(Option::is_none) {
                    nsh_core::image::budget().clear();
                }
            });
        });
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
            if let Err(e) = image.save(&target, cfg.image_format, scale_factor, cfg.jpeg_quality) {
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
            SaveDialog::new()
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
                    Err(_) => pick_save_path(dialog).await,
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
        let width = bounds.width.max(24.0) as f32;
        let height = bounds.height.max(24.0) as f32;
        let ratio = (width / height).max(0.05);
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
            self.give_back_memory();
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
        self.give_back_memory();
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
    set_clipboard_image(image.png_data_uri(scale_factor)?);
    Ok(())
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
