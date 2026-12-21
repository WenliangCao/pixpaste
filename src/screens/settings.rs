//! Native macOS Preferences window composed exclusively from `src/ui/`.
//!
//! Created on demand when the user opens Settings from the menu bar tray and
//! destroyed on close so idle memory returns immediately to baseline.

use nsh_base::{SelectItem, tab, tabs};
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;
use pixpaste_core::config::{ImageFormat, SHORTCUT_PRESETS, SaveBehavior};

use crate::platform;
use crate::state::{AppStore, ShortcutStatus};
use crate::ui::{
    BadgeTone, ButtonSize, ButtonVariant, IconName, IconSize, Motion, action_button, card, icon,
    kbd, section_header, select_field, separator, setting_row, status_badge, switch_control,
    ui_tokens,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    SmartDetect,
    SaveAndPin,
    Permissions,
}

pub fn settings_view(store: AppStore) -> impl IntoElement {
    let active_tab = signal(SettingsTab::General);

    view()
        .flex_1()
        .bg(move || ui_tokens().canvas)
        // Header + segmented macOS-style tabs
        .child(
            view()
                .px(px(20.0))
                .pt(px(16.0))
                .pb(px(12.0))
                .gap(px(12.0))
                .border_b_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    view()
                                        .size(px(28.0))
                                        .rounded(px(7.0))
                                        .items_center()
                                        .justify_center()
                                        .bg(move || ui_tokens().accent_tint)
                                        .child(icon(IconName::Capture, IconSize::Md, || {
                                            ui_tokens().primary
                                        })),
                                )
                                .child(
                                    view()
                                        .gap(px(1.0))
                                        .child(
                                            text("Pixpaste 偏好设置")
                                                .text_size(px(14.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || ui_tokens().foreground),
                                        )
                                        .child(
                                            text("轻量、原生、像素级精确的截图与贴图工具")
                                                .text_size(px(11.5))
                                                .text_color(move || ui_tokens().muted_foreground),
                                        ),
                                ),
                        )
                        .child(action_button(
                            "立即截图",
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                            Some(IconName::Capture),
                            move || store.start_capture(),
                        )),
                )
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
                        move || active_tab.get() == SettingsTab::SmartDetect,
                        move || smart_detect_tab(store),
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
        // Compact status footer
        .child(
            view()
                .px(px(20.0))
                .py(px(10.0))
                .border_t_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface)
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(move || {
                        store
                            .last_status
                            .get()
                            .unwrap_or_else(|| SharedString::from("常驻菜单栏 · 空闲零轮询"))
                    })
                    .text_size(px(11.5))
                    .text_color(move || ui_tokens().muted_foreground),
                )
                .child(action_button(
                    "恢复默认",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    None,
                    move || store.reset_config(),
                )),
        )
}

fn tab_bar(active: Signal<SettingsTab>) -> impl IntoElement {
    let entries = [
        (SettingsTab::General, IconName::Keyboard, "通用与快捷键"),
        (SettingsTab::SmartDetect, IconName::Sparkles, "智能识别"),
        (SettingsTab::SaveAndPin, IconName::Pin, "保存与贴图"),
        (SettingsTab::Permissions, IconName::Shield, "权限与关于"),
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
        .child(section_header("全局快捷键"))
        .child(
            card()
                .child(setting_row(
                    "触发截图快捷键",
                    "在任何应用中一键冻结屏幕并进入截图状态",
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(status_badge(
                            move || match store.shortcut_status.get() {
                                ShortcutStatus::Active => "已生效",
                                ShortcutStatus::Conflict => "快捷键冲突",
                                ShortcutStatus::Pending => "待注册",
                            },
                            move || match store.shortcut_status.get() {
                                ShortcutStatus::Active => BadgeTone::Success,
                                ShortcutStatus::Conflict => BadgeTone::Warning,
                                ShortcutStatus::Pending => BadgeTone::Neutral,
                            },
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
                                    store.set_status(format!("已更新快捷键为 {val}"));
                                }
                            },
                        )),
                ))
                .child(separator())
                .child(setting_row(
                    "登录时自动启动",
                    "随 macOS 启动常驻菜单栏（打包版应用生效）",
                    switch_control(
                        "登录时自动启动",
                        move || store.launch_at_login_enabled.get(),
                        move |v| store.toggle_launch_at_login(v),
                    ),
                )),
        )
        .child(section_header("截图交互快捷键速查"))
        .child(
            card()
                .p(px(12.0))
                .gap(px(6.0))
                .child(shortcut_hint_row(
                    "Tab / 滚轮",
                    "切换智能识别层级（子元素 ↔ 容器 ↔ 窗口 ↔ 屏幕）",
                ))
                .child(shortcut_hint_row(
                    "方向键 / WASD",
                    "1pt 精细移动选区（按住 Option 为 1 物理像素，Shift 调整尺寸）",
                ))
                .child(shortcut_hint_row(
                    "C / Shift",
                    "复制光标处像素色值（按住 Shift 切换 HEX / RGB）",
                ))
                .child(shortcut_hint_row(
                    "Enter / ⌘C / 双击",
                    "无损复制选区到系统剪贴板",
                ))
                .child(shortcut_hint_row(
                    "T / F3",
                    "将选区作为置顶浮动图片贴在屏幕上",
                ))
                .child(shortcut_hint_row(
                    "⌘S / Esc / 右键",
                    "保存截图 / 取消选区或退出截图",
                )),
        )
}

fn smart_detect_tab(store: AppStore) -> impl IntoElement {
    view()
        .gap(px(14.0))
        .child(section_header("三层混合智能框选引擎"))
        .child(
            card()
                .child(setting_row(
                    "窗口边界识别 (Tier 1)",
                    "毫秒级快照前台可见窗口层级并自动处理遮挡关系",
                    switch_control(
                        "窗口边界识别",
                        move || store.config.with(|c| c.detect_windows),
                        move |v| store.update_config(|c| c.detect_windows = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "辅助功能界面元素识别 (Tier 2)",
                    "异步探测原生按钮、工具栏、侧边栏和卡片（不阻塞 120Hz 光标）",
                    switch_control(
                        "辅助功能界面元素识别",
                        move || store.config.with(|c| c.detect_accessibility),
                        move |v| store.update_config(|c| c.detect_accessibility = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "纯 Rust 视觉边界检测 (Tier 3)",
                    "基于积分图 O(1) 连续边检验，无需辅助功能权限即可识别图片、卡片、弹窗与画布内容",
                    switch_control(
                        "视觉边界检测",
                        move || store.config.with(|c| c.detect_visual_regions),
                        move |v| store.update_config(|c| c.detect_visual_regions = v),
                    ),
                )),
        )
        .child(section_header("取景与精细辅助"))
        .child(
            card()
                .child(setting_row(
                    "像素级放大镜 (Loupe)",
                    "悬停或拖拽边角时显示 13×9 物理像素网格、坐标与实时色值",
                    switch_control(
                        "像素级放大镜",
                        move || store.config.with(|c| c.show_magnifier),
                        move |v| store.update_config(|c| c.show_magnifier = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "双击选区快速复制",
                    "确认选区后双击选区内部立即复制到剪贴板并结束截图",
                    switch_control(
                        "双击选区快速复制",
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
        SelectItem::new(SaveBehavior::AskEveryTime.id(), "每次询问保存位置"),
        SelectItem::new(SaveBehavior::QuickSave.id(), "快速保存到默认目录"),
    ];

    view()
        .gap(px(14.0))
        .child(section_header("本地图片保存"))
        .child(
            card()
                .child(setting_row(
                    "图片格式",
                    "保留原生 Display P3 / sRGB ICC 色彩配置文件与 Retina DPI 元数据",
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
                    "选择弹出原生保存对话框或一键静默落盘",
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
                                SaveBehavior::AskEveryTime => "每次询问保存位置",
                                SaveBehavior::QuickSave => "快速保存到默认目录",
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
                .child(setting_row(
                    "默认保存目录",
                    move || {
                        store
                            .config
                            .with(|c| c.save_directory.clone())
                            .unwrap_or_else(|| {
                                platform::default_save_dir().to_string_lossy().into_owned()
                            })
                    },
                    action_button(
                        "更改目录…",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        None,
                        move || store.pick_save_directory(),
                    ),
                )),
        )
        .child(section_header("置顶浮动贴图"))
        .child(
            card()
                .child(setting_row(
                    "贴图窗口阴影",
                    "为浮动贴图启用原生 macOS 柔和投影以区分背景层次",
                    switch_control(
                        "贴图窗口阴影",
                        move || store.config.with(|c| c.pin_shadow),
                        move |v| store.update_config(|c| c.pin_shadow = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "双击贴图关闭",
                    "也可按 Esc / ⌘W 或通过右键菜单关闭贴图",
                    switch_control(
                        "双击贴图关闭",
                        move || store.config.with(|c| c.pin_double_click_close),
                        move |v| store.update_config(|c| c.pin_double_click_close = v),
                    ),
                ))
                .child(separator())
                .child(setting_row(
                    "滚轮缩放贴图",
                    "滚动缩放（25%–500%），按住 Option + 滚轮调节透明度",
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
                .child(section_header("macOS 系统权限"))
                .child(action_button(
                    "刷新状态",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    Some(IconName::Refresh),
                    move || store.refresh_permissions(),
                )),
        )
        .child(
            card()
                .child(setting_row(
                    "屏幕录制（必需）",
                    "用于 ScreenCaptureKit 高速零拷贝截屏与视觉边界检测",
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
                            "前往设置",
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
                    "开启后可识别原生按钮、输入框等细粒度 UI 子元素；未开启时 Tier 1 + Tier 3 仍正常工作",
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(status_badge(
                            move || {
                                if store.permissions.with(|p| p.accessibility) {
                                    "已授权"
                                } else {
                                    "未授权（可选）"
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
                            "前往设置",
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
        .child(section_header("关于 Pixpaste"))
        .child(
            card()
                .p(px(14.0))
                .gap(px(6.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Pixpaste v0.1.0 (Phase 1)")
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || ui_tokens().foreground),
                        )
                        .child(status_badge("Rust + NSH Native", || BadgeTone::Accent)),
                )
                .child(
                    text("采用 Rust + Native Shell (NSH) + macOS ScreenCaptureKit / CoreAnimation 构建，无 JS 虚拟机、无 WebView、零后台轮询，所有截屏缓存在退出截图后立即释放。")
                        .text_size(px(12.0))
                        .text_color(move || ui_tokens().muted_foreground),
                ),
        )
}

fn shortcut_hint_row(keys: &'static str, desc: &'static str) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(kbd(keys))
        .child(
            text(desc)
                .flex_1()
                .text_size(px(12.0))
                .text_color(move || ui_tokens().muted_foreground),
        )
}
