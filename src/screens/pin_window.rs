//! Floating always-on-top pinned screenshot window (`WindowKind::Panel`).
//!
//! The image is an NSH pixel buffer; the whole view drags the window. Scrolling zooms
//! around the center, Option + scroll changes the opacity, and every action is also in
//! the context menu and on the keyboard.

use std::rc::Rc;

use nsh_core::desktop::WindowFrame;
use nsh_core::element::desktop::{MenuItem, WindowRef, current_window, popup_menu};
use nsh_core::element::{ImageSrc, WheelDelta};
use nsh_core::prelude::*;
use nsh_core::{ImageRendering, TouchEvent, TouchPhase};
use pixpaste_core::geometry::Point2f;
use pixpaste_core::pin::{PinView, ScrollStep};

use crate::platform;
use crate::session::PinImageData;
use crate::state::AppStore;
use crate::ui::{Motion, focus_with_window, key_code, ui_tokens};

/// Zoom of one `+` / `-` key press.
const KEY_ZOOM: f64 = 1.12;

/// Content of an independent floating pinned screenshot window.
pub fn pin_window_view(store: AppStore, pin: &PinImageData) -> impl IntoElement + use<> {
    let pin_id = pin.id;
    let pin = Rc::new(pin.clone());
    // A window cut out keeps its own rounded edge; a square frame would cut across it.
    let framed = !pin.image.has_alpha();
    let base = pin.initial_bounds.size();
    let source = ImageSrc::rgba(
        pin.image.width(),
        pin.image.height(),
        pin.image.surface_pixels(),
    )
    .size(size(px(base.width as f32), px(base.height as f32)));

    let window = current_window();
    let shown = signal(PinView::new(base));
    let hovered = signal(false);
    let root = element_ref();

    let zoom = {
        let window = window.clone();
        move |change: &dyn Fn(&mut PinView)| {
            shown.update(change);
            fit_window(&window, shown.get_untracked());
        }
    };
    let on_wheel = {
        let zoom = zoom.clone();
        move |e: &WheelEvent| {
            // A positive delta scrolls down; scrolling up zooms in.
            let step = match e.delta {
                WheelDelta::Points(d) => ScrollStep::Points(-f64::from(d.y.0)),
                WheelDelta::Lines(d) => ScrollStep::Lines(-f64::from(d.y)),
            };
            if e.modifiers.alt {
                shown.update(|v| v.scroll_opacity(step));
            } else if store.config.with_untracked(|c| c.pin_scroll_zoom) {
                zoom(&|v| v.scroll_zoom(step));
            }
        }
    };
    let on_key = {
        let (zoom, pin) = (zoom.clone(), Rc::clone(&pin));
        move |e: &KeyEvent| match (&*key_code(e), e.modifiers.cmd) {
            ("Escape", _) | ("KeyW", true) => store.close_pin(pin_id),
            ("KeyC", true) => store.copy_pin(&pin),
            ("KeyS", true) => store.save_pin(&pin),
            ("Digit0" | "Numpad0", _) => zoom(&PinView::reset_zoom),
            ("Equal" | "NumpadAdd", _) => zoom(&|v| v.zoom_by(KEY_ZOOM)),
            ("Minus" | "NumpadSubtract", _) => zoom(&|v| v.zoom_by(1.0 / KEY_ZOOM)),
            _ => {}
        }
    };
    let open_menu = move |_: &ContextMenuEvent| {
        let zoom = zoom.clone();
        let (copied, saved) = (Rc::clone(&pin), Rc::clone(&pin));
        let opacity = |label: &str, value: f64| {
            MenuItem::new(label)
                .checked(shown.with_untracked(|v| (v.opacity() - value).abs() < 0.005))
                .on_select(move || shown.update(|v| v.set_opacity(value)))
        };
        drop(popup_menu(vec![
            MenuItem::new("复制图片")
                .shortcut("mod+c")
                .on_select(move || store.copy_pin(&copied)),
            MenuItem::new("保存图片…")
                .shortcut("mod+s")
                .on_select(move || store.save_pin(&saved)),
            MenuItem::separator(),
            MenuItem::new("实际大小").on_select(move || zoom(&PinView::reset_zoom)),
            opacity("不透明度 100%", 1.0),
            opacity("不透明度 75%", 0.75),
            opacity("不透明度 50%", 0.5),
            MenuItem::separator(),
            MenuItem::new("关闭贴图")
                .shortcut("mod+w")
                .on_select(move || store.close_pin(pin_id)),
            MenuItem::new("关闭全部贴图").on_select(move || store.close_all_pins()),
        ]));
    };

    focus_with_window(root);

    view()
        .element_ref(&root)
        .relative()
        .size_full()
        .focusable(true)
        .capture_keys(KeyCapture::All)
        // On macOS NSH 0.10.1 moves such a window itself with every event, and zooms it on a
        // double click without telling the app. There the system drags it instead.
        .window_drag(cfg!(not(target_os = "macos")))
        .on_touch(|e: &TouchEvent| {
            if e.phase == TouchPhase::Start {
                platform::drag_window_under_pointer();
            }
        })
        .label("贴图")
        .opacity(move || shown.with(|v| v.opacity() as f32))
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .on_press(move |e: &PressEvent| {
            root.focus();
            if e.clicks >= 2 && store.config.with_untracked(|c| c.pin_double_click_close) {
                store.close_pin(pin_id);
            }
        })
        .on_wheel(on_wheel)
        .on_key_down(on_key)
        .on_context_menu(open_menu)
        .child(
            image(source)
                .size_full()
                .object_fit(ResizeMode::Stretch)
                .style_when(
                    move || shown.with(PinView::is_sharp),
                    |s| s.image_rendering(ImageRendering::Pixelated),
                ),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .border(px(if framed { 1.0 } else { 0.0 }))
                .border_color(move || {
                    if hovered.get() {
                        ui_tokens().pin_border_hover
                    } else {
                        ui_tokens().pin_border
                    }
                })
                .transition_colors()
                .duration(Motion::INSTANT),
        )
}

/// Sizes `window` for `view`, around the center it has now.
fn fit_window(window: &WindowRef, view: PinView) {
    let Some(state) = untracked(|| window.state()) else {
        return;
    };
    let now = state.bounds;
    let frame = view.frame_around(Point2f::new(
        f64::from(now.origin.x.0 + now.size.width.0 * 0.5),
        f64::from(now.origin.y.0 + now.size.height.0 * 0.5),
    ));
    window.set_bounds(WindowFrame {
        x: Some(px(frame.x as f32)),
        y: Some(px(frame.y as f32)),
        width: Some(px(frame.width as f32)),
        height: Some(px(frame.height as f32)),
        animated: None,
    });
}
