//! The pages of a window as a sidebar wrapping `nsh_base::tabs()`, and the title of the
//! page beside it, in a title bar of the app's own wrapping `nsh_base::title_bar()`.

use nsh_base::{tab, tabs, title_bar};
use nsh_core::desktop::{TitleBarOptions, TitleBarStyle};
use nsh_core::element::desktop::current_window;
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use super::icon::{IconName, IconSize, icon};
use super::tokens::{Motion, TextSize, focus_ring, ui_tokens};

const TITLE_BAR_HEIGHT: Points = px(52.0);
const SIDEBAR_WIDTH: Points = px(180.0);
/// Room between the sidebar's edge and its rows, and between a row's edge and its icon.
const NAV_INSET: Points = px(10.0);
const ROW_INSET: Points = px(9.0);
/// The window's buttons stand over the icons, as far from the left as from the top.
const CONTROLS_INSET: Points = px(19.0);

/// The title bar a window with a [`sidebar`] needs.
pub fn sidebar_title_bar() -> TitleBarOptions {
    let mut options = TitleBarOptions::default();
    options.style = TitleBarStyle::Hidden;
    options.height = Some(TITLE_BAR_HEIGHT);
    options.controls_offset = Some(point(CONTROLS_INSET, CONTROLS_INSET));
    options
}

/// Rows that switch `active` between the values of `entries`, up to the window's top edge.
pub fn sidebar<T: Copy + PartialEq + 'static>(
    accessibility_label: &'static str,
    active: Signal<T>,
    entries: impl IntoIterator<Item = (T, IconName, &'static str)>,
) -> impl IntoElement {
    let window = current_window();
    // As the system's own lists, the choice is gray while the window is in the background.
    let focused = computed(move || window.state().is_none_or(|w| w.focused));

    material(view().w(SIDEBAR_WIDTH))
        .child(title_bar().h(TITLE_BAR_HEIGHT))
        .child(
            tabs()
                .orientation(Axis::Vertical)
                .accessibility_label(accessibility_label)
                .px(NAV_INSET)
                .indicator_style(move |s| {
                    s.left(NAV_INSET)
                        .right(NAV_INSET)
                        .rounded(move || ui_tokens().radius_control)
                        .bg(move || {
                            if focused.get() {
                                ui_tokens().primary
                            } else {
                                ui_tokens().selection_inactive
                            }
                        })
                        .transition_colors()
                        .duration(Motion::INSTANT)
                })
                .children(
                    entries
                        .into_iter()
                        .map(|(value, ic, label)| entry(active, focused, value, ic, label)),
                ),
        )
}

/// The system's sidebar material, which shows what is behind the window.
#[cfg(target_os = "macos")]
fn material(el: View) -> View {
    let mut backdrop = MacOsBackdrop::default();
    backdrop.material = MacOsBackdropMaterial::Sidebar;
    backdrop.blending = MacOsBackdropBlending::BehindWindow;
    backdrop.state = MacOsBackdropState::FollowsWindowActiveState;
    el.macos_backdrop(Some(backdrop))
}

#[cfg(not(target_os = "macos"))]
fn material(el: View) -> View {
    el.bg(move || ui_tokens().sidebar)
}

fn entry<T: Copy + PartialEq + 'static>(
    active: Signal<T>,
    focused: Memo<bool>,
    value: T,
    ic: IconName,
    label: &'static str,
) -> impl IntoElement {
    let selected = move || active.get() == value;
    // The chosen row has the highlight already.
    let wash = move |strength: f32| {
        let wash = ui_tokens().ghost_hover;
        if selected() {
            wash.opacity(0.0)
        } else {
            wash.opacity(strength)
        }
    };
    tab()
        .selected(selected)
        .on_press(move || active.set(value))
        .h(px(32.0))
        .px(ROW_INSET)
        .flex_row()
        .items_center()
        .gap_2()
        .rounded(move || ui_tokens().radius_control)
        .bg(move || wash(0.0))
        .transition_colors()
        .duration(Motion::INSTANT)
        .hover(move |s| s.bg(move || wash(0.6)))
        .active(move |s| s.bg(move || wash(1.0)))
        .focus_visible(focus_ring)
        .child(
            view()
                .size(px(20.0))
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .bg(move || ui_tokens().icon_tile)
                .child(icon(ic, IconSize::Sm, || ui_tokens().icon_tile_foreground)),
        )
        .child(
            text(label)
                .text_size(TextSize::BODY)
                .text_color(move || {
                    if selected() && focused.get() {
                        ui_tokens().primary_foreground
                    } else {
                        ui_tokens().foreground
                    }
                })
                .transition_colors()
                .duration(Motion::INSTANT),
        )
}

/// The title of the page beside a [`sidebar`]. The window moves by it.
pub fn page_header(title: impl IntoReactive<SharedString>) -> impl IntoElement {
    title_bar()
        .h(TITLE_BAR_HEIGHT)
        .border_b_1()
        .border_color(move || ui_tokens().separator)
        .child(
            text(title)
                .px(px(20.0))
                .text_size(TextSize::TITLE)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || ui_tokens().foreground)
                .role(AccessibilityRole::Header),
        )
}
