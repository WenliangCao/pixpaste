//! Native macOS Preferences window composed exclusively from `src/ui/`.
//!
//! Created on demand when the user opens Settings from the menu bar tray and
//! destroyed on close so idle memory returns immediately to baseline.

use nsh_base::{SelectItem, tab, tabs};
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;
use pixpaste_core::config::{ImageFormat, SHORTCUT_PRESETS, SaveBehavior};

use crate::platform;
use crate::session::default_save_dir;
use crate::state::{AppStore, ShortcutStatus};
use crate::ui::{
    BadgeTone, ButtonSize, ButtonVariant, IconName, IconSize, Motion, action_button, card,
    detail_text, icon, kbd, section_header, select_field, separator, setting_row, setting_row_with,
    status_badge, switch_control, ui_tokens,
};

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

pub fn settings_view(store: AppStore) -> impl IntoElement {
    let active_tab = signal(SettingsTab::General);

    view()
        .flex_1()
        .bg(move || ui_tokens().canvas)
        // Segmented tabs
        .child(
            view()
                .px(px(20.0))
                .py(px(12.0))
                .border_b_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface)
                .child(tab_bar(active_tab)),
        )
        // Scrollable tab content
        .child(
            scroll().flex_1().child(
                view()
                    .p(px(16.0))
                    .gap(px(12.0))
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
        )
        // Actions, and the last error if there is one
        .child(
            view()
                .px(px(20.0))
                .py(px(10.0))
                .border_t_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface)
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(move || store.last_error.get().unwrap_or_default())
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(move || ui_tokens().destructive),
                )
                .child(action_button(
                    "恢复默认",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    None,
                    move || store.reset_config(),
                ))
                .child(action_button(
                    "立即截图",
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    Some(IconName::Capture),
                    move || store.start_capture(),
                )),
        )
}

fn tab_bar(active: Signal<SettingsTab>) -> impl IntoElement {
    let entries = [
        (SettingsTab::General, IconName::Settings, "通用"),
        (SettingsTab::Capture, IconName::Capture, "截图"),
        (SettingsTab::SaveAndPin, IconName::Pin, "保存与贴图"),
        (SettingsTab::Permissions, IconName::Shield, "权限"),
    ];

    let mut list = tabs()
        .orientation(Axis::Horizontal)
        .accessibility_label("设置分类")
        .flex_row()
        .gap_1()
        .p(px(3.0))
        .rounded(px(9.0))
        .bg(move || ui_tokens().canvas)
        .indicator_style(|s| {
            s.top(px(3.0))
                .bottom(px(3.0))
                .rounded(px(6.5))
                .bg(move || ui_tokens().surface)
                .shadow_sm()
        });

    for (tab_id, ic, label) in entries {
        list = list.child(
            tab()
                .selected(move || active.get() == tab_id)
                .on_press(move || active.set(tab_id))
                .flex_1()
                .h(px(28.0))
                .px(px(8.0))
                .flex_row()
                .items_center()
                .justify_center()
                .gap_1p5()
                .rounded(px(6.5))
                .cursor_pointer()
                .transition_colors()
                .duration(Motion::BASE)
                .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
                .child(icon(ic, IconSize::Sm, move || {
                    if active.get() == tab_id {
                        ui_tokens().primary
                    } else {
                        ui_tokens().muted_foreground
                    }
                }))
                .child(
                    text(label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if active.get() == tab_id {
                                ui_tokens().foreground
                            } else {
                                ui_tokens().muted_foreground
                            }
                        }),
                ),
        );
    }

    list
}

fn general_tab(store: AppStore) -> impl IntoElement {
    let shortcut_items: Vec<SelectItem> = SHORTCUT_PRESETS
        .iter()
        .map(|(val, title)| SelectItem::new(*val, *title))
        .collect();

    view()
        .gap(px(14.0))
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
                        .child(select_field(
                            "截图快捷键",
                            shortcut_items,
                            move || {
                                Some(SharedString::from(
                                    store.config.with(|c| c.capture_shortcut.clone()),
                                ))
                            },
                            move || {
                                let cur = store.config.with(|c| c.capture_shortcut.clone());
                                SHORTCUT_PRESETS
                                    .iter()
                                    .find(|(k, _)| *k == cur)
                                    .map(|(_, label)| SharedString::from(*label))
                                    .unwrap_or_else(|| SharedString::from(cur))
                            },
                            move |next| {
                                if let Some(val) = next {
                                    store.update_config(|c| c.capture_shortcut = val.to_string());
                                }
                            },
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
                ))
                .child(separator())
                .child(setting_row("版本", detail_text(env!("CARGO_PKG_VERSION")))),
        )
        .child(section_header("截图中的按键"))
        .child(
            card()
                .p(px(14.0))
                .gap(px(8.0))
                .children(CAPTURE_KEYS.chunks(2).map(|pair| {
                    view()
                        .flex_row()
                        .gap_6()
                        .children(pair.iter().map(|(keys, action)| key_hint(keys, action)))
                })),
        )
}

fn capture_tab(store: AppStore) -> impl IntoElement {
    view()
        .gap(px(14.0))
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
    let format_items = vec![
        SelectItem::new(ImageFormat::Png.id(), ImageFormat::Png.display_name()),
        SelectItem::new(ImageFormat::Jpeg.id(), ImageFormat::Jpeg.display_name()),
        SelectItem::new(ImageFormat::Tiff.id(), ImageFormat::Tiff.display_name()),
    ];
    let save_mode_items = vec![
        SelectItem::new(SaveBehavior::AskEveryTime.id(), "每次询问位置"),
        SelectItem::new(SaveBehavior::QuickSave.id(), "直接存到默认位置"),
    ];

    view()
        .gap(px(14.0))
        .child(section_header("保存"))
        .child(
            card()
                .child(setting_row(
                    "图片格式",
                    select_field(
                        "图片格式",
                        format_items,
                        move || {
                            Some(SharedString::from(
                                store.config.with(|c| c.image_format.id()),
                            ))
                        },
                        move || {
                            SharedString::from(store.config.with(|c| c.image_format.display_name()))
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
                        save_mode_items,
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
                            .unwrap_or_else(|| default_save_dir().to_string_lossy().into_owned())
                    }),
                    action_button(
                        "更改…",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        None,
                        move || store.pick_save_directory(),
                    ),
                )),
        )
        .child(section_header("贴图"))
        .child(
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
        )
}

fn permissions_tab(store: AppStore) -> impl IntoElement {
    view()
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_header("系统权限"))
                .child(action_button(
                    "刷新",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    Some(IconName::Refresh),
                    move || store.refresh_permissions(),
                )),
        )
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
                .text_size(px(12.0))
                .text_color(move || ui_tokens().foreground),
        )
        .child(kbd(keys))
}
