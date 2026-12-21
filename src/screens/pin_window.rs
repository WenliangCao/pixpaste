//! Floating always-on-top Pinned Screenshot window (`WindowKind::Panel`).

use nsh_core::prelude::*;
use serde_json::json;

use crate::state::AppStore;

/// Content of an independent floating pinned screenshot window.
pub fn pin_window_view(store: AppStore, pin_id: u64) -> impl IntoElement {
    view().flex_1().size_full().child(
        native("pixpaste.pin_surface")
            .size_full()
            .prop("pinId", json!(pin_id))
            .prop("doubleClickClose", move || {
                json!(store.config.with(|c| c.pin_double_click_close))
            })
            .prop("scrollZoom", move || {
                json!(store.config.with(|c| c.pin_scroll_zoom))
            })
            .on_native_event(move |e: &NativeEvent| {
                if &*e.name != "pinAction" {
                    return;
                }
                match e.data["action"].as_str().unwrap_or("") {
                    "close" => store.close_pin(pin_id),
                    "closeAll" => store.close_all_pins(),
                    "copy" => store.copy_pin(pin_id),
                    "save" => store.save_pin(pin_id),
                    _ => {}
                }
            }),
    )
}
