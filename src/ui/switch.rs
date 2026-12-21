//! Styled macOS-native `Switch` wrapping `nsh_base::switch()`.

use nsh_base::switch;
use nsh_core::prelude::*;

use super::tokens::{Motion, ui_tokens};

/// Controlled toggle switch with styled track, smooth thumb slide, and focus ring.
pub fn switch_control(
    accessibility_label: &'static str,
    checked: impl Fn() -> bool + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    switch()
        .accessibility_label(accessibility_label)
        .checked(checked)
        .on_change(move |v: &bool| on_change(*v))
        .cursor_pointer()
        .focus_visible(|s| {
            s.rounded_full()
                .outline(px(2.0))
                .outline_color(move || ui_tokens().ring)
        })
        .track_style(|s| {
            s.w(px(36.0))
                .h(px(20.0))
                .p(px(2.0))
                .rounded_full()
                .justify_center()
                .bg(move || ui_tokens().switch_track_off)
                .transition_colors()
                .duration(Motion::FAST)
                .checked(|s| s.bg(move || ui_tokens().primary))
        })
        .thumb_style(|s| {
            s.size(px(16.0))
                .rounded_full()
                .bg(move || ui_tokens().switch_thumb)
                .shadow_sm()
                .transition_transform()
                .duration(Motion::FAST)
                .checked(|s| s.translate_x(px(16.0)))
        })
}
