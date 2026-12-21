//! Zero-idle-CPU background Accessibility UI element probe (`AXUIElement`).
//!
//! Only active during an open capture session. Coalesces rapid cursor moves so
//! slow target applications (browsers, Electron apps, IDEs) NEVER stall 120Hz
//! mouse tracking on the main UI thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use axuielement::ax_attribute::{
    AX_PARENT_ATTRIBUTE, AX_POSITION_ATTRIBUTE, AX_ROLE_ATTRIBUTE, AX_SIZE_ATTRIBUTE,
};
use axuielement::{AXUIElement, is_process_trusted};
use pixpaste_core::geometry::{Point2f, Rect2f};

/// Element rectangles under one point, innermost first, each with its role.
pub type ElementChain = Vec<(Rect2f, Option<String>)>;

/// Coalesced background Accessibility worker scoped to a single capture session.
pub struct AxProbeWorker {
    request: Arc<(Mutex<Option<Point2f>>, Condvar)>,
    latest_result: Arc<Mutex<(Point2f, ElementChain)>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AxProbeWorker {
    /// Start the background worker if Accessibility permission is granted.
    /// Calls `on_update` whenever a fresh element hierarchy arrives.
    pub fn start(on_update: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        if !is_process_trusted() {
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
                let Some(system_wide) = AXUIElement::system_wide() else {
                    return;
                };
                // Tight 80ms IPC timeout so unresponsive apps never stall the worker.
                if let Err(e) = system_wide.set_timeout(0.08) {
                    log::warn!("Accessibility timeout could not be set: {e}");
                }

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

                    let chain = query_element_chain(&system_wide, pt);

                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }

                    {
                        let mut out = res_bg.lock().unwrap();
                        *out = (pt, chain);
                    }
                    on_update();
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
    pub fn cached_near(&self, global_pos: Point2f) -> ElementChain {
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

fn query_element_chain(system_wide: &AXUIElement, pt: Point2f) -> ElementChain {
    let mut current = system_wide
        .element_at_position(pt.x as f32, pt.y as f32)
        .ok()
        .flatten();
    let mut chain = Vec::with_capacity(6);

    for _depth in 0..8 {
        let Some(element) = current else { break };
        if let Some(rect) = read_element_rect(&element)
            && rect.width >= 8.0
            && rect.height >= 8.0
            && rect.contains(pt)
        {
            chain.push((rect, read_element_role(&element)));
        }
        current = element
            .element_attribute(AX_PARENT_ATTRIBUTE)
            .ok()
            .flatten();
    }

    chain
}

fn read_element_rect(element: &AXUIElement) -> Option<Rect2f> {
    let pos = element.point_attribute(AX_POSITION_ATTRIBUTE).ok()??;
    let size = element.size_attribute(AX_SIZE_ATTRIBUTE).ok()??;
    Some(Rect2f::new(pos.x, pos.y, size.width, size.height))
}

fn read_element_role(element: &AXUIElement) -> Option<String> {
    let raw = element.string_attribute(AX_ROLE_ATTRIBUTE).ok()??;
    Some(raw.strip_prefix("AX").unwrap_or(&raw).to_owned())
}
