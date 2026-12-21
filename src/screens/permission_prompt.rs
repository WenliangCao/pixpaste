//! Screen Recording permission guidance window shown only if capture is invoked
//! before macOS Screen Recording permission has been granted.

use nsh_core::prelude::*;

use crate::platform;
use crate::state::AppStore;
use crate::ui::{
    BadgeTone, ButtonSize, ButtonVariant, IconName, IconSize, action_button, card, icon,
    status_badge, ui_tokens,
};

pub fn permission_prompt_view(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .p(px(20.0))
        .gap(px(16.0))
        .bg(move || ui_tokens().canvas)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    view()
                        .size(px(38.0))
                        .rounded(px(10.0))
                        .items_center()
                        .justify_center()
                        .bg(move || ui_tokens().accent_tint)
                        .child(icon(IconName::Shield, IconSize::Lg, || ui_tokens().primary)),
                )
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text("需要「屏幕录制」权限")
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || ui_tokens().foreground),
                        )
                        .child(
                            text("macOS 要求授权后才能捕获屏幕像素并识别其他应用的窗口。")
                                .text_size(px(12.0))
                                .text_color(move || ui_tokens().muted_foreground),
                        ),
                ),
        )
        .child(
            card()
                .p(px(14.0))
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("当前状态")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || ui_tokens().foreground),
                        )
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
                        )),
                )
                .child(
                    text("在「系统设置 → 隐私与安全性 → 录屏与系统录音」中启用 Pixpaste，完成后点击重新检测即可。")
                        .text_size(px(12.0))
                        .text_color(move || ui_tokens().muted_foreground),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(action_button(
                    "重新检测",
                    ButtonVariant::Secondary,
                    ButtonSize::Md,
                    Some(IconName::Refresh),
                    move || {
                        store.refresh_permissions();
                        if store.permissions.with_untracked(|p| p.screen_recording) {
                            store.permission_prompt_open.set(false);
                            store.start_capture();
                        }
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(action_button(
                            "关闭",
                            ButtonVariant::Ghost,
                            ButtonSize::Md,
                            None,
                            move || store.permission_prompt_open.set(false),
                        ))
                        .child(action_button(
                            "打开系统设置",
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                            Some(IconName::Settings),
                            move || {
                                platform::request_screen_recording();
                                platform::open_screen_recording_settings();
                            },
                        )),
                ),
        )
}
