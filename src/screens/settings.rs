//! Native macOS Preferences window composed exclusively from `src/ui/`.
//!
//! Created on demand when the user opens Settings from the menu bar tray and
//! destroyed on close so idle memory returns immediately to baseline.

use nsh_core::desktop::WindowAttributes;
use nsh_core::prelude::*;
use pixpaste_core::config::{ImageFormat, SaveBehavior};

use crate::platform;
use crate::session::default_save_dir;
use crate::state::{AppStore, ShortcutStatus};
use crate::ui::{
    BadgeTone, ButtonSize, ButtonVariant, IconName, Motion, TextSize, action_button, card,
    detail_text, error_text, kbd, page_header, section, section_header, sections, select_field,
    separator, setting_row, setting_row_with, shortcut_field, sidebar, sidebar_title_bar,
    status_badge, switch_control, ui_tokens,
};
use crate::update::UpdateState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Capture,
    SaveAndPin,
    Permissions,
}

/// The keys of a capture, two to a line. The toolbar already shows its own.
const CAPTURE_KEYS: [(&str, &str); 8] = [
    ("Tab", "切换识别层级"),
    ("⌘A", "全选"),
    ("方向键", "移动选区"),
    ("⇧方向键", "调整大小"),
    ("⌥方向键", "移动 1 像素"),
    ("Esc", "取消"),
    ("C", "复制颜色"),
    ("⇧", "切换颜色格式"),
];

/// Tall enough for the longest page.
pub fn window_size() -> Size<Points> {
    size(px(680.0), px(480.0))
}

/// How the window that holds [`settings_view`] opens.
pub fn window_attributes() -> WindowAttributes {
    let mut attributes = WindowAttributes::default();
    attributes.resizable = Some(false);
    attributes.maximizable = Some(false);
    attributes.title_bar = Some(sidebar_title_bar());
    attributes
}

impl SettingsTab {
    const fn title(self) -> &'static str {
        match self {
            Self::General => "通用",
            Self::Capture => "截图",
            Self::SaveAndPin => "保存与贴图",
            Self::Permissions => "权限",
        }
    }
}

pub fn settings_view(store: AppStore) -> impl IntoElement {
    let active_tab = signal(SettingsTab::General);
    let page = element_ref();
    // The pages share one scroll view: each opens at its top.
    effect(move || {
        active_tab.get();
        page.scroll_to(Point::default(), false);
    });

    view()
        .flex_1()
        .flex_row()
        .child(sidebar(
            "设置分类",
            active_tab,
            [
                (SettingsTab::General, IconName::Settings),
                (SettingsTab::Capture, IconName::Capture),
                (SettingsTab::SaveAndPin, IconName::Pin),
                (SettingsTab::Permissions, IconName::Shield),
            ]
            .map(|(tab, icon)| (tab, icon, tab.title())),
        ))
        .child(
            view()
                .flex_1()
                .bg(move || ui_tokens().canvas)
                .child(page_header(move || active_tab.get().title()))
                .child(
                    scroll().flex_1().element_ref(&page).child(
                        view()
                            .p(px(20.0))
                            .gap(px(10.0))
                            .child(when(
                                move || store.last_error.with(Option::is_some),
                                move || {
                                    come_in().child(error_text(move || {
                                        store.last_error.get().unwrap_or_default()
                                    }))
                                },
                            ))
                            .child(when(
                                move || active_tab.get() == SettingsTab::General,
                                move || general_tab(store),
                            ))
                            .child(when(
                                move || active_tab.get() == SettingsTab::Capture,
                                move || capture_tab(store),
                            ))
                            .child(when(
                                move || active_tab.get() == SettingsTab::SaveAndPin,
                                move || save_and_pin_tab(store),
                            ))
                            .child(when(
                                move || active_tab.get() == SettingsTab::Permissions,
                                move || permissions_tab(store),
                            )),
                    ),
                ),
        )
}

fn general_tab(store: AppStore) -> impl IntoElement {
    sections()
        .child(
            section()
                .child(
                    card()
                        .child(setting_row(
                            "截图快捷键",
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(when(
                                    move || store.shortcut_status.get() == ShortcutStatus::Conflict,
                                    || status_badge("已被占用", || BadgeTone::Warning),
                                ))
                                .child(shortcut_field(
                                    "截图快捷键",
                                    move || store.config.with(|c| c.capture_shortcut.clone()),
                                    move || store.pause_shortcut(),
                                    move |new| store.resume_shortcut(new),
                                )),
                        ))
                        .child(separator())
                        .child(setting_row(
                            "登录时启动",
                            switch_control(
                                "登录时启动",
                                move || store.launch_at_login_enabled.get(),
                                move |v| store.toggle_launch_at_login(v),
                            ),
                        )),
                )
                .child(version_card(store)),
        )
        .child(
            section()
                .child(section_header("截图中的按键"))
                .child(
                    card()
                        .p(px(10.0))
                        .gap(px(8.0))
                        .children(CAPTURE_KEYS.chunks(2).map(|pair| {
                            view()
                                .flex_row()
                                .gap_6()
                                .children(pair.iter().map(|(keys, action)| key_hint(keys, action)))
                        })),
                )
                .child(view().pt(px(10.0)).items_end().child(action_button(
                    "恢复所有默认设置",
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    None,
                    move || store.reset_config(),
                ))),
        )
}

/// The version that runs, and the way to a newer one.
fn version_card(store: AppStore) -> impl IntoElement {
    let updater = store.updater;
    let updates = updater.state.get_untracked() != UpdateState::Unavailable;
    let new_version = move || updater.new_version.with(|v| v.version.clone());
    let notes = move || updater.new_version.with(|v| v.notes.clone());
    let offered = move || {
        matches!(
            updater.state.get(),
            UpdateState::Found { .. } | UpdateState::Downloading { .. } | UpdateState::Ready
        )
    };

    card()
        .child(setting_row_with(
            "版本",
            detail_text(env!("CARGO_PKG_VERSION")),
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(when(
                    move || updater.state.get() == UpdateState::UpToDate,
                    || come_in().child(detail_text("已是最新版本")),
                ))
                .child(when(
                    move || {
                        matches!(
                            updater.state.get(),
                            UpdateState::Idle | UpdateState::UpToDate
                        )
                    },
                    move || {
                        action_button(
                            "检查更新",
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            None,
                            move || store.check_for_update(),
                        )
                    },
                ))
                .child(when(
                    move || busy_text(&updater.state.get()).is_some(),
                    move || {
                        let label = move || busy_text(&updater.state.get()).unwrap_or_default();
                        come_in().child(detail_text(label))
                    },
                ))
                .child(when(
                    move || updater.state.get() == UpdateState::Found { installable: true },
                    move || {
                        come_in().child(action_button(
                            move || format!("更新到 {}", new_version()),
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                            None,
                            move || store.download_update(),
                        ))
                    },
                ))
                .child(when(
                    move || updater.state.get() == UpdateState::Ready,
                    move || {
                        come_in().child(action_button(
                            "重新启动以更新",
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                            None,
                            move || store.install_update(),
                        ))
                    },
                )),
        ))
        .child(when(
            move || updater.state.get() == UpdateState::Found { installable: false },
            move || {
                note(move || {
                    let version = new_version();
                    format!("要更新到 {version}，先把 Pixpaste 移到「应用程序」文件夹")
                })
            },
        ))
        .child(when(
            move || offered() && !notes().is_empty(),
            move || note(notes),
        ))
        .child(when(
            move || updates,
            move || {
                view().child(separator()).child(setting_row(
                    "自动检查更新",
                    switch_control(
                        "自动检查更新",
                        move || store.config.with(|c| c.auto_check_updates),
                        move |v| store.update_config(|c| c.auto_check_updates = v),
                    ),
                ))
            },
        ))
}

/// What the update is doing, while there is nothing to press.
fn busy_text(state: &UpdateState) -> Option<String> {
    match state {
        UpdateState::Checking => Some("正在检查…".to_owned()),
        UpdateState::Downloading { percent } => Some(format!("正在下载 {percent}%")),
        UpdateState::Installing => Some("正在安装…".to_owned()),
        _ => None,
    }
}

/// Holds what a new step of the update shows.
fn come_in() -> View {
    let rise = Motion::rise();
    view().bind_motion(&rise)
}

/// Lines under the row of the version.
fn note(content: impl IntoReactive<SharedString>) -> impl IntoElement {
    come_in()
        .px(px(10.0))
        .pb(px(10.0))
        .child(detail_text(content))
}

fn capture_tab(store: AppStore) -> impl IntoElement {
    section()
        .child(section_header("自动识别"))
        .child(
            card()
                .child(setting_row(
                    "窗口",
                    switch_control(
                        "识别窗口",
                        move || store.config.with(|c| c.detect_windows),
                        move |v| store.update_config(|c| c.detect_windows = v),
                    ),
                ))
                .child(separator())
                .child(setting_row_with(
                    "界面元素",
                    when(
                        move || !store.permissions.with(|p| p.accessibility),
                        || detail_text("需要「辅助功能」权限"),
                    ),
                    switch_control(
                        "识别界面元素",
                        move || store.config.with(|c| c.detect_accessibility),
                        move |v| store.update_config(|c| c.detect_accessibility = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "画面区域",
                    switch_control(
                        "识别画面区域",
                        move || store.config.with(|c| c.detect_visual_regions),
                        move |v| store.update_config(|c| c.detect_visual_regions = v),
                    ),
                )),
        )
        .child(
            card()
                .child(setting_row(
                    "放大镜",
                    switch_control(
                        "放大镜",
                        move || store.config.with(|c| c.show_magnifier),
                        move |v| store.update_config(|c| c.show_magnifier = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "双击选区复制",
                    switch_control(
                        "双击选区复制",
                        move || store.config.with(|c| c.double_click_to_copy),
                        move |v| store.update_config(|c| c.double_click_to_copy = v),
                    ),
                )),
        )
}

fn save_and_pin_tab(store: AppStore) -> impl IntoElement {
    let formats = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Tiff]
        .map(|f| (f.id(), f.display_name()));
    let save_modes = [
        (SaveBehavior::AskEveryTime.id(), "每次询问位置"),
        (SaveBehavior::QuickSave.id(), "直接存到默认位置"),
    ];

    sections()
        .child(
            section().child(section_header("保存")).child(
                card()
                    .child(setting_row(
                        "图片格式",
                        select_field(
                            "图片格式",
                            formats,
                            move || {
                                Some(SharedString::from(
                                    store.config.with(|c| c.image_format.id()),
                                ))
                            },
                            move || {
                                SharedString::from(
                                    store.config.with(|c| c.image_format.display_name()),
                                )
                            },
                            move |next| {
                                if let Some(id) = next {
                                    store.update_config(|c| {
                                        c.image_format = ImageFormat::from_id(id.as_ref());
                                    });
                                }
                            },
                        ),
                    ))
                    .child(separator())
                    .child(setting_row(
                        "保存方式",
                        select_field(
                            "保存方式",
                            save_modes,
                            move || {
                                Some(SharedString::from(
                                    store.config.with(|c| c.save_behavior.id()),
                                ))
                            },
                            move || {
                                let label = match store.config.with(|c| c.save_behavior) {
                                    SaveBehavior::AskEveryTime => "每次询问位置",
                                    SaveBehavior::QuickSave => "直接存到默认位置",
                                };
                                SharedString::from(label)
                            },
                            move |next| {
                                if let Some(id) = next {
                                    store.update_config(|c| {
                                        c.save_behavior = SaveBehavior::from_id(id.as_ref());
                                    });
                                }
                            },
                        ),
                    ))
                    .child(separator())
                    .child(setting_row_with(
                        "默认位置",
                        detail_text(move || {
                            store
                                .config
                                .with(|c| c.save_directory.clone())
                                .unwrap_or_else(|| {
                                    default_save_dir().to_string_lossy().into_owned()
                                })
                        }),
                        action_button(
                            "更改…",
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            None,
                            move || store.pick_save_directory(),
                        ),
                    )),
            ),
        )
        .child(
            section().child(section_header("贴图")).child(
                card()
                    .child(setting_row(
                        "阴影",
                        switch_control(
                            "贴图阴影",
                            move || store.config.with(|c| c.pin_shadow),
                            move |v| store.update_config(|c| c.pin_shadow = v),
                        ),
                    ))
                    .child(separator())
                    .child(setting_row(
                        "双击关闭",
                        switch_control(
                            "双击贴图关闭",
                            move || store.config.with(|c| c.pin_double_click_close),
                            move |v| store.update_config(|c| c.pin_double_click_close = v),
                        ),
                    ))
                    .child(separator())
                    .child(setting_row(
                        "滚轮缩放",
                        switch_control(
                            "滚轮缩放贴图",
                            move || store.config.with(|c| c.pin_scroll_zoom),
                            move |v| store.update_config(|c| c.pin_scroll_zoom = v),
                        ),
                    )),
            ),
        )
}

fn permissions_tab(store: AppStore) -> impl IntoElement {
    section()
        .child(
            card()
                .child(setting_row(
                    "屏幕录制",
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(status_badge(
                            move || {
                                if store.permissions.with(|p| p.screen_recording) {
                                    "已授权"
                                } else {
                                    "未授权"
                                }
                            },
                            move || {
                                if store.permissions.with(|p| p.screen_recording) {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Warning
                                }
                            },
                        ))
                        .child(action_button(
                            "系统设置…",
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            None,
                            move || {
                                platform::request_screen_recording();
                                platform::open_screen_recording_settings();
                            },
                        )),
                ))
                .child(separator())
                .child(setting_row(
                    "辅助功能（可选）",
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(status_badge(
                            move || {
                                if store.permissions.with(|p| p.accessibility) {
                                    "已授权"
                                } else {
                                    "未授权"
                                }
                            },
                            move || {
                                if store.permissions.with(|p| p.accessibility) {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Neutral
                                }
                            },
                        ))
                        .child(action_button(
                            "系统设置…",
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            None,
                            move || {
                                platform::request_accessibility_prompt();
                                platform::open_accessibility_settings();
                            },
                        )),
                )),
        )
        .child(view().items_end().child(action_button(
            "刷新",
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            None,
            move || store.refresh_permissions(),
        )))
}

/// One key of [`CAPTURE_KEYS`], in half the width of the card.
fn key_hint(keys: &'static str, action: &'static str) -> impl IntoElement {
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            text(action)
                .text_size(TextSize::SMALL)
                .text_color(move || ui_tokens().foreground),
        )
        .child(kbd(keys))
}
