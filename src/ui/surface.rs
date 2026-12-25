//! Grouped surfaces, preference rows, section headers, hairlines, and floating glass bar.

use nsh_core::prelude::*;

use super::tokens::{TextSize, apply_floating_glass, ui_tokens};

/// Room between the edge of a card and what its rows hold; headings share it.
const ROW_INSET: Points = px(10.0);

/// Grouped macOS settings card container.
pub fn card() -> View {
    view()
        .rounded(move || ui_tokens().radius_card)
        .bg(move || ui_tokens().surface)
        .overflow_hidden()
}

/// The sections of a page, one under the other.
pub fn sections() -> View {
    view().gap(px(30.0))
}

/// Cards that belong together, with their heading if they have one.
pub fn section() -> View {
    view().gap(px(10.0))
}

/// Section heading above a grouped card.
pub fn section_header(title: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(title)
        .text_size(TextSize::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || ui_tokens().foreground)
        .role(AccessibilityRole::Header)
        .px(ROW_INSET)
}

/// Hairline between two rows of a card, as wide as what they hold.
pub fn separator() -> impl IntoElement {
    view()
        .h(px(1.0))
        .mx(ROW_INSET)
        .bg(move || ui_tokens().separator)
}

/// A preference row: its name on the left, its control on the right.
pub fn setting_row(
    title: impl IntoReactive<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    row(row_title(title), control)
}

/// A preference row with a line under its name. The line is for a value or a prerequisite
/// the user must know, never for what the setting does.
pub fn setting_row_with(
    title: impl IntoReactive<SharedString>,
    detail: impl IntoElement,
    control: impl IntoElement,
) -> impl IntoElement {
    row(
        view().gap(px(2.0)).child(row_title(title)).child(detail),
        control,
    )
}

fn row_title(title: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(title)
        .text_size(TextSize::BODY)
        .text_color(move || ui_tokens().foreground)
}

fn row(names: impl IntoElement, control: impl IntoElement) -> impl IntoElement {
    view()
        .px(ROW_INSET)
        .py(px(6.0))
        .min_h(px(36.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(view().flex_1().child(names))
        .child(control)
}

/// The line under the name of a [`setting_row_with`].
pub fn detail_text(content: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(content)
        .text_size(TextSize::SMALL)
        .text_color(move || ui_tokens().muted_foreground)
}

/// What went wrong, above the cards of a page.
pub fn error_text(content: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(content)
        .px(ROW_INSET)
        .text_size(TextSize::SMALL)
        .text_color(move || ui_tokens().destructive)
        .role(AccessibilityRole::Alert)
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
