//! Styled `Select` dropdown wrapping `nsh_base::select()`.

use nsh_base::{SelectEntry, SelectItem, select};
use nsh_core::prelude::*;

use super::icon::{IconName, IconSize, icon};
use super::tokens::{Motion, TextSize, focus_ring, ui_tokens};

/// Controlled semantic dropdown select with styled trigger, popover surface, and item states.
/// `items` are the values and their titles.
pub fn select_field(
    accessibility_label: &'static str,
    items: impl IntoIterator<Item = (&'static str, &'static str)>,
    selected_value: impl Fn() -> Option<SharedString> + Copy + 'static,
    selected_title: impl Fn() -> SharedString + 'static,
    on_change: impl Fn(Option<SharedString>) + 'static,
) -> impl IntoElement {
    select()
        .accessibility_label(accessibility_label)
        .items(
            items
                .into_iter()
                .map(|(value, title)| SelectItem::new(value, title))
                .collect::<Vec<_>>(),
        )
        .value(selected_value)
        .on_change(move |next: &Option<SharedString>| on_change(next.clone()))
        .cover(false)
        .align(Align::End)
        .offset(px(4.0))
        .popup_style(|s| {
            s.p(px(4.0))
                .rounded(move || ui_tokens().radius_popup)
                .border_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface_elevated)
                .shadow_lg()
                .transition_all()
                .duration(Motion::BASE)
        })
        .popup_starting_style(|s| s.opacity(0.0).translate_y(px(4.0)))
        .popup_ending_style(|s| s.opacity(0.0).duration(Motion::INSTANT))
        // Only a class can style the highlighted row.
        .item_class("focus:bg-foreground/10 disabled:opacity-50")
        .item_style(|s| s.rounded(move || ui_tokens().radius_control))
        .render_item(move |item: &SelectEntry| {
            let value = item.value.clone();
            let chosen = move || selected_value().as_ref() == Some(&value);
            view()
                .px(px(10.0))
                .py(px(6.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    text(item.title.clone())
                        .text_size(TextSize::BODY)
                        .text_color(move || ui_tokens().foreground),
                )
                .child(
                    view()
                        .opacity(move || if chosen() { 1.0_f32 } else { 0.0 })
                        .child(icon(IconName::Check, IconSize::Sm, || {
                            ui_tokens().foreground
                        })),
                )
        })
        .trigger(
            view()
                .h(px(24.0))
                .pl(px(8.0))
                .pr(px(2.0))
                .flex_row()
                .items_center()
                .gap_2()
                .rounded(move || ui_tokens().radius_control)
                .bg(move || ui_tokens().ghost_hover.opacity(0.0))
                .transition_colors()
                .duration(Motion::INSTANT)
                .hover(|s| s.bg(move || ui_tokens().ghost_hover))
                .active(|s| s.bg(move || ui_tokens().secondary_hover))
                .focus_visible(focus_ring)
                .child(
                    text(selected_title)
                        .text_size(TextSize::BODY)
                        .text_color(move || ui_tokens().foreground),
                )
                .child(
                    view()
                        .size(px(20.0))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(move || ui_tokens().secondary)
                        .child(icon(IconName::ChevronsUpDown, IconSize::Sm, || {
                            ui_tokens().foreground
                        })),
                ),
        )
}
