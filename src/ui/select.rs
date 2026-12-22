//! Styled `Select` dropdown wrapping `nsh_base::select()`.

use nsh_base::{SelectEntry, SelectItem, select};
use nsh_core::prelude::*;

use super::icon::{IconName, IconSize, icon};
use super::tokens::{Motion, TextSize, ui_tokens};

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
        .offset(px(4.0))
        .popup_style(|s| {
            s.p(px(4.0))
                .rounded(move || ui_tokens().radius_card)
                .border_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface_elevated)
                .shadow_lg()
        })
        .item_class("rounded-md focus:bg-accent selected:font-medium disabled:opacity-50")
        .render_item(|item: &SelectEntry| {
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
        })
        .trigger(
            view()
                .h(px(30.0))
                .min_w(px(164.0))
                .px(px(10.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .rounded(move || ui_tokens().radius_control)
                .border_1()
                .border_color(move || ui_tokens().border)
                .bg(move || ui_tokens().surface)
                .cursor_pointer()
                .transition_colors()
                .duration(Motion::INSTANT)
                .hover(|s| s.bg(move || ui_tokens().secondary))
                .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
                .child(
                    text(selected_title)
                        .text_size(TextSize::BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || ui_tokens().foreground),
                )
                .child(icon(IconName::ChevronDown, IconSize::Sm, || {
                    ui_tokens().muted_foreground
                })),
        )
}
