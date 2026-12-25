//! Full-screen capture overlay of one display: the frozen picture, the selection on it, a
//! pixel magnifier and the action toolbar.
//!
//! What the pointer and the keys do is `pixpaste_core::OverlayState`; this draws it. The
//! picture is mounted once, and a move only re-binds the few small views over it.

use std::rc::Rc;
use std::sync::Arc;

use nsh_core::element::{ImageSrc, WheelDelta};
use nsh_core::prelude::*;
use nsh_core::{ImageRendering, TouchEvent, TouchPhase};
use pixpaste_core::color::sample_pixel;
use pixpaste_core::geometry::{
    Point2f, Rect2f, Size2f, place_magnifier, place_size_badge, place_toolbar,
};
use pixpaste_core::{
    ColorFormat, CursorHint, DetectionConfig, OverlayState, RgbColor, SelectionAction,
    WindowCandidate,
};
use tokio::sync::watch;

use crate::platform::AxProbeWorker;
use crate::session::{CapturedDisplay, Mosaic};
use crate::state::{AppStore, CaptureAction};
use crate::ui::{
    ButtonVariant, IconName, Motion, TextSize, floating_toolbar, focus_with_window, icon_button,
    key_code, toolbar_button, toolbar_toggle, ui_tokens,
};

/// The toolbar and the size badge until they are laid out.
const TOOLBAR_SIZE: Size2f = Size2f::new(360.0, 42.0);
const BADGE_SIZE: Size2f = Size2f::new(120.0, 24.0);
/// Below this side, handles would cover the selection.
const MIN_SIDE_WITH_HANDLES: f64 = 12.0;
const HANDLE: f32 = 9.0;
/// How far, in points, a selection may be from a window's frame to cut the window out.
const WINDOW_FRAME_SLACK: f64 = 0.5;

const MAGNIFIER_COLS: usize = 13;
const MAGNIFIER_ROWS: usize = 9;
const MAGNIFIER_CELL: f32 = 11.0;
const MAGNIFIER_WIDTH: f32 = MAGNIFIER_COLS as f32 * MAGNIFIER_CELL;
const MAGNIFIER_GRID_HEIGHT: f32 = MAGNIFIER_ROWS as f32 * MAGNIFIER_CELL;
const MAGNIFIER_FOOTER: f32 = 46.0;

/// The overlay of one display. `pointer` is in global points.
pub fn capture_overlay_view(
    store: AppStore,
    display: Arc<CapturedDisplay>,
    windows: Arc<[WindowCandidate]>,
    pointer: Option<Point2f>,
) -> impl IntoElement + use<> {
    let info = &display.info;
    let bounds = info.local_bounds();
    let outside = Point2f::new(-1.0, -1.0);
    let overlay = signal_with(
        OverlayState::new(
            info.clone(),
            &windows,
            pointer.map_or(outside, |at| info.global_to_local_point(at)),
        ),
        SignalEquals::Never,
    );
    let color_format = signal(ColorFormat::HexUpper);
    // Oldest first; they belong to this display's capture.
    let mosaics = signal(Vec::<Mosaic>::new());
    // The magnifier shows it too, enlarged.
    let picture = ImageSrc::rgba(
        display.image.width(),
        display.image.height(),
        display.image.surface_pixels(),
    )
    .size(size(px(bounds.width as f32), px(bounds.height as f32)));
    let refresh = candidate_refresh(store, overlay, &display);
    // Populate initial hover highlight on frame zero.
    refresh();

    let active = computed(move || overlay.with(|o| o.selection.active_rect()));
    let settled = computed(move || overlay.with(|o| o.selection.show_toolbar()));
    let magnified = computed(move || {
        overlay.with(OverlayState::shows_magnifier) && store.config.with(|c| c.show_magnifier)
    });

    let run = {
        let display = Arc::clone(&display);
        move |action: CaptureAction| {
            let rect = overlay.with_untracked(|o| o.selection.active_rect());
            if let Some(rect) = rect {
                let global = display.info.local_to_global_rect(rect);
                // Front to back, so the window seen wins over one of the same frame behind it.
                let window = windows
                    .iter()
                    .find(|w| w.bounds.approx_eq(global, WINDOW_FRAME_SLACK))
                    .map(|w| w.id);
                mosaics.with_untracked(|m| {
                    store.finish_capture(&display, rect, window, m, action);
                });
            }
        }
    };

    view()
        .relative()
        .size_full()
        .overflow_hidden()
        .child(
            image(picture.clone())
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Stretch),
        )
        .child(surface(
            store,
            overlay,
            mosaics,
            color_format,
            &display,
            refresh,
            run.clone(),
        ))
        .child(when(move || magnified.get(), {
            let display = Arc::clone(&display);
            move || magnifier(overlay, color_format, &display, picture.clone(), bounds)
        }))
        .child(when(
            move || settled.get(),
            move || toolbar(store, overlay, active, bounds, run.clone()),
        ))
}

/// Looks up what is under the pointer again: windows and visual regions at once,
/// accessibility elements when their app has answered.
fn candidate_refresh(
    store: AppStore,
    overlay: Signal<OverlayState>,
    display: &Arc<CapturedDisplay>,
) -> Rc<dyn Fn()> {
    // The worker owns the sender: dropped with this closure, it ends the task below.
    let (updated, mut updates) = watch::channel(());
    let probe = store
        .config
        .with_untracked(|c| c.detect_accessibility)
        .then(|| AxProbeWorker::start(Arc::new(move || updated.send_replace(()))))
        .flatten();

    let display = Arc::clone(display);
    let refresh: Rc<dyn Fn()> = Rc::new(move || {
        let config = store.config.with_untracked(|c| DetectionConfig {
            detect_windows: c.detect_windows,
            detect_accessibility: c.detect_accessibility,
            detect_visual_regions: c.detect_visual_regions,
        });
        let at = overlay.with_untracked(|o| display.info.local_to_global_point(o.selection.cursor));
        let elements = probe.as_ref().map_or_else(Vec::new, |probe| {
            probe.request_at(at);
            probe.cached_near(at)
        });
        overlay.update(|o| {
            if let Some(index) = display.visual_index() {
                o.set_visual_index(index);
            }
            o.refresh_candidates(&elements, &display.image.as_buffer(), config);
        });
    });

    let weak = Rc::downgrade(&refresh);
    spawn(async move {
        while updates.changed().await.is_ok() {
            let Some(refresh) = weak.upgrade() else { break };
            refresh();
        }
    });
    refresh
}

/// The selection over the frozen picture, which hears the pointer and the keys.
fn surface(
    store: AppStore,
    overlay: Signal<OverlayState>,
    mosaics: Signal<Vec<Mosaic>>,
    color_format: Signal<ColorFormat>,
    display: &Arc<CapturedDisplay>,
    refresh: Rc<dyn Fn()>,
    run: impl Fn(CaptureAction) + Clone + 'static,
) -> impl IntoElement {
    let bounds = display.info.local_bounds();
    let active = computed(move || overlay.with(|o| o.selection.active_rect()));

    let root = element_ref();
    focus_with_window(root);
    // A press on the toolbar moves the focus to the window itself, where no key is heard.
    root.on_focus_out(move || root.focus());

    let cancel: Rc<dyn Fn()> = {
        let refresh = Rc::clone(&refresh);
        Rc::new(move || {
            let mut exits = false;
            overlay.update(|o| exits = o.cancel() == SelectionAction::ExitCapture);
            if exits {
                store.cancel_capture();
            } else {
                // The mosaics went with the selection they were made in.
                mosaics.set(Vec::new());
                refresh();
            }
        })
    };

    let on_mouse_move = {
        let refresh = Rc::clone(&refresh);
        move |e: &MouseEvent| {
            let shift = e.modifiers.shift;
            color_format.set(if shift {
                ColorFormat::Rgb
            } else {
                ColorFormat::HexUpper
            });
            // A drag goes on outside the display too, so `on_touch` follows it.
            if e.pressed_button.is_none() {
                overlay.update(|o| {
                    o.set_pointer_inside(true);
                    o.selection.on_mouse_move(at(e.position), shift);
                });
                refresh();
            }
        }
    };
    let on_press_down = {
        let run = run.clone();
        move |e: &PressEvent| {
            root.focus();
            let mut action = SelectionAction::None;
            overlay.update(|o| {
                if !o.begin_mosaic(at(e.position)) {
                    action = o.selection.on_mouse_down(at(e.position), e.clicks);
                }
            });
            if action == SelectionAction::QuickCopy
                && store.config.with_untracked(|c| c.double_click_to_copy)
            {
                run(CaptureAction::Copy);
            }
        }
    };
    let on_touch = {
        let refresh = Rc::clone(&refresh);
        let display = Arc::clone(display);
        move |e: &TouchEvent| {
            let Some(to) = e.points.first().map(|p| at(p.page)) else {
                return;
            };
            let drawing = overlay.with_untracked(OverlayState::is_drawing_mosaic);
            match e.phase {
                TouchPhase::Start => {}
                TouchPhase::Move if drawing => overlay.update(|o| o.drag_mosaic(to)),
                TouchPhase::Move => overlay.update(|o| {
                    let square = color_format.get_untracked() == ColorFormat::Rgb;
                    o.selection.on_mouse_move(to, square);
                }),
                TouchPhase::End | TouchPhase::Cancel if drawing => {
                    let mut covered = None;
                    overlay.update(|o| {
                        o.drag_mosaic(to);
                        covered = o.end_mosaic();
                    });
                    if e.phase == TouchPhase::End
                        && let Some(rect) = covered
                    {
                        match display.mosaic(rect) {
                            Ok(m) => mosaics.update(|all| all.push(m)),
                            Err(e) => log::error!("Mosaic failed: {e}"),
                        }
                    }
                }
                TouchPhase::End | TouchPhase::Cancel => {
                    overlay.update(|o| {
                        o.selection.on_mouse_up(to);
                    });
                    refresh();
                }
            }
        }
    };
    let on_wheel = move |e: &WheelEvent| {
        let down = match e.delta {
            WheelDelta::Points(d) => d.y.0,
            WheelDelta::Lines(d) => d.y,
        };
        if down.abs() >= 0.5 {
            overlay.update(|o| o.cycle_candidate(if down < 0.0 { 1 } else { -1 }));
        }
    };
    let on_key = {
        let (display, cancel) = (Arc::clone(display), Rc::clone(&cancel));
        move |e: &KeyEvent| {
            let m = e.modifiers;
            let nudge = |dx, dy| {
                let step = if m.alt {
                    1.0 / display.info.scale_factor
                } else if m.cmd && m.shift {
                    10.0
                } else {
                    1.0
                };
                overlay.update(|o| {
                    o.set_pointer_inside(true);
                    o.selection.nudge(dx, dy, m.shift, step);
                });
                refresh();
            };
            match &*key_code(e) {
                "Escape" => cancel(),
                "Enter" | "NumpadEnter" => run(CaptureAction::Copy),
                "KeyC" if m.cmd => run(CaptureAction::Copy),
                "KeyC" => copy_color(store, overlay, color_format, &display),
                "KeyT" | "F3" => run(CaptureAction::Pin),
                "KeyS" if m.cmd => run(CaptureAction::Save),
                "KeyM" if !m.cmd => overlay.update(OverlayState::toggle_mosaic_tool),
                "KeyZ" if m.cmd => mosaics.update(|all| {
                    all.pop();
                }),
                "KeyA" if m.cmd => overlay.update(|o| {
                    o.selection.select_all();
                }),
                "Tab" => overlay.update(|o| o.cycle_candidate(if m.shift { -1 } else { 1 })),
                "ArrowLeft" => nudge(-1, 0),
                "ArrowRight" => nudge(1, 0),
                "ArrowUp" => nudge(0, -1),
                "ArrowDown" => nudge(0, 1),
                "KeyA" => nudge(-1, 0),
                "KeyD" if !m.cmd => nudge(1, 0),
                "KeyW" if !m.cmd => nudge(0, -1),
                "KeyS" => nudge(0, 1),
                _ => {}
            }
        }
    };

    view()
        .element_ref(&root)
        .absolute()
        .inset_0()
        .focusable(true)
        .capture_keys(KeyCapture::All)
        .label("截图选区")
        .cursor(move || {
            overlay.with(|o| match o.cursor_hint() {
                CursorHint::Crosshair => Cursor::Crosshair,
                CursorHint::Move => Cursor::Grab,
                CursorHint::ResizeEw => Cursor::EwResize,
                CursorHint::ResizeNs => Cursor::NsResize,
                CursorHint::ResizeNwSe => Cursor::NwseResize,
                CursorHint::ResizeNeSw => Cursor::NeswResize,
            })
        })
        .on_mouse_move(on_mouse_move)
        .on_mouse_leave(move |_: &MouseEvent| overlay.update(|o| o.set_pointer_inside(false)))
        .on_press_down(on_press_down)
        .on_touch(on_touch)
        .on_wheel(on_wheel)
        .on_key_down(on_key)
        .on_context_menu(move |_: &ContextMenuEvent| cancel())
        .child(each(
            mosaics,
            |m| m.id,
            |m, _| mosaic_view(&m.get_untracked()),
        ))
        .child(when(
            move || overlay.with(OverlayState::is_drawing_mosaic),
            move || mosaic_draft(overlay),
        ))
        .children(dims(active, bounds))
        .child(when(
            move || active.with(Option::is_some),
            move || selection_frame(overlay, active),
        ))
        .child(when(
            move || active.with(Option::is_some),
            move || size_badge(overlay, active, bounds),
        ))
}

/// Copies the color of the pixel under the pointer.
fn copy_color(
    store: AppStore,
    overlay: Signal<OverlayState>,
    format: Signal<ColorFormat>,
    display: &CapturedDisplay,
) {
    let (x, y) = overlay.with_untracked(|o| display.info.local_point_to_pixel(o.selection.cursor));
    if let Some(color) = sample_pixel(&display.image.as_buffer(), x, y) {
        let color = color.format(format.get_untracked());
        let copied = set_clipboard_text(color.clone());
        spawn(async move {
            if let ClipboardWrite::Failed = copied.await {
                store.report_error(format!("复制色值 {color} 失败"));
            }
        });
    }
}

/// A covered area, as it will be copied.
fn mosaic_view(m: &Mosaic) -> impl IntoElement + use<> {
    let rect = m.rect;
    let patch = ImageSrc::rgba(m.patch.width(), m.patch.height(), m.patch.surface_pixels())
        .size(size(px(rect.width as f32), px(rect.height as f32)));
    placed(move || rect)
        .label("打码区域")
        .child(image(patch).size_full().object_fit(ResizeMode::Stretch))
}

/// The outline of the area being dragged out to cover.
fn mosaic_draft(overlay: Signal<OverlayState>) -> impl IntoElement {
    let rect = move || overlay.with(|o| o.mosaic_draft().unwrap_or_default());
    placed(rect)
        .border(px(1.0))
        .border_color(move || ui_tokens().capture_accent)
}

/// The four dimmed areas around `active`, or the whole display dimmed without one.
fn dims(active: Memo<Option<Rect2f>>, bounds: Rect2f) -> [View; 4] {
    let area = move |side: usize| {
        let hole = active.get().unwrap_or_default();
        let (l, t, r, b) = (hole.left(), hole.top(), hole.right(), hole.bottom());
        match side {
            0 => Rect2f::new(0.0, 0.0, bounds.width, t),
            1 => Rect2f::new(0.0, b, bounds.width, bounds.height - b),
            2 => Rect2f::new(0.0, t, l, b - t),
            _ => Rect2f::new(r, t, bounds.width - r, b - t),
        }
    };
    std::array::from_fn(|side| placed(move || area(side)).bg(move || ui_tokens().capture_dim))
}

/// The outline and handles of the active rectangle.
fn selection_frame(
    overlay: Signal<OverlayState>,
    active: Memo<Option<Rect2f>>,
) -> impl IntoElement {
    let rect = move || active.get().unwrap_or_default();
    let has_handles = computed(move || {
        let r = rect();
        !overlay.with(OverlayState::is_hovering)
            && r.width >= MIN_SIDE_WITH_HANDLES
            && r.height >= MIN_SIDE_WITH_HANDLES
    });
    let outline = |outset: f32, width: f32| view().absolute().inset(px(-outset)).border(px(width));

    placed(rect)
        // The outline straddles the edge, so it also shows on a full-screen selection; a
        // dark hairline sets it off bright pictures.
        .child(outline(2.0, 1.0).border_color(move || ui_tokens().capture_contrast))
        .child(outline(1.0, 2.0).border_color(move || ui_tokens().capture_accent))
        .child(when(move || has_handles.get(), handles))
}

/// The size of the active rectangle and what was detected, beside its top left corner.
fn size_badge(
    overlay: Signal<OverlayState>,
    active: Memo<Option<Rect2f>>,
    bounds: Rect2f,
) -> impl IntoElement {
    let badge_size = signal(BADGE_SIZE);
    let corner = computed(move || {
        place_size_badge(active.get().unwrap_or_default(), badge_size.get(), bounds)
    });
    view()
        .absolute()
        .left(move || px(corner.get().x as f32))
        .top(move || px(corner.get().y as f32))
        .pointer_events(PointerEvents::None)
        .px(px(8.0))
        .py(px(4.0))
        .rounded(move || ui_tokens().radius_hud)
        .bg(move || ui_tokens().hud)
        .border_1()
        .border_color(move || ui_tokens().hud_border)
        .on_layout(move |b: &Bounds<Points>| badge_size.set(laid_out(b)))
        .child(
            text(move || overlay.with(OverlayState::size_label).unwrap_or_default())
                .text_size(TextSize::SMALL)
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .text_color(move || ui_tokens().hud_foreground),
        )
}

/// Dots on the corners and the middles of the edges of the view around them.
fn handles() -> impl IntoElement {
    let dot = |x: f32, y: f32| {
        view()
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .ml(px(-HANDLE / 2.0))
            .mt(px(-HANDLE / 2.0))
            .size(px(HANDLE))
            .rounded_full()
            .bg(move || ui_tokens().capture_handle)
            .border(px(1.5))
            .border_color(move || ui_tokens().capture_accent)
    };
    view()
        .absolute()
        .inset_0()
        .child(dot(0.0, 0.0))
        .child(dot(0.5, 0.0))
        .child(dot(1.0, 0.0))
        .child(dot(1.0, 0.5))
        .child(dot(1.0, 1.0))
        .child(dot(0.5, 1.0))
        .child(dot(0.0, 1.0))
        .child(dot(0.0, 0.5))
}

/// The pixels around the pointer, enlarged, with the middle one's color and place.
///
/// They are the frozen picture again, so large that a pixel is a cell and moved so that the
/// pointer's is in the middle. A move of the pointer moves layers and draws nothing.
fn magnifier(
    overlay: Signal<OverlayState>,
    format: Signal<ColorFormat>,
    display: &Arc<CapturedDisplay>,
    picture: ImageSrc,
    bounds: Rect2f,
) -> impl IntoElement + use<> {
    let size = Size2f::new(
        f64::from(MAGNIFIER_WIDTH),
        f64::from(MAGNIFIER_GRID_HEIGHT + MAGNIFIER_FOOTER),
    );
    let cursor = computed(move || overlay.with(|o| o.selection.cursor));
    let corner = computed(move || place_magnifier(cursor.get(), size, bounds));
    let pixel = {
        let display = Arc::clone(display);
        computed(move || display.info.local_point_to_pixel(cursor.get()))
    };
    let color = {
        let display = Arc::clone(display);
        computed(move || {
            let (x, y) = pixel.get();
            sample_pixel(&display.image.as_buffer(), x, y).unwrap_or_default()
        })
    };
    // Cells from the picture's edge to the magnifier's.
    let offset = |middle: usize, at: u32| px((middle as f32 - at as f32) * MAGNIFIER_CELL);
    let enlarged = |pixels: u32| px(pixels as f32 * MAGNIFIER_CELL);
    let cells = view()
        .relative()
        .w_full()
        .h(px(MAGNIFIER_GRID_HEIGHT))
        .overflow_hidden()
        .bg(move || ui_tokens().magnifier_void)
        .child(
            view()
                .absolute()
                .left(px(0.0))
                .top(px(0.0))
                .translate_x(move || offset(MAGNIFIER_COLS / 2, pixel.get().0))
                .translate_y(move || offset(MAGNIFIER_ROWS / 2, pixel.get().1))
                .w(enlarged(display.image.width()))
                .h(enlarged(display.image.height()))
                .child(
                    image(picture)
                        .size_full()
                        .object_fit(ResizeMode::Stretch)
                        .image_rendering(ImageRendering::Pixelated),
                ),
        )
        .child(canvas(magnifier_lines).absolute().inset_0());

    view()
        .absolute()
        .left(move || px(corner.get().x as f32))
        .top(move || px(corner.get().y as f32))
        .w(px(MAGNIFIER_WIDTH))
        .h(px(MAGNIFIER_GRID_HEIGHT + MAGNIFIER_FOOTER))
        .pointer_events(PointerEvents::None)
        .rounded(move || ui_tokens().radius_popup)
        .overflow_hidden()
        .bg(move || ui_tokens().hud)
        .child(cells)
        .child(
            view()
                .flex_1()
                .px(px(8.0))
                .justify_center()
                .gap(px(2.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            view()
                                .size(px(11.0))
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(move || ui_tokens().hud_border)
                                .bg(move || pixel_color(color.get())),
                        )
                        .child(
                            text(move || color.get().format(format.get()))
                                .text_size(TextSize::SMALL)
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || ui_tokens().hud_foreground),
                        ),
                )
                .child(
                    text(move || {
                        let (x, y) = pixel.get();
                        format!("{x}, {y}")
                    })
                    .text_size(TextSize::SMALL)
                    .tabular_nums()
                    .text_color(move || ui_tokens().hud_muted_foreground),
                ),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(move || ui_tokens().radius_popup)
                .border_1()
                .border_color(move || ui_tokens().hud_border),
        )
}

/// The lines between the cells and around the middle one, which never change.
fn magnifier_lines() -> Painter {
    let tokens = ui_tokens();
    // These tokens are the same in both appearances.
    let at = |cell: usize| cell as f32 * MAGNIFIER_CELL;
    let mut p = Painter::new().fill_style(tokens.magnifier_grid.dark);
    for col in 1..MAGNIFIER_COLS {
        p = p.fill_rect(at(col) - 0.25, 0.0, 0.5, MAGNIFIER_GRID_HEIGHT);
    }
    for row in 1..MAGNIFIER_ROWS {
        p = p.fill_rect(0.0, at(row) - 0.25, MAGNIFIER_WIDTH, 0.5);
    }
    // Light around dark, so the middle cell shows on any color.
    let middle = |outset: f32| {
        bounds(
            point(
                px(at(MAGNIFIER_COLS / 2) - outset),
                px(at(MAGNIFIER_ROWS / 2) - outset),
            ),
            size(
                px(MAGNIFIER_CELL + 2.0 * outset),
                px(MAGNIFIER_CELL + 2.0 * outset),
            ),
        )
    };
    p.line_width(1.0)
        .stroke_style(tokens.magnifier_void.dark)
        .stroke_rect(middle(0.5))
        .stroke_style(tokens.capture_handle.dark)
        .stroke_rect(middle(1.5))
}

/// The toolbar beside the settled selection, never over its edge.
fn toolbar(
    store: AppStore,
    overlay: Signal<OverlayState>,
    active: Memo<Option<Rect2f>>,
    bounds: Rect2f,
    run: impl Fn(CaptureAction) + Clone + 'static,
) -> impl IntoElement {
    let toolbar_size = signal(TOOLBAR_SIZE);
    let corner = computed(move || {
        place_toolbar(active.get().unwrap_or_default(), toolbar_size.get(), bounds)
    });
    let rise = Motion::rise();
    let action = |action| {
        let run = run.clone();
        move || run(action)
    };
    floating_toolbar()
        .absolute()
        .left(move || px(corner.get().x as f32))
        .top(move || px(corner.get().y as f32))
        .on_layout(move |b: &Bounds<Points>| toolbar_size.set(laid_out(b)))
        .bind_motion(&rise)
        .child(toolbar_toggle(
            IconName::Mosaic,
            "打码",
            "M",
            move || overlay.with(OverlayState::mosaic_tool),
            move |_| overlay.update(OverlayState::toggle_mosaic_tool),
        ))
        .child(toolbar_button(
            IconName::Pin,
            "贴图",
            "T",
            false,
            action(CaptureAction::Pin),
        ))
        .child(toolbar_button(
            IconName::Save,
            "保存",
            "⌘S",
            false,
            action(CaptureAction::Save),
        ))
        .child(toolbar_button(
            IconName::Copy,
            "复制",
            "↵",
            true,
            action(CaptureAction::Copy),
        ))
        .child(icon_button(
            IconName::Close,
            "取消",
            ButtonVariant::Ghost,
            move || store.cancel_capture(),
        ))
}

/// A view that takes no pointer, over `rect`.
fn placed(rect: impl Fn() -> Rect2f + Copy + 'static) -> View {
    view()
        .absolute()
        .pointer_events(PointerEvents::None)
        .left(move || px(rect().x as f32))
        .top(move || px(rect().y as f32))
        .w(move || px(rect().width as f32))
        .h(move || px(rect().height as f32))
}

fn laid_out(b: &Bounds<Points>) -> Size2f {
    Size2f::new(f64::from(b.size.width.0), f64::from(b.size.height.0))
}

fn at(p: Point<Points>) -> Point2f {
    Point2f::new(f64::from(p.x.0), f64::from(p.y.0))
}

/// A captured pixel's color, which is data and not a theme color.
fn pixel_color(c: RgbColor) -> Hsla {
    rgb(u32::from_be_bytes([0, c.r, c.g, c.b])).into()
}
