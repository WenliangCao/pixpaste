//! Full-screen per-display Capture Overlay hosting the zero-copy native
//! `pixpaste.capture_surface` view and the floating NSH Action Toolbar.

use nsh_core::prelude::*;
use pixpaste_core::geometry::{DisplayInfo, Rect2f, Size2f, place_toolbar};
use serde_json::json;

use crate::state::AppStore;
use crate::ui::{ButtonVariant, IconName, Motion, floating_toolbar, icon_button, toolbar_button};

/// Estimated logical size of the compact floating Action Toolbar (`Pin | Save | Copy | Close`).
const TOOLBAR_SIZE: Size2f = Size2f::new(268.0, 40.0);

#[derive(Clone, Copy, Default, PartialEq)]
struct SelectionOverlayInfo {
    rect: Option<Rect2f>,
    show_toolbar: bool,
}

/// Content of one per-display fullscreen capture overlay window.
pub fn capture_overlay_view(
    store: AppStore,
    session_id: u64,
    display_index: usize,
    display: DisplayInfo,
) -> impl IntoElement {
    let surface_ref = element_ref();
    let sel_info = signal(SelectionOverlayInfo::default());
    let local_bounds = display.local_bounds();

    let run_action = move |action: &'static str| {
        if let Some(rect) = sel_info.with_untracked(|s| s.rect) {
            store.finish_capture_action(session_id, display_index, rect, action);
        } else if action == "cancel" {
            store.cancel_capture();
        }
    };

    view()
        .relative()
        .flex_1()
        .size_full()
        // 1. Zero-copy native macOS capture & 120Hz selection / magnifier surface.
        .child(
            native("pixpaste.capture_surface")
                .element_ref(&surface_ref)
                .size_full()
                .prop("sessionId", json!(session_id))
                .prop("displayIndex", json!(display_index))
                .prop("showMagnifier", move || {
                    json!(store.config.with(|c| c.show_magnifier))
                })
                .prop("doubleClickToCopy", move || {
                    json!(store.config.with(|c| c.double_click_to_copy))
                })
                .prop("detectWindows", move || {
                    json!(store.config.with(|c| c.detect_windows))
                })
                .prop("detectAccessibility", move || {
                    json!(store.config.with(|c| c.detect_accessibility))
                })
                .prop("detectVisualRegions", move || {
                    json!(store.config.with(|c| c.detect_visual_regions))
                })
                .on_native_event(move |e: &NativeEvent| match &*e.name {
                    "selectionChanged" => {
                        let has = e.data["hasSelection"].as_bool().unwrap_or(false);
                        let show = e.data["showToolbar"].as_bool().unwrap_or(false);
                        let rect = if has {
                            Some(Rect2f::new(
                                e.data["x"].as_f64().unwrap_or(0.0),
                                e.data["y"].as_f64().unwrap_or(0.0),
                                e.data["width"].as_f64().unwrap_or(0.0),
                                e.data["height"].as_f64().unwrap_or(0.0),
                            ))
                        } else {
                            None
                        };
                        sel_info.set(SelectionOverlayInfo {
                            rect,
                            show_toolbar: show,
                        });
                    }
                    "captureAction" => {
                        let act = e.data["action"].as_str().unwrap_or("cancel");
                        if act == "cancel" {
                            store.cancel_capture();
                        } else if let (Some(x), Some(y), Some(w), Some(h)) = (
                            e.data["x"].as_f64(),
                            e.data["y"].as_f64(),
                            e.data["width"].as_f64(),
                            e.data["height"].as_f64(),
                        ) {
                            store.finish_capture_action(
                                session_id,
                                display_index,
                                Rect2f::new(x, y, w, h),
                                act,
                            );
                        }
                    }
                    "colorCopied" => {
                        if let Some(hex) = e.data["color"].as_str() {
                            drop(set_clipboard_text(hex));
                            store.set_status(format!("已复制色值 {hex}"));
                        }
                    }
                    "axUpdated" => {
                        surface_ref.command("refreshAx", json!(null));
                    }
                    _ => {}
                }),
        )
        // 2. Floating NSH Liquid Glass Action Toolbar anchored cleanly outside the selection.
        .child(when(
            move || sel_info.with(|s| s.show_toolbar && s.rect.is_some()),
            move || {
                let pos = computed(move || {
                    sel_info
                        .with(|s| s.rect)
                        .map(|r| place_toolbar(r, TOOLBAR_SIZE, local_bounds))
                        .unwrap_or_default()
                });
                floating_toolbar()
                    .absolute()
                    .left(move || px(pos.get().x as f32))
                    .top(move || px(pos.get().y as f32))
                    .transition_all()
                    .duration(Motion::BASE)
                    .child(toolbar_button(
                        IconName::Pin,
                        "贴图",
                        "T",
                        false,
                        move || run_action("pin"),
                    ))
                    .child(toolbar_button(
                        IconName::Save,
                        "保存",
                        "⌘S",
                        false,
                        move || run_action("save"),
                    ))
                    .child(toolbar_button(
                        IconName::Copy,
                        "复制",
                        "↵",
                        true,
                        move || run_action("copy"),
                    ))
                    .child(icon_button(
                        IconName::Close,
                        "取消截图",
                        ButtonVariant::Ghost,
                        move || store.cancel_capture(),
                    ))
            },
        ))
}
