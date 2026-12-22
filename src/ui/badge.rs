//! Semantic status pills (`StatusBadge`) and monospace shortcut keycaps (`Kbd`).

use nsh_core::prelude::*;

use super::tokens::{Motion, TextSize, ui_tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Success,
    Warning,
    Accent,
    Neutral,
}

/// Compact semantic status pill (e.g. permission state, shortcut status).
pub fn status_badge(
    label: impl IntoReactive<SharedString>,
    tone: impl Fn() -> BadgeTone + Copy + 'static,
) -> impl IntoElement {
    view()
        .px(px(8.0))
        .py(px(3.0))
        .rounded_full()
        .bg(move || match tone() {
            BadgeTone::Success => ui_tokens().success_tint,
            BadgeTone::Warning => ui_tokens().warning_tint,
            BadgeTone::Accent => ui_tokens().accent_tint,
            BadgeTone::Neutral => ui_tokens().secondary,
        })
        .transition_colors()
        .duration(Motion::BASE)
        .child(
            text(label)
                .text_size(TextSize::SMALL)
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || match tone() {
                    BadgeTone::Success => ui_tokens().success,
                    BadgeTone::Warning => ui_tokens().warning,
                    BadgeTone::Accent => ui_tokens().primary,
                    BadgeTone::Neutral => ui_tokens().muted_foreground,
                }),
        )
}

/// Monospace keyboard shortcut cap (`F1`, `⌘S`, `Tab`).
pub fn kbd(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    view()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(move || ui_tokens().border)
        .bg(move || ui_tokens().secondary)
        .child(
            text(label)
                .text_size(TextSize::SMALL)
                .font_family("ui-monospace")
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || ui_tokens().foreground),
        )
}
