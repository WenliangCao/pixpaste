//! Styled `Switch` wrapping `nsh_base::switch()`, in the size the system gives a switch in a
//! settings form.

use nsh_base::switch;
use nsh_core::prelude::*;

use super::tokens::{Motion, focus_ring, ui_tokens};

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
        .focus_visible(|s| focus_ring(s.rounded_full()))
        .track_style(|s| {
            s.w(px(36.0))
                .h(px(16.0))
                .p(px(1.5))
                .rounded_full()
                .justify_center()
                .bg(move || ui_tokens().switch_track_off)
                .transition_colors()
                .duration(Motion::FAST)
                .checked(|s| s.bg(move || ui_tokens().primary))
        })
        .thumb_style(|s| {
            s.w(px(21.0))
                .h(px(13.0))
                .rounded_full()
                .bg(move || ui_tokens().switch_thumb)
                .shadow_sm()
                .transition_transform()
                .duration(Motion::FAST)
                .checked(|s| s.translate_x(px(12.0)))
        })
}
