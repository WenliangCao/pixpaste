//! Grouped surfaces, preference rows, section headers, hairlines, and floating glass bar.

use nsh_core::prelude::*;

use super::tokens::{TextSize, apply_floating_glass, ui_tokens};

/// Grouped macOS settings card container.
pub fn card() -> View {
    view()
        .rounded(move || ui_tokens().radius_card)
        .border_1()
        .border_color(move || ui_tokens().border)
        .bg(move || ui_tokens().surface)
        .overflow_hidden()
}

/// Section heading above a grouped card.
pub fn section_header(title: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(title)
        .text_size(TextSize::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || ui_tokens().muted_foreground)
        .px(px(4.0))
}

/// Horizontal 1pt hairline divider inside a card.
pub fn separator() -> impl IntoElement {
    view().h(px(1.0)).w_full().bg(move || ui_tokens().border)
}

/// A preference row: its name on the left, its control on the right.
pub fn setting_row(
    title: impl IntoReactive<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    setting_row_with(title, view(), control)
}

/// A preference row with a line under its name. The line is for a value or a prerequisite
/// the user must know, never for what the setting does.
pub fn setting_row_with(
    title: impl IntoReactive<SharedString>,
    detail: impl IntoElement,
    control: impl IntoElement,
) -> impl IntoElement {
    view()
        .px(px(14.0))
        .py(px(11.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            view()
                .flex_1()
                .child(
                    text(title)
                        .text_size(TextSize::BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || ui_tokens().foreground),
                )
                .child(detail),
        )
        .child(control)
}

/// The line under the name of a [`setting_row_with`].
pub fn detail_text(content: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(content)
        .mt(px(2.0))
        .text_size(TextSize::SMALL)
        .text_color(move || ui_tokens().muted_foreground)
}

/// Floating glass container for the Capture Action Toolbar.
pub fn floating_toolbar() -> View {
    apply_floating_glass(view())
        .px(px(6.0))
        .py(px(5.0))
        .flex_row()
        .items_center()
        .gap(px(3.0))
}
