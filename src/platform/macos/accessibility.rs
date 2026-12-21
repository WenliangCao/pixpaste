//! Zero-idle-CPU background Accessibility UI element probe (`AXUIElement`).
//!
//! Only active during an open capture session. Coalesces rapid cursor moves so
//! slow target applications (browsers, Electron apps, IDEs) NEVER stall 120Hz
//! mouse tracking on the main UI thread.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use objc2_core_foundation::{CFRetained, CFString, CGPoint, CGSize};
use pixpaste_core::geometry::{Point2f, Rect2f};

type AXUIElementRef = *mut c_void;
type AXValueRef = *const c_void;
type AXError = i32;

const K_AX_ERROR_SUCCESS: AXError = 0;
const K_AX_VALUE_CGPOINT_TYPE: u32 = 1;
const K_AX_VALUE_CGSIZE_TYPE: u32 = 2;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCopyElementAtPosition(
        application: AXUIElementRef,
        x: f32,
        y: f32,
        element: *mut AXUIElementRef,
    ) -> AXError;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: *const CFString,
        value: *mut *const c_void,
    ) -> AXError;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> AXError;
    fn AXValueGetValue(value: AXValueRef, the_type: u32, value_ptr: *mut c_void) -> bool;
}

/// Coalesced background Accessibility worker scoped to a single capture session.
pub struct AxProbeWorker {
    request: Arc<(Mutex<Option<Point2f>>, Condvar)>,
    latest_result: Arc<Mutex<(Point2f, Vec<(Rect2f, Option<String>)>)>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AxProbeWorker {
    /// Start the background worker if Accessibility permission is granted.
    /// Calls `on_update` whenever a fresh element hierarchy arrives.
    pub fn start(on_update: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        if !unsafe { AXIsProcessTrusted() } {
            return None;
        }

        let request = Arc::new((Mutex::new(None::<Point2f>), Condvar::new()));
        let latest_result = Arc::new(Mutex::new((Point2f::default(), Vec::new())));
        let stop = Arc::new(AtomicBool::new(false));

        let req_bg = Arc::clone(&request);
        let res_bg = Arc::clone(&latest_result);
        let stop_bg = Arc::clone(&stop);

        let handle = thread::Builder::new()
            .name("pixpaste-ax-probe".into())
            .spawn(move || {
                let system_wide = unsafe { AXUIElementCreateSystemWide() };
                if system_wide.is_null() {
                    return;
                }
                // Tight 80ms IPC timeout so unresponsive apps never stall the worker.
                unsafe {
                    AXUIElementSetMessagingTimeout(system_wide, 0.08);
                }

                let attr_pos = CFString::from_static_str("AXPosition");
                let attr_size = CFString::from_static_str("AXSize");
                let attr_parent = CFString::from_static_str("AXParent");
                let attr_role = CFString::from_static_str("AXRole");

                let mut last_queried: Option<Point2f> = None;

                while !stop_bg.load(Ordering::Relaxed) {
                    let point = {
                        let (lock, cv) = &*req_bg;
                        let mut guard = lock.lock().unwrap();
                        while guard.is_none() && !stop_bg.load(Ordering::Relaxed) {
                            guard = cv.wait(guard).unwrap();
                        }
                        if stop_bg.load(Ordering::Relaxed) {
                            break;
                        }
                        guard.take()
                    };

                    let Some(pt) = point else { continue };
                    if last_queried.is_some_and(|p| p.distance_sq(pt) < 4.0) {
                        continue;
                    }
                    last_queried = Some(pt);

                    let chain = unsafe {
                        query_element_chain(
                            system_wide,
                            pt,
                            &attr_pos,
                            &attr_size,
                            &attr_parent,
                            &attr_role,
                        )
                    };

                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }

                    {
                        let mut out = res_bg.lock().unwrap();
                        *out = (pt, chain);
                    }
                    on_update();
                }

                unsafe {
                    CFRelease(system_wide.cast());
                }
            })
            .ok()?;

        Some(Self {
            request,
            latest_result,
            stop,
            handle: Some(handle),
        })
    }

    /// Submit the newest cursor position in global top-left logical points (non-blocking, coalesced).
    pub fn request_at(&self, global_pos: Point2f) {
        let (lock, cv) = &*self.request;
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(global_pos);
            cv.notify_one();
        }
    }

    /// Read the most recent element hierarchy if it is spatially close to `global_pos`.
    pub fn cached_near(&self, global_pos: Point2f) -> Vec<(Rect2f, Option<String>)> {
        let Ok(guard) = self.latest_result.lock() else {
            return Vec::new();
        };
        let (origin, ref rects) = *guard;
        // Return cached hierarchy when cursor is still inside any cached rect or within 24pt.
        if origin.distance_sq(global_pos) <= 24.0 * 24.0
            || rects.iter().any(|(r, _)| r.contains(global_pos))
        {
            rects.clone()
        } else {
            Vec::new()
        }
    }
}

impl Drop for AxProbeWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let (lock, cv) = &*self.request;
        if let Ok(mut guard) = lock.lock() {
            *guard = None;
            cv.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

unsafe fn query_element_chain(
    system_wide: AXUIElementRef,
    pt: Point2f,
    attr_pos: &CFString,
    attr_size: &CFString,
    attr_parent: &CFString,
    attr_role: &CFString,
) -> Vec<(Rect2f, Option<String>)> {
    let mut elem: AXUIElementRef = std::ptr::null_mut();
    let err = unsafe {
        AXUIElementCopyElementAtPosition(system_wide, pt.x as f32, pt.y as f32, &mut elem)
    };
    if err != K_AX_ERROR_SUCCESS || elem.is_null() {
        return Vec::new();
    }

    let mut chain = Vec::with_capacity(6);
    let mut current = elem;

    for _depth in 0..8 {
        if let Some(rect) = unsafe { read_element_rect(current, attr_pos, attr_size) }
            && rect.width >= 8.0
            && rect.height >= 8.0
            && rect.contains(pt)
        {
            let role = unsafe { read_element_role(current, attr_role) };
            chain.push((rect, role));
        }

        // Walk up to AXParent.
        let mut parent_val: *const c_void = std::ptr::null();
        let perr = unsafe {
            AXUIElementCopyAttributeValue(current, std::ptr::from_ref(attr_parent), &mut parent_val)
        };
        unsafe { CFRelease(current.cast()) };
        if perr != K_AX_ERROR_SUCCESS || parent_val.is_null() {
            break;
        }
        current = parent_val.cast_mut();
    }

    chain
}

unsafe fn read_element_rect(
    element: AXUIElementRef,
    attr_pos: &CFString,
    attr_size: &CFString,
) -> Option<Rect2f> {
    let mut pos_val: *const c_void = std::ptr::null();
    let mut size_val: *const c_void = std::ptr::null();

    let e1 = unsafe {
        AXUIElementCopyAttributeValue(element, std::ptr::from_ref(attr_pos), &mut pos_val)
    };
    if e1 != K_AX_ERROR_SUCCESS || pos_val.is_null() {
        return None;
    }
    let e2 = unsafe {
        AXUIElementCopyAttributeValue(element, std::ptr::from_ref(attr_size), &mut size_val)
    };
    if e2 != K_AX_ERROR_SUCCESS || size_val.is_null() {
        unsafe { CFRelease(pos_val) };
        return None;
    }

    let mut cg_pt = CGPoint::ZERO;
    let mut cg_sz = CGSize::ZERO;
    let ok1 = unsafe {
        AXValueGetValue(
            pos_val,
            K_AX_VALUE_CGPOINT_TYPE,
            std::ptr::from_mut(&mut cg_pt).cast(),
        )
    };
    let ok2 = unsafe {
        AXValueGetValue(
            size_val,
            K_AX_VALUE_CGSIZE_TYPE,
            std::ptr::from_mut(&mut cg_sz).cast(),
        )
    };
    unsafe {
        CFRelease(pos_val);
        CFRelease(size_val);
    }

    if ok1 && ok2 {
        Some(Rect2f::new(cg_pt.x, cg_pt.y, cg_sz.width, cg_sz.height))
    } else {
        None
    }
}

unsafe fn read_element_role(element: AXUIElementRef, attr_role: &CFString) -> Option<String> {
    let mut role_val: *const c_void = std::ptr::null();
    let err = unsafe {
        AXUIElementCopyAttributeValue(element, std::ptr::from_ref(attr_role), &mut role_val)
    };
    if err != K_AX_ERROR_SUCCESS || role_val.is_null() {
        return None;
    }
    let retained: Option<CFRetained<CFString>> = unsafe {
        CFRetained::from_raw(std::ptr::NonNull::new(
            role_val.cast_mut().cast::<CFString>(),
        )?)
    }
    .into();
    retained.map(|s| {
        let raw = s.to_string();
        raw.strip_prefix("AX").unwrap_or(&raw).to_owned()
    })
}
