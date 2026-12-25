//! Screen Recording permission guidance window shown only if capture is invoked
//! before macOS Screen Recording permission has been granted.

use nsh_core::element::desktop::{current_window, quit};
use nsh_core::prelude::*;

use crate::platform;
use crate::state::AppStore;
use crate::ui::{
    ButtonSize, ButtonVariant, IconName, IconSize, TextSize, action_button, icon, ui_tokens,
};

pub fn permission_prompt_view(store: AppStore) -> impl IntoElement {
    let window = current_window();
    let recheck_window = window.clone();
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
                                .text_size(TextSize::TITLE)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || ui_tokens().foreground),
                        )
                        .child(
                            text("在「系统设置 → 隐私与安全性 → 录屏与系统录音」中打开 Pixpaste，再点「重新打开」。")
                                .text_size(TextSize::SMALL)
                                .text_color(move || ui_tokens().muted_foreground),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(action_button(
                    "重新打开",
                    ButtonVariant::Secondary,
                    ButtonSize::Md,
                    Some(IconName::Refresh),
                    move || {
                        store.refresh_permissions();
                        if store.permissions.with_untracked(|p| p.screen_recording) {
                            recheck_window.close();
                            store.start_capture();
                            return;
                        }
                        match platform::reopen_after_quit() {
                            Ok(()) => quit(),
                            Err(e) => log::error!("Could not reopen the app: {e}"),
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
                            move || window.close(),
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
