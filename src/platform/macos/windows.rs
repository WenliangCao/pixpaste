//! On-screen window enumeration, front to back, through safe wrappers.
//!
//! ScreenCaptureKit describes every window in one call but lists them in no particular
//! order, so the stacking order comes from the window server's own list (`xcap`).

use std::collections::HashMap;

use pixpaste_core::detect::WindowCandidate;
use pixpaste_core::geometry::Rect2f;
use screencapturekit::cg::CGRect;
use screencapturekit::shareable_content::ContentSnapshot;

/// Window ids from the frontmost to the backmost.
pub fn stacking_order() -> Vec<u32> {
    match xcap::Window::all() {
        Ok(windows) => windows.iter().filter_map(|w| w.id().ok()).collect(),
        Err(e) => {
            log::warn!("Window stacking order unavailable: {e}");
            Vec::new()
        }
    }
}

/// The windows of `snapshot` worth selecting, sorted by `order`. A window `order` does not
/// name (it closed or opened between the two queries) is left out.
pub fn candidates(snapshot: &ContentSnapshot, order: &[u32], own_pid: i32) -> Vec<WindowCandidate> {
    let by_id: HashMap<u32, _> = snapshot.windows.iter().map(|w| (w.window_id, w)).collect();
    // The Dock and similar helpers keep a clear window over a whole display, above every
    // normal window. Selecting it would hide what is really under the pointer.
    let is_screen_layer = |layer: i32, frame: CGRect| {
        layer > 0 && snapshot.displays.iter().any(|d| covers(frame, d.frame))
    };

    order
        .iter()
        .filter_map(|id| by_id.get(id))
        .filter_map(|w| {
            let owner = w
                .owning_app_index
                .and_then(|i| snapshot.applications.get(i))?;
            // Skip desktop wallpaper (< 0) and screen-saver / cursor overlays (>= 1000).
            if owner.process_id == own_pid || !(0..1000).contains(&w.window_layer) {
                return None;
            }
            if is_screen_layer(w.window_layer, w.frame) {
                return None;
            }
            let bounds = Rect2f::new(
                w.frame.origin.x,
                w.frame.origin.y,
                w.frame.size.width,
                w.frame.size.height,
            );
            // System surfaces such as menu bar backdrops belong to the window server.
            if bounds.width < 12.0
                || bounds.height < 12.0
                || owner.application_name == "Window Server"
            {
                return None;
            }
            Some(WindowCandidate {
                id: w.window_id,
                owner_pid: owner.process_id,
                owner_name: owner.application_name.clone(),
                title: w.title.clone().unwrap_or_default(),
                bounds,
                layer: w.window_layer,
                alpha: 1.0,
            })
        })
        .collect()
}

/// Whether `outer` contains all of `inner`.
fn covers(outer: CGRect, inner: CGRect) -> bool {
    outer.origin.x <= inner.origin.x
        && outer.origin.y <= inner.origin.y
        && outer.origin.x + outer.size.width >= inner.origin.x + inner.size.width
        && outer.origin.y + outer.size.height >= inner.origin.y + inner.size.height
}

#[cfg(test)]
mod tests {
    use super::*;
    use screencapturekit::shareable_content::{
        ApplicationSnapshot, DisplaySnapshot, WindowSnapshot,
    };

    fn window(id: u32, layer: i32, app: usize, side: f64) -> WindowSnapshot {
        WindowSnapshot {
            window_id: id,
            window_layer: layer,
            is_on_screen: true,
            is_active: false,
            frame: CGRect::new(10.0, 20.0, side, side),
            title: None,
            owning_app_index: Some(app),
        }
    }

    fn app(pid: i32, name: &str) -> ApplicationSnapshot {
        ApplicationSnapshot {
            process_id: pid,
            bundle_identifier: String::new(),
            application_name: name.to_owned(),
        }
    }

    #[test]
    fn follows_stacking_order_and_drops_unselectable_windows() {
        let snapshot = ContentSnapshot {
            applications: vec![
                app(7, "Notes"),
                app(42, "Pixpaste"),
                app(1, "Window Server"),
            ],
            windows: vec![
                window(1, 0, 0, 300.0),
                window(2, 0, 0, 300.0),
                window(3, 0, 1, 300.0),    // own process
                window(4, 2000, 0, 300.0), // cursor overlay
                window(5, 0, 0, 4.0),      // too small
                window(6, 24, 2, 300.0),   // window server
                window(7, 0, 0, 300.0),    // not in the stacking order
            ],
            ..Default::default()
        };
        let ids: Vec<u32> = candidates(&snapshot, &[6, 4, 3, 2, 5, 1], 42)
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, [2, 1]);
    }

    #[test]
    fn a_clear_window_over_the_whole_display_does_not_hide_the_others() {
        let display = CGRect::new(0.0, 0.0, 1470.0, 956.0);
        let full = |id, layer| WindowSnapshot {
            frame: display,
            ..window(id, layer, 0, 0.0)
        };
        let snapshot = ContentSnapshot {
            displays: vec![DisplaySnapshot {
                display_id: 1,
                width: 1470,
                height: 956,
                frame: display,
            }],
            applications: vec![app(7, "Dock")],
            windows: vec![
                full(1, 20),            // the Dock's
                window(2, 3, 0, 300.0), // a floating panel stays selectable
                full(3, 0),             // a full-screen app too
            ],
            ..Default::default()
        };
        let ids: Vec<u32> = candidates(&snapshot, &[1, 2, 3], 42)
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, [2, 3]);
    }
}
