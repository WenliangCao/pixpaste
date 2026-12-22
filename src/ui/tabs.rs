//! Styled `Tabs` wrapping `nsh_base::tabs()`: a segmented control with one highlight that
//! slides to the chosen tab.

use nsh_base::{tab, tabs};
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use super::icon::{IconName, IconSize, icon};
use super::tokens::{Motion, TextSize, ui_tokens};

/// Room between the control's edge and its tabs.
const INSET: f32 = 3.0;

/// Tabs of equal width that switch `active` between the values of `entries`.
pub fn tab_bar<T: Copy + PartialEq + 'static>(
    accessibility_label: &'static str,
    active: Signal<T>,
    entries: impl IntoIterator<Item = (T, IconName, &'static str)>,
) -> impl IntoElement {
    tabs()
        .orientation(Axis::Horizontal)
        .accessibility_label(accessibility_label)
        .flex_row()
        .gap_1()
        .p(px(INSET))
        // The tabs' own radius lies inside it by the inset.
        .rounded(move || ui_tokens().radius_card)
        .bg(move || ui_tokens().canvas)
        .indicator_style(|s| {
            s.top(px(INSET))
                .bottom(px(INSET))
                .rounded(move || ui_tokens().radius_control)
                .bg(move || ui_tokens().surface_elevated)
                .shadow_sm()
        })
        .children(
            entries
                .into_iter()
                .map(|(value, ic, label)| entry(active, value, ic, label)),
        )
}

fn entry<T: Copy + PartialEq + 'static>(
    active: Signal<T>,
    value: T,
    ic: IconName,
    label: &'static str,
) -> impl IntoElement {
    let selected = move || active.get() == value;
    tab()
        .selected(selected)
        .on_press(move || active.set(value))
        .flex_1()
        .h(px(28.0))
        .px(px(8.0))
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1p5()
        .rounded(move || ui_tokens().radius_control)
        .bg(move || ui_tokens().ghost_hover.opacity(0.0))
        .transition_all()
        .duration(Motion::INSTANT)
        // The chosen tab has the highlight already.
        .hover(move |s| {
            s.bg(move || {
                let wash = ui_tokens().ghost_hover;
                if selected() { wash.opacity(0.0) } else { wash }
            })
        })
        .active(|s| {
            let s = s.opacity(0.85);
            if reduce_motion() { s } else { s.scale(0.98) }
        })
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
        .child(icon(ic, IconSize::Sm, move || {
            if selected() {
                ui_tokens().primary
            } else {
                ui_tokens().muted_foreground
            }
        }))
        .child(
            text(label)
                .text_size(TextSize::SMALL)
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if selected() {
                        ui_tokens().foreground
                    } else {
                        ui_tokens().muted_foreground
                    }
                }),
        )
}
