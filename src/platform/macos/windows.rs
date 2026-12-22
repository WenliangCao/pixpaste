//! On-screen window enumeration, front to back, through safe CoreGraphics / Foundation wrappers.
//!
//! Calls `CGWindowListCopyWindowInfo` directly in one atomic snapshot (0.3–0.5 ms warm) so
//! stacking order, bounds, layer, and real `kCGWindowAlpha` are always consistent without
//! waiting on `SCShareableContent` or `xcap`.

use objc2::runtime::AnyObject;
use objc2_core_foundation::CFType;
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, ns_string};
use pixpaste_core::detect::WindowCandidate;
use pixpaste_core::geometry::Rect2f;

/// Raw metadata read from one `CGWindowListCopyWindowInfo` dictionary.
#[derive(Debug, Clone)]
pub struct RawWindow {
    pub id: u32,
    pub owner_pid: i32,
    pub owner_name: String,
    pub title: String,
    pub bounds: Rect2f,
    pub layer: i32,
    pub alpha: f64,
    pub sharing_state: i32,
}

/// Enumerate visible windows of other apps, front to back, in global points.
///
/// `display_bounds` are used to drop system screen-covering layers (such as the Dock's
/// layer-20 full-display window whose `kCGWindowAlpha` is still `1.0`).
pub fn list_windows(display_bounds: &[Rect2f]) -> Result<Vec<WindowCandidate>, String> {
    let raw = query_window_server()?;
    Ok(filter_candidates(
        &raw,
        display_bounds,
        std::process::id() as i32,
    ))
}

/// Whether window `id` is still on the screen.
pub fn is_on_screen(id: u32) -> Result<bool, String> {
    Ok(query_window_server()?.iter().any(|w| w.id == id))
}

/// Warms CoreGraphics' window-list IPC path in the background so the first capture does not
/// pay the ~60 ms per-process first-call cost.
pub fn warm_window_list() {
    let _ = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    );
}

fn query_window_server() -> Result<Vec<RawWindow>, String> {
    let cf_array = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )
    .ok_or_else(|| "CGWindowListCopyWindowInfo returned null".to_owned())?;

    // CFArray is toll-free bridged to NSArray; AnyObject::downcast_ref verifies the runtime class.
    let cf_type: &CFType = cf_array.as_ref();
    let obj: &AnyObject = cf_type.as_ref();
    let ns_array = obj
        .downcast_ref::<NSArray>()
        .ok_or_else(|| "window list is not an NSArray".to_owned())?;

    let mut out = Vec::with_capacity(ns_array.len());
    for entry in ns_array.iter() {
        let Some(dict) = entry.downcast_ref::<NSDictionary>() else {
            continue;
        };
        if let Some(raw) = parse_window_dict(dict) {
            out.push(raw);
        }
    }
    Ok(out)
}

fn parse_window_dict(dict: &NSDictionary<AnyObject, AnyObject>) -> Option<RawWindow> {
    let id = dict_number(dict, ns_string!("kCGWindowNumber"))?.unsignedIntValue();
    let owner_pid = dict_number(dict, ns_string!("kCGWindowOwnerPID"))?.intValue();
    let layer = dict_number(dict, ns_string!("kCGWindowLayer"))?.intValue();
    let alpha = dict_number(dict, ns_string!("kCGWindowAlpha")).map_or(1.0, |n| n.doubleValue());
    let sharing_state =
        dict_number(dict, ns_string!("kCGWindowSharingState")).map_or(1, |n| n.intValue());
    let owner_name = dict_string(dict, ns_string!("kCGWindowOwnerName")).unwrap_or_default();
    let title = dict_string(dict, ns_string!("kCGWindowName")).unwrap_or_default();

    let bounds_obj = dict.objectForKey(ns_string!("kCGWindowBounds"))?;
    let bounds_dict = bounds_obj.downcast_ref::<NSDictionary>()?;
    let x = dict_number(bounds_dict, ns_string!("X"))?.doubleValue();
    let y = dict_number(bounds_dict, ns_string!("Y"))?.doubleValue();
    let width = dict_number(bounds_dict, ns_string!("Width"))?.doubleValue();
    let height = dict_number(bounds_dict, ns_string!("Height"))?.doubleValue();

    Some(RawWindow {
        id,
        owner_pid,
        owner_name,
        title,
        bounds: Rect2f::new(x, y, width, height),
        layer,
        alpha,
        sharing_state,
    })
}

fn dict_number(
    dict: &NSDictionary<AnyObject, AnyObject>,
    key: &NSString,
) -> Option<objc2::rc::Retained<NSNumber>> {
    dict.objectForKey(key)?.downcast::<NSNumber>().ok()
}

fn dict_string(dict: &NSDictionary<AnyObject, AnyObject>, key: &NSString) -> Option<String> {
    let s = dict.objectForKey(key)?.downcast::<NSString>().ok()?;
    Some(s.to_string())
}

/// Filters `raw` (already front to back) to selectable application windows.
pub fn filter_candidates(
    raw: &[RawWindow],
    display_bounds: &[Rect2f],
    own_pid: i32,
) -> Vec<WindowCandidate> {
    // The Dock and similar helpers keep a clear window over a whole display, above every
    // normal window, with `kCGWindowAlpha == 1.0`. Selecting it would hide what is under
    // the pointer.
    let is_screen_layer =
        |layer: i32, bounds: Rect2f| layer > 0 && display_bounds.iter().any(|d| covers(bounds, *d));

    raw.iter()
        .filter_map(|w| {
            // Skip non-shareable windows, own process, desktop wallpaper (< 0), and
            // screen-saver / cursor overlays (>= 1000).
            if w.sharing_state == 0
                || w.owner_pid == own_pid
                || !(0..1000).contains(&w.layer)
                || w.alpha <= 0.05
            {
                return None;
            }
            if is_screen_layer(w.layer, w.bounds) {
                return None;
            }
            // System surfaces such as menu bar backdrops belong to the window server.
            if w.bounds.width < 12.0 || w.bounds.height < 12.0 || w.owner_name == "Window Server" {
                return None;
            }
            Some(WindowCandidate {
                id: w.id,
                owner_pid: w.owner_pid,
                owner_name: w.owner_name.clone(),
                title: w.title.clone(),
                bounds: w.bounds,
                layer: w.layer,
                alpha: w.alpha,
            })
        })
        .collect()
}

/// Whether `outer` contains all of `inner`.
fn covers(outer: Rect2f, inner: Rect2f) -> bool {
    outer.left() <= inner.left()
        && outer.top() <= inner.top()
        && outer.right() >= inner.right()
        && outer.bottom() >= inner.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(id: u32, layer: i32, pid: i32, owner: &str, side: f64) -> RawWindow {
        RawWindow {
            id,
            owner_pid: pid,
            owner_name: owner.to_owned(),
            title: String::new(),
            bounds: Rect2f::new(10.0, 20.0, side, side),
            layer,
            alpha: 1.0,
            sharing_state: 1,
        }
    }

    #[test]
    fn follows_stacking_order_and_drops_unselectable_windows() {
        let windows = vec![
            raw(6, 24, 1, "Window Server", 300.0), // window server
            raw(4, 2000, 7, "Notes", 300.0),       // cursor overlay
            raw(3, 0, 42, "Pixpaste", 300.0),      // own process
            RawWindow {
                alpha: 0.0,
                ..raw(8, 0, 7, "Helper", 300.0)
            }, // invisible alpha
            RawWindow {
                sharing_state: 0,
                ..raw(9, 0, 7, "Private", 300.0)
            }, // non-shareable
            raw(2, 0, 7, "Notes", 300.0),
            raw(5, 0, 7, "Notes", 4.0), // too small
            raw(1, 0, 7, "Notes", 300.0),
        ];
        let ids: Vec<u32> = filter_candidates(&windows, &[], 42)
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, [2, 1]);
    }

    #[test]
    fn a_clear_window_over_the_whole_display_does_not_hide_the_others() {
        let display = Rect2f::new(0.0, 0.0, 1470.0, 956.0);
        let full = |id, layer| RawWindow {
            bounds: display,
            ..raw(id, layer, 7, "Dock", 0.0)
        };
        let windows = vec![
            full(1, 20),                 // the Dock's (alpha == 1.0, layer 20)
            raw(2, 3, 7, "Dock", 300.0), // a floating panel stays selectable
            full(3, 0),                  // a full-screen app too
        ];
        let ids: Vec<u32> = filter_candidates(&windows, &[display], 42)
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, [2, 3]);
    }
}
