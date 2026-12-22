//! Styled `Button`, `IconButton` and `ToolbarButton` wrapping `nsh_base::button()`, and
//! `ToolbarToggle` wrapping `nsh_base::toggle()`.

use nsh_base::{button, toggle};
use nsh_core::prelude::*;

use super::icon::{IconName, IconSize, icon};
use super::tokens::{Motion, TextSize, ui_tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSize {
    Sm,
    Md,
}

/// Standard styled action button with semantic variant, hover wash, reduced-motion-safe
/// press scale, and visible keyboard focus ring.
pub fn action_button(
    label: impl IntoReactive<SharedString>,
    variant: ButtonVariant,
    size: ButtonSize,
    leading_icon: Option<IconName>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let (h, px_pad, text_sz) = match size {
        ButtonSize::Sm => (px(28.0), px(10.0), TextSize::SMALL),
        ButtonSize::Md => (px(32.0), px(12.0), TextSize::BODY),
    };

    let fg_fn = move || match variant {
        ButtonVariant::Primary => ui_tokens().primary_foreground,
        ButtonVariant::Secondary | ButtonVariant::Ghost => ui_tokens().foreground,
        ButtonVariant::Danger => ui_tokens().destructive_foreground,
    };

    let bg_fn = move || match variant {
        ButtonVariant::Primary => ui_tokens().primary,
        ButtonVariant::Secondary => ui_tokens().secondary,
        ButtonVariant::Ghost => ui_tokens().ghost_hover.opacity(0.0),
        ButtonVariant::Danger => ui_tokens().destructive,
    };

    let hover_bg_fn = move || match variant {
        ButtonVariant::Primary => ui_tokens().primary.opacity(0.90),
        ButtonVariant::Secondary => ui_tokens().secondary_hover,
        ButtonVariant::Ghost => ui_tokens().ghost_hover,
        ButtonVariant::Danger => ui_tokens().destructive.opacity(0.90),
    };

    let mut b = button()
        .on_press(on_press)
        .h(h)
        .px(px_pad)
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1p5()
        .rounded(move || ui_tokens().radius_control)
        .bg(bg_fn)
        .cursor_pointer()
        .transition_all()
        .duration(Motion::INSTANT)
        .hover(move |s| s.bg(hover_bg_fn))
        .active(|s| {
            let s = s.opacity(0.86);
            if reduce_motion() { s } else { s.scale(0.96) }
        })
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
        .disabled_style(|s| s.opacity(0.45));

    if let Some(ic) = leading_icon {
        b = b.child(icon(ic, IconSize::Sm, fg_fn));
    }

    b.child(
        text(label)
            .text_size(text_sz)
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg_fn),
    )
}

/// Compact icon-only button with required accessibility label.
pub fn icon_button(
    ic: IconName,
    accessibility_label: &'static str,
    variant: ButtonVariant,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let fg_fn = move || match variant {
        ButtonVariant::Primary => ui_tokens().primary_foreground,
        ButtonVariant::Secondary | ButtonVariant::Ghost => ui_tokens().foreground,
        ButtonVariant::Danger => ui_tokens().destructive,
    };
    let bg_fn = move || match variant {
        ButtonVariant::Primary => ui_tokens().primary,
        ButtonVariant::Secondary => ui_tokens().secondary,
        ButtonVariant::Ghost | ButtonVariant::Danger => ui_tokens().ghost_hover.opacity(0.0),
    };
    let hover_bg_fn = move || match variant {
        ButtonVariant::Primary => ui_tokens().primary.opacity(0.90),
        ButtonVariant::Secondary => ui_tokens().secondary_hover,
        ButtonVariant::Ghost | ButtonVariant::Danger => ui_tokens().ghost_hover,
    };

    button()
        .accessibility_label(accessibility_label)
        .on_press(on_press)
        .size(px(30.0))
        .items_center()
        .justify_center()
        .rounded(move || ui_tokens().radius_control)
        .bg(bg_fn)
        .cursor_pointer()
        .transition_all()
        .duration(Motion::INSTANT)
        .hover(move |s| s.bg(hover_bg_fn))
        .active(|s| {
            let s = s.opacity(0.84);
            if reduce_motion() { s } else { s.scale(0.95) }
        })
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
        .child(icon(ic, IconSize::Md, fg_fn))
}

/// A tool of the Capture Action Toolbar that is on or off, shown filled with the accent
/// while on. Laid out as [`toolbar_button`].
pub fn toolbar_toggle(
    ic: IconName,
    label: &'static str,
    shortcut_hint: &'static str,
    on: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    let fg_fn = move || {
        if on() {
            ui_tokens().primary_foreground
        } else {
            ui_tokens().foreground
        }
    };
    let hint_fn = move || {
        if on() {
            ui_tokens().primary_foreground.opacity(0.75)
        } else {
            ui_tokens().muted_foreground
        }
    };

    toggle()
        .pressed(on)
        .accessibility_label(label)
        .on_change(move |next: &bool| on_change(*next))
        .h(px(30.0))
        .px(px(9.0))
        .items_center()
        .justify_center()
        .rounded(move || ui_tokens().radius_control)
        .bg(move || ui_tokens().ghost_hover.opacity(0.0))
        .cursor_pointer()
        .transition_all()
        .duration(Motion::INSTANT)
        .hover(move |s| s.bg(move || ui_tokens().ghost_hover))
        .aria_pressed(move |s| s.bg(move || ui_tokens().primary))
        .active(|s| {
            let s = s.opacity(0.85);
            if reduce_motion() { s } else { s.scale(0.96) }
        })
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
        .child(tool_content(ic, label, shortcut_hint, fg_fn, hint_fn))
}

/// Compact floating Capture Action Toolbar button (icon + label + subtle shortcut hint).
pub fn toolbar_button(
    ic: IconName,
    label: &'static str,
    shortcut_hint: &'static str,
    primary: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let fg_fn = move || {
        if primary {
            ui_tokens().primary_foreground
        } else {
            ui_tokens().foreground
        }
    };
    let hint_fn = move || {
        if primary {
            ui_tokens().primary_foreground.opacity(0.75)
        } else {
            ui_tokens().muted_foreground
        }
    };
    let bg_fn = move || {
        if primary {
            ui_tokens().primary
        } else {
            ui_tokens().ghost_hover.opacity(0.0)
        }
    };
    let hover_fn = move || {
        if primary {
            ui_tokens().primary.opacity(0.90)
        } else {
            ui_tokens().ghost_hover
        }
    };

    button()
        .accessibility_label(label)
        .on_press(on_press)
        .h(px(30.0))
        .px(px(9.0))
        .items_center()
        .justify_center()
        .rounded(move || ui_tokens().radius_control)
        .bg(bg_fn)
        .cursor_pointer()
        .transition_all()
        .duration(Motion::INSTANT)
        .hover(move |s| s.bg(hover_fn))
        .active(|s| {
            let s = s.opacity(0.85);
            if reduce_motion() { s } else { s.scale(0.96) }
        })
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
        .child(tool_content(ic, label, shortcut_hint, fg_fn, hint_fn))
}

/// What a tool of the toolbar shows: its icon, its name and its key.
fn tool_content(
    ic: IconName,
    label: &'static str,
    shortcut_hint: &'static str,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
    hint_color: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_1p5()
        .child(icon(ic, IconSize::Sm, color))
        .child(
            text(label)
                .text_size(TextSize::SMALL)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color),
        )
        .child(
            text(shortcut_hint)
                .text_size(TextSize::SMALL)
                .font_family("ui-monospace")
                .text_color(hint_color),
        )
}
