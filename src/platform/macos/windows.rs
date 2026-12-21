//! Fast on-screen window enumeration via `CGWindowListCopyWindowInfo` (< 1 ms).

use std::ffi::c_void;

use objc2_core_foundation::{
    CFArray, CFDictionary, CFNumber, CFNumberType, CFRetained, CFString, CGRect,
};
use objc2_core_graphics::{
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowAlpha,
    kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowNumber, kCGWindowOwnerName,
    kCGWindowOwnerPID,
};
use pixpaste_core::detect::WindowCandidate;
use pixpaste_core::geometry::Rect2f;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGRectMakeWithDictionaryRepresentation(dict: *const CFDictionary, rect: *mut CGRect)
    -> bool;
}

/// Snapshot all visible on-screen windows front-to-back in global top-left logical coordinates,
/// excluding Pixpaste's own process and non-visible helper windows.
pub fn enumerate_visible_windows() -> Vec<WindowCandidate> {
    let my_pid = std::process::id() as i32;
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list): Option<CFRetained<CFArray>> =
        CGWindowListCopyWindowInfo(options, kCGNullWindowID)
    else {
        return Vec::new();
    };

    let count = list.count();
    let mut windows = Vec::with_capacity(count as usize);

    for i in 0..count {
        let ptr = unsafe { list.value_at_index(i) };
        if ptr.is_null() {
            continue;
        }
        let dict: &CFDictionary = unsafe { &*ptr.cast::<CFDictionary>() };

        let owner_pid = get_i32(dict, unsafe { kCGWindowOwnerPID }).unwrap_or(0);
        if owner_pid == my_pid {
            continue;
        }

        let layer = get_i32(dict, unsafe { kCGWindowLayer }).unwrap_or(0);
        // Skip desktop wallpaper (< 0) and screen-saver / cursor overlays (>= 1000).
        if !(0..1000).contains(&layer) {
            continue;
        }

        let alpha = get_f64(dict, unsafe { kCGWindowAlpha }).unwrap_or(1.0);
        if alpha <= 0.05 {
            continue;
        }

        let Some(bounds) = get_rect(dict, unsafe { kCGWindowBounds }) else {
            continue;
        };
        if bounds.width < 12.0 || bounds.height < 12.0 {
            continue;
        }

        let owner_name = get_string(dict, unsafe { kCGWindowOwnerName }).unwrap_or_default();
        // Exclude system Window Server helper surfaces like Menu Bar backdrops if zero-title & huge.
        if owner_name == "Window Server" {
            continue;
        }
        let title = get_string(dict, unsafe { kCGWindowName }).unwrap_or_default();
        let id = get_i32(dict, unsafe { kCGWindowNumber }).unwrap_or(0) as u32;

        windows.push(WindowCandidate {
            id,
            owner_pid,
            owner_name,
            title,
            bounds,
            layer,
            alpha,
        });
    }

    windows
}

fn get_value(dict: &CFDictionary, key: &CFString) -> Option<*const c_void> {
    let v = unsafe { dict.value(std::ptr::from_ref(key).cast::<c_void>()) };
    if v.is_null() { None } else { Some(v) }
}

fn get_i32(dict: &CFDictionary, key: &CFString) -> Option<i32> {
    let ptr = get_value(dict, key)?;
    let num: &CFNumber = unsafe { &*ptr.cast::<CFNumber>() };
    let mut out = 0i32;
    let ok = unsafe {
        num.value(
            CFNumberType::SInt32Type,
            std::ptr::from_mut(&mut out).cast(),
        )
    };
    ok.then_some(out)
}

fn get_f64(dict: &CFDictionary, key: &CFString) -> Option<f64> {
    let ptr = get_value(dict, key)?;
    let num: &CFNumber = unsafe { &*ptr.cast::<CFNumber>() };
    let mut out = 0.0f64;
    let ok = unsafe {
        num.value(
            CFNumberType::Float64Type,
            std::ptr::from_mut(&mut out).cast(),
        )
    };
    ok.then_some(out)
}

fn get_string(dict: &CFDictionary, key: &CFString) -> Option<String> {
    let ptr = get_value(dict, key)?;
    let cf_str: &CFString = unsafe { &*ptr.cast::<CFString>() };
    Some(cf_str.to_string())
}

fn get_rect(dict: &CFDictionary, key: &CFString) -> Option<Rect2f> {
    let ptr = get_value(dict, key)?;
    let mut rect = CGRect::ZERO;
    let ok =
        unsafe { CGRectMakeWithDictionaryRepresentation(ptr.cast::<CFDictionary>(), &mut rect) };
    if ok {
        Some(Rect2f::new(
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ))
    } else {
        None
    }
}
