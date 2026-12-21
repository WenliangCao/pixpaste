//! Zero-copy macOS capture overlay `NSView` (`pixpaste.capture_surface`).
//!
//! Architecture:
//! - Background `CALayer` binds the captured `CGImage` directly (`setContents:` + `contentsScale`)
//!   with zero pixel copying and zero PNG/base64 round-trips.
//! - `drawRect:` paints the even-odd dim mask, crisp selection border, 8 precision resize handles,
//!   smart-detection source/dimension badge, and Snipaste-style 13x9 nearest-neighbor pixel
//!   magnifier loupe at native Retina display refresh rate.
//! - Mouse, scroll, cursor, and keyboard events execute directly on the AppKit main thread for
//!   sub-millisecond latency, while `AxProbeWorker` queries Accessibility UI sub-elements off-thread.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nsh_core::JsonValue;
use nsh_platform_macos::objc2::rc::Retained;
use nsh_platform_macos::objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
};
use nsh_platform_macos::objc2_app_kit::{
    NSBezierPath, NSColor, NSCursor, NSEvent, NSEventModifierFlags, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSStringDrawing, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use nsh_platform_macos::objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use nsh_platform_macos::{ComponentContext, Components, NativeComponent};
use objc2_quartz_core::{CALayer, CATransaction};
use pixpaste_core::color::{ColorFormat, sample_magnifier_grid};
use pixpaste_core::detect::{
    CandidateSource, DetectionCandidate, DetectionConfig, DisplayDetector,
};
use pixpaste_core::geometry::{Point2f, Rect2f, Size2f, place_magnifier, place_size_badge};
use pixpaste_core::selection::{CursorHint, SelectionAction, SelectionMode, SelectionState};
use serde_json::json;

use super::accessibility::AxProbeWorker;
use super::{CapturedDisplay, clipboard, get_capture_session};

struct CaptureViewState {
    context: ComponentContext,
    session_id: u64,
    display_index: usize,
    display: Option<Arc<CapturedDisplay>>,
    detector: Option<DisplayDetector>,
    selection: SelectionState,
    candidates: Vec<DetectionCandidate>,
    candidate_index: usize,
    detection_config: DetectionConfig,
    show_magnifier: bool,
    double_click_to_copy: bool,
    color_format: ColorFormat,
    bg_layer: Option<Retained<CALayer>>,
    ax_worker: Option<AxProbeWorker>,
    last_emitted_rect: Option<Rect2f>,
    last_emitted_toolbar: bool,
}

impl CaptureViewState {
    fn new(context: ComponentContext) -> Self {
        Self {
            context,
            session_id: 0,
            display_index: 0,
            display: None,
            detector: None,
            selection: SelectionState::new(
                Rect2f::new(0.0, 0.0, 1280.0, 800.0),
                2.0,
                Point2f::new(640.0, 400.0),
            ),
            candidates: Vec::new(),
            candidate_index: 0,
            detection_config: DetectionConfig::default(),
            show_magnifier: true,
            double_click_to_copy: true,
            color_format: ColorFormat::HexUpper,
            bg_layer: None,
            ax_worker: None,
            last_emitted_rect: None,
            last_emitted_toolbar: false,
        }
    }

    fn current_candidate(&self) -> Option<&DetectionCandidate> {
        self.candidates.get(self.candidate_index)
    }

    fn refresh_smart_candidates(&mut self) {
        if self.selection.mode != SelectionMode::Hovering {
            return;
        }
        let Some(disp) = self.display.as_ref() else {
            return;
        };
        let Some(detector) = self.detector.as_mut() else {
            return;
        };

        // Attach prewarmed visual edge index once available (zero main-thread stall if already warmed).
        if detector.visual_index.is_none() && self.detection_config.detect_visual_regions {
            if let Some(idx) = disp.visual_index() {
                detector.visual_index = Some(idx.clone());
            }
        }

        let global_pos = disp.info.local_to_global_point(self.selection.cursor);
        let ax_rects = if self.detection_config.detect_accessibility {
            if let Some(worker) = &self.ax_worker {
                worker.request_at(global_pos);
                worker.cached_near(global_pos)
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let full_buf = disp.pixel_buffer();
        let next = detector.query(
            self.selection.cursor,
            &ax_rects,
            full_buf.as_ref(),
            self.detection_config,
        );

        let prev_rect = self.current_candidate().map(|c| c.rect);
        self.candidates = next;
        // Preserve user's Tab-selected depth if cursor stays inside it; otherwise pick tightest match.
        if let Some(pr) = prev_rect {
            if let Some(pos) = self
                .candidates
                .iter()
                .position(|c| c.rect.approx_eq(pr, 4.0))
            {
                self.candidate_index = pos;
            } else {
                self.candidate_index = 0;
            }
        } else {
            self.candidate_index = 0;
        }

        let chosen = self.current_candidate().map(|c| c.rect);
        self.selection.set_smart_candidate(chosen);
    }

    fn cycle_candidate(&mut self, delta: isize) -> bool {
        if self.selection.mode != SelectionMode::Hovering || self.candidates.is_empty() {
            return false;
        }
        let len = self.candidates.len() as isize;
        let next = (self.candidate_index as isize + delta).rem_euclid(len) as usize;
        self.candidate_index = next;
        let chosen = self.current_candidate().map(|c| c.rect);
        self.selection.set_smart_candidate(chosen)
    }

    fn emit_selection_if_changed(&mut self) {
        let sel = self.selection.selection;
        let show = self.selection.show_toolbar();
        if sel == self.last_emitted_rect && show == self.last_emitted_toolbar {
            return;
        }
        self.last_emitted_rect = sel;
        self.last_emitted_toolbar = show;

        let payload = if let Some(r) = sel {
            json!({
                "displayIndex": self.display_index,
                "hasSelection": true,
                "showToolbar": show,
                "x": r.x,
                "y": r.y,
                "width": r.width,
                "height": r.height,
            })
        } else {
            json!({
                "displayIndex": self.display_index,
                "hasSelection": false,
                "showToolbar": false,
                "x": 0.0,
                "y": 0.0,
                "width": 0.0,
                "height": 0.0,
            })
        };
        self.context.emit("selectionChanged", payload);
    }

    fn emit_action(&self, action: &str) {
        let rect = self.selection.active_rect();
        let payload = match rect {
            Some(r) => json!({
                "action": action,
                "displayIndex": self.display_index,
                "x": r.x,
                "y": r.y,
                "width": r.width,
                "height": r.height,
            }),
            None => json!({
                "action": action,
                "displayIndex": self.display_index,
            }),
        };
        self.context.emit("captureAction", payload);
    }
}

struct CaptureViewIvars {
    state: RefCell<CaptureViewState>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = CaptureViewIvars]
    struct PixpasteCaptureNSView;

    impl PixpasteCaptureNSView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn view_did_move_to_window(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            if let Some(win) = self.window() {
                let _ = win.makeFirstResponder(Some(self));
                win.setAcceptsMouseMovedEvents(true);
                // Seed initial cursor position in local coordinates.
                let screen_pt = NSEvent::mouseLocation();
                let win_pt = win.convertPointFromScreen(screen_pt);
                let local_pt = self.convertPoint_fromView(win_pt, None);
                {
                    let mut st = self.ivars().state.borrow_mut();
                    let b = self.bounds();
                    if b.size.width > 0.0 && b.size.height > 0.0 {
                        st.selection.display_bounds =
                            Rect2f::new(0.0, 0.0, b.size.width, b.size.height);
                    }
                    st.selection.cursor = Point2f::new(local_pt.x, local_pt.y);
                    st.refresh_smart_candidates();
                }
                self.sync_bg_layer_frame();
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, new_size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: new_size] };
            self.sync_bg_layer_frame();
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
            let existing = self.trackingAreas();
            for area in existing.iter() {
                self.removeTrackingArea(&area);
            }
            let opts = NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    self.bounds(),
                    opts,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let local = self.local_point(event);
            let shift = event.modifierFlags().contains(NSEventModifierFlags::Shift);
            let cursor_hint = {
                let mut st = self.ivars().state.borrow_mut();
                st.selection.on_mouse_move(local, shift);
                st.refresh_smart_candidates();
                st.selection.cursor_hint()
            };
            apply_cursor(cursor_hint);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(win) = self.window() {
                let _ = win.makeFirstResponder(Some(self));
            }
            let local = self.local_point(event);
            let clicks = event.clickCount().max(1) as u32;
            let (action, cursor_hint) = {
                let mut st = self.ivars().state.borrow_mut();
                let act = st.selection.on_mouse_down(local, clicks);
                if act == SelectionAction::QuickCopy && st.double_click_to_copy {
                    st.emit_action("copy");
                }
                st.emit_selection_if_changed();
                (act, st.selection.cursor_hint())
            };
            apply_cursor(cursor_hint);
            if action != SelectionAction::None {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let local = self.local_point(event);
            let shift = event.modifierFlags().contains(NSEventModifierFlags::Shift);
            let cursor_hint = {
                let mut st = self.ivars().state.borrow_mut();
                st.selection.on_mouse_move(local, shift);
                st.emit_selection_if_changed();
                st.selection.cursor_hint()
            };
            apply_cursor(cursor_hint);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let local = self.local_point(event);
            let cursor_hint = {
                let mut st = self.ivars().state.borrow_mut();
                st.selection.on_mouse_up(local);
                st.emit_selection_if_changed();
                st.selection.cursor_hint()
            };
            apply_cursor(cursor_hint);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            let act = {
                let mut st = self.ivars().state.borrow_mut();
                let act = st.selection.on_cancel();
                if act == SelectionAction::ExitCapture {
                    st.emit_action("cancel");
                } else {
                    st.refresh_smart_candidates();
                    st.emit_selection_if_changed();
                }
                act
            };
            if act == SelectionAction::Redraw {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let dy = event.scrollingDeltaY();
            if dy.abs() < 0.5 {
                return;
            }
            let delta = if dy > 0.0 { 1 } else { -1 };
            let changed = self.ivars().state.borrow_mut().cycle_candidate(delta);
            if changed {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            let shift = event.modifierFlags().contains(NSEventModifierFlags::Shift);
            {
                let mut st = self.ivars().state.borrow_mut();
                st.color_format = if shift {
                    ColorFormat::Rgb
                } else {
                    ColorFormat::HexUpper
                };
            }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let key_code = event.keyCode();
            let mods = event.modifierFlags();
            let cmd = mods.contains(NSEventModifierFlags::Command);
            let shift = mods.contains(NSEventModifierFlags::Shift);
            let alt = mods.contains(NSEventModifierFlags::Option);

            let mut redraw = false;
            {
                let mut st = self.ivars().state.borrow_mut();
                let step = if alt {
                    1.0 / st.selection.scale_factor
                } else if cmd && shift {
                    10.0
                } else {
                    1.0
                };

                match key_code {
                    // Escape (53)
                    53 => {
                        let act = st.selection.on_cancel();
                        if act == SelectionAction::ExitCapture {
                            st.emit_action("cancel");
                        } else {
                            st.refresh_smart_candidates();
                            st.emit_selection_if_changed();
                            redraw = true;
                        }
                    }
                    // Return (36) or Numpad Enter (76) -> Copy
                    36 | 76 => {
                        if st.selection.active_rect().is_some() {
                            st.emit_action("copy");
                        }
                    }
                    // Tab (48) -> cycle smart candidate depth
                    48 => {
                        redraw = st.cycle_candidate(if shift { -1 } else { 1 });
                    }
                    // F3 (99) or T (17) -> Pin
                    99 | 17 => {
                        if st.selection.active_rect().is_some() {
                            st.emit_action("pin");
                        }
                    }
                    // S (1) with Cmd -> Save
                    1 if cmd => {
                        if st.selection.active_rect().is_some() {
                            st.emit_action("save");
                        }
                    }
                    // A (0) with Cmd -> Select All
                    0 if cmd => {
                        st.selection.select_all();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    // C (8): Cmd+C copies image; plain C copies pixel color under cursor!
                    8 => {
                        if cmd {
                            if st.selection.active_rect().is_some() {
                                st.emit_action("copy");
                            }
                        } else if let Some(disp) = st.display.as_ref() {
                            if let Some(buf) = disp.pixel_buffer() {
                                let (px, py) = disp.info.local_point_to_pixel(st.selection.cursor);
                                if let Some(c) = pixpaste_core::color::sample_pixel(&buf, px, py) {
                                    let formatted = c.format(st.color_format);
                                    let _ = clipboard::copy_text_to_clipboard(&formatted);
                                    st.context.emit(
                                        "colorCopied",
                                        json!({ "color": formatted }),
                                    );
                                }
                            }
                        }
                    }
                    // Arrow keys (Left 123, Right 124, Down 125, Up 126) & WASD (when no Cmd)
                    123 => {
                        st.selection.nudge(-1, 0, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    124 => {
                        st.selection.nudge(1, 0, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    125 => {
                        st.selection.nudge(0, 1, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    126 => {
                        st.selection.nudge(0, -1, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    // W (13), A (0), S (1), D (2) without Cmd -> Snipaste 1px precision move!
                    13 if !cmd => {
                        st.selection.nudge(0, -1, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    0 if !cmd => {
                        st.selection.nudge(-1, 0, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    1 if !cmd => {
                        st.selection.nudge(0, 1, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    2 if !cmd => {
                        st.selection.nudge(1, 0, shift, step);
                        st.refresh_smart_candidates();
                        st.emit_selection_if_changed();
                        redraw = true;
                    }
                    _ => {}
                }
            }
            if redraw {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let st = self.ivars().state.borrow();
            let bounds = self.bounds();
            let bounds_rect = Rect2f::new(0.0, 0.0, bounds.size.width, bounds.size.height);

            // 1. Even-odd dim mask outside the active selection / smart candidate.
            let mask_path = NSBezierPath::bezierPathWithRect(bounds);
            mask_path.setWindingRule(objc2_app_kit::NSWindingRule::EvenOdd);
            if let Some(active) = st.selection.active_rect() {
                mask_path.appendBezierPathWithRect(to_ns_rect(active));
            }
            NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.40).setFill();
            mask_path.fill();

            // 2. Selection / Smart-candidate border + handles + size HUD badge.
            if let Some(active) = st.selection.active_rect() {
                let is_hover = st.selection.mode == SelectionMode::Hovering;
                let accent = NSColor::colorWithSRGBRed_green_blue_alpha(0.04, 0.52, 1.0, 1.0);

                // Subtle outer dark contrast hairline so border reads cleanly on pure white or cyan.
                NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.35).setStroke();
                let outer = NSBezierPath::bezierPathWithRect(to_ns_rect(Rect2f::new(
                    active.x - 1.0,
                    active.y - 1.0,
                    active.width + 2.0,
                    active.height + 2.0,
                )));
                outer.setLineWidth(1.0);
                outer.stroke();

                accent.setStroke();
                let border = NSBezierPath::bezierPathWithRect(to_ns_rect(active));
                border.setLineWidth(if is_hover { 2.0 } else { 1.5 });
                border.stroke();

                // 8 precision resize handles when settled or resizing.
                if !is_hover && active.width >= 12.0 && active.height >= 12.0 {
                    draw_handles(active, &accent);
                }

                // Size & smart-source HUD badge.
                if let Some(disp) = st.display.as_ref() {
                    let px_rect = disp.info.local_rect_to_pixels(active);
                    let badge_text = if is_hover {
                        let src = st
                            .current_candidate()
                            .map(|c| c.source)
                            .unwrap_or(CandidateSource::Display);
                        if st.candidates.len() > 1 {
                            format!(
                                "{} · {} × {}  [Tab {}/{}]",
                                src.label(),
                                px_rect.width,
                                px_rect.height,
                                st.candidate_index + 1,
                                st.candidates.len()
                            )
                        } else {
                            format!("{} · {} × {}", src.label(), px_rect.width, px_rect.height)
                        }
                    } else {
                        format!("{} × {}", px_rect.width, px_rect.height)
                    };
                    draw_size_badge(&badge_text, active, bounds_rect);
                }
            }

            // 3. Snipaste-style Pixel Magnifier (Loupe) while hovering, dragging, or resizing.
            if st.show_magnifier && st.selection.show_magnifier() {
                if let Some(disp) = st.display.as_ref() {
                    if let Some(buf) = disp.pixel_buffer() {
                        let (px, py) = disp.info.local_point_to_pixel(st.selection.cursor);
                        let grid = sample_magnifier_grid(&buf, px, py, 13, 9);
                        draw_magnifier(
                            &grid,
                            st.selection.cursor,
                            st.color_format,
                            bounds_rect,
                        );
                    }
                }
            }
        }
    }
);

impl PixpasteCaptureNSView {
    fn new(mtm: MainThreadMarker, context: ComponentContext) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(CaptureViewIvars {
            state: RefCell::new(CaptureViewState::new(context)),
        });
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        view.setWantsLayer(true);

        // Create background CALayer for zero-copy CGImage display beneath drawRect overlay.
        if let Some(root_layer) = view.layer() {
            let bg = CALayer::layer();
            bg.setZPosition(-1.0);
            root_layer.insertSublayer_atIndex(&bg, 0);
            view.ivars().state.borrow_mut().bg_layer = Some(bg);
        }
        view
    }

    fn local_point(&self, event: &NSEvent) -> Point2f {
        let pt = self.convertPoint_fromView(event.locationInWindow(), None);
        Point2f::new(pt.x, pt.y)
    }

    fn sync_bg_layer_frame(&self) {
        let bounds = self.bounds();
        let st = self.ivars().state.borrow();
        if let Some(bg) = &st.bg_layer {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            bg.setFrame(bounds);
            CATransaction::commit();
        }
    }

    fn bind_session_display(&self) {
        let mut st = self.ivars().state.borrow_mut();
        let Some(session) = get_capture_session(st.session_id) else {
            return;
        };
        let Some(disp) = session.displays.get(st.display_index).cloned() else {
            return;
        };

        let local_bounds = disp.info.local_bounds();
        st.selection.display_bounds = local_bounds;
        st.selection.scale_factor = disp.info.scale_factor;

        // Zero-copy GPU binding: attach CGImage directly to background CALayer!
        if let Some(bg) = &st.bg_layer {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            unsafe {
                let contents_ptr = disp.image.as_objc_ptr();
                let _: () = msg_send![&**bg, setContents: contents_ptr];
            }
            bg.setContentsScale(disp.info.scale_factor);
            bg.setFrame(self.bounds());
            CATransaction::commit();
        }

        let visual_idx = if st.detection_config.detect_visual_regions {
            disp.visual_index().cloned()
        } else {
            None
        };
        st.detector = Some(DisplayDetector::new(
            disp.info.clone(),
            &session.windows,
            visual_idx,
        ));
        st.display = Some(disp);

        // Start coalesced background AX worker (if permitted & enabled).
        if st.detection_config.detect_accessibility && st.ax_worker.is_none() {
            let ctx = st.context.clone();
            st.ax_worker = AxProbeWorker::start(Arc::new(move || {
                ctx.emit("axUpdated", json!(null));
            }));
        }

        st.refresh_smart_candidates();
        drop(st);
        self.setNeedsDisplay(true);
    }
}

fn to_ns_rect(r: Rect2f) -> NSRect {
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.width, r.height))
}

fn draw_handles(rect: Rect2f, accent: &NSColor) {
    let points = [
        (rect.left(), rect.top()),
        (rect.center().x, rect.top()),
        (rect.right(), rect.top()),
        (rect.right(), rect.center().y),
        (rect.right(), rect.bottom()),
        (rect.center().x, rect.bottom()),
        (rect.left(), rect.bottom()),
        (rect.left(), rect.center().y),
    ];
    let radius = 3.5;
    for (x, y) in points {
        let dot = NSRect::new(
            NSPoint::new(x - radius, y - radius),
            NSSize::new(radius * 2.0, radius * 2.0),
        );
        let path = NSBezierPath::bezierPathWithOvalInRect(dot);
        NSColor::whiteColor().setFill();
        path.fill();
        accent.setStroke();
        path.setLineWidth(1.5);
        path.stroke();
    }
}

fn draw_size_badge(label: &str, selection: Rect2f, bounds: Rect2f) {
    let ns_str = NSString::from_str(label);
    let font = NSFont::monospacedDigitSystemFontOfSize_weight(11.5, 0.23);
    let fg = NSColor::colorWithSRGBRed_green_blue_alpha(0.96, 0.96, 0.98, 1.0);
    let attrs = unsafe {
        let font_obj: &objc2::runtime::AnyObject = &*(std::ptr::from_ref(&*font).cast());
        let fg_obj: &objc2::runtime::AnyObject = &*(std::ptr::from_ref(&*fg).cast());
        NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[font_obj, fg_obj],
        )
    };
    let text_size = unsafe { ns_str.sizeWithAttributes(Some(&attrs)) };
    let pad_x = 8.0;
    let pad_y = 4.0;
    let badge_size = Size2f::new(
        text_size.width + pad_x * 2.0,
        text_size.height + pad_y * 2.0,
    );
    let pos = place_size_badge(selection, badge_size, bounds);

    let bg_rect = NSRect::new(
        NSPoint::new(pos.x, pos.y),
        NSSize::new(badge_size.width, badge_size.height),
    );
    let bg = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bg_rect, 6.0, 6.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(0.09, 0.09, 0.11, 0.86).setFill();
    bg.fill();
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.14).setStroke();
    bg.setLineWidth(0.75);
    bg.stroke();

    unsafe {
        ns_str.drawAtPoint_withAttributes(
            NSPoint::new(pos.x + pad_x, pos.y + pad_y - 0.5),
            Some(&attrs),
        );
    }
}

fn draw_magnifier(
    grid: &pixpaste_core::color::MagnifierGrid,
    cursor: Point2f,
    color_format: ColorFormat,
    bounds: Rect2f,
) {
    const CELL: f64 = 11.0;
    let grid_w = grid.cols as f64 * CELL;
    let grid_h = grid.rows as f64 * CELL;
    let footer_h = 46.0;
    let total = Size2f::new(grid_w, grid_h + footer_h);
    let pos = place_magnifier(cursor, total, bounds);

    // Rounded container with soft border.
    let container = NSRect::new(
        NSPoint::new(pos.x, pos.y),
        NSSize::new(total.width, total.height),
    );
    let clip = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(container, 9.0, 9.0);

    if let Some(ctx) = objc2_app_kit::NSGraphicsContext::currentContext() {
        ctx.saveGraphicsState();
        clip.addClip();

        // Draw crisp nearest-neighbor physical pixel cells.
        for row in 0..grid.rows {
            for col in 0..grid.cols {
                let cell_rect = NSRect::new(
                    NSPoint::new(pos.x + col as f64 * CELL, pos.y + row as f64 * CELL),
                    NSSize::new(CELL, CELL),
                );
                if let Some(c) = grid.pixels[row * grid.cols + col] {
                    NSColor::colorWithSRGBRed_green_blue_alpha(
                        c.r as f64 / 255.0,
                        c.g as f64 / 255.0,
                        c.b as f64 / 255.0,
                        1.0,
                    )
                    .setFill();
                } else {
                    NSColor::colorWithSRGBRed_green_blue_alpha(0.12, 0.12, 0.14, 1.0).setFill();
                }
                NSBezierPath::fillRect(cell_rect);
            }
        }

        // Subtle pixel grid lines.
        NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.12).setStroke();
        let grid_path = NSBezierPath::bezierPath();
        grid_path.setLineWidth(0.5);
        for col in 1..grid.cols {
            let x = pos.x + col as f64 * CELL;
            grid_path.moveToPoint(NSPoint::new(x, pos.y));
            grid_path.lineToPoint(NSPoint::new(x, pos.y + grid_h));
        }
        for row in 1..grid.rows {
            let y = pos.y + row as f64 * CELL;
            grid_path.moveToPoint(NSPoint::new(pos.x, y));
            grid_path.lineToPoint(NSPoint::new(pos.x + grid_w, y));
        }
        grid_path.stroke();

        // Center pixel crosshair box (auto-contrast).
        let center_col = grid.cols / 2;
        let center_row = grid.rows / 2;
        let center_rect = NSRect::new(
            NSPoint::new(
                pos.x + center_col as f64 * CELL,
                pos.y + center_row as f64 * CELL,
            ),
            NSSize::new(CELL, CELL),
        );
        let center_box = NSBezierPath::bezierPathWithRect(center_rect);
        NSColor::colorWithSRGBRed_green_blue_alpha(0.04, 0.52, 1.0, 1.0).setStroke();
        center_box.setLineWidth(1.8);
        center_box.stroke();

        // Frosted dark HUD footer.
        let footer_rect = NSRect::new(
            NSPoint::new(pos.x, pos.y + grid_h),
            NSSize::new(grid_w, footer_h),
        );
        NSColor::colorWithSRGBRed_green_blue_alpha(0.09, 0.09, 0.11, 0.92).setFill();
        NSBezierPath::fillRect(footer_rect);

        // Color swatch dot.
        let sw = NSRect::new(
            NSPoint::new(pos.x + 8.0, pos.y + grid_h + 7.0),
            NSSize::new(11.0, 11.0),
        );
        let sw_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(sw, 3.0, 3.0);
        let cc = grid.center_color;
        NSColor::colorWithSRGBRed_green_blue_alpha(
            cc.r as f64 / 255.0,
            cc.g as f64 / 255.0,
            cc.b as f64 / 255.0,
            1.0,
        )
        .setFill();
        sw_path.fill();
        NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.35).setStroke();
        sw_path.setLineWidth(0.75);
        sw_path.stroke();

        // Color string (#RRGGBB or R, G, B).
        let color_str = NSString::from_str(&cc.format(color_format));
        let font_primary = NSFont::monospacedDigitSystemFontOfSize_weight(11.0, 0.25);
        let fg_primary = NSColor::colorWithSRGBRed_green_blue_alpha(0.96, 0.96, 0.98, 1.0);
        let attrs_primary = unsafe {
            let font_obj: &objc2::runtime::AnyObject =
                &*(std::ptr::from_ref(&*font_primary).cast());
            let fg_obj: &objc2::runtime::AnyObject = &*(std::ptr::from_ref(&*fg_primary).cast());
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font_obj, fg_obj],
            )
        };
        unsafe {
            color_str.drawAtPoint_withAttributes(
                NSPoint::new(pos.x + 24.0, pos.y + grid_h + 5.5),
                Some(&attrs_primary),
            );
        }

        // Coordinates & key hint.
        let coords = NSString::from_str(&format!(
            "{}, {}  ·  C 复制色值",
            grid.center_x, grid.center_y
        ));
        let font_muted = NSFont::monospacedDigitSystemFontOfSize_weight(10.0, 0.0);
        let fg_muted = NSColor::colorWithSRGBRed_green_blue_alpha(0.65, 0.65, 0.70, 1.0);
        let attrs_muted = unsafe {
            let font_obj: &objc2::runtime::AnyObject = &*(std::ptr::from_ref(&*font_muted).cast());
            let fg_obj: &objc2::runtime::AnyObject = &*(std::ptr::from_ref(&*fg_muted).cast());
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font_obj, fg_obj],
            )
        };
        unsafe {
            coords.drawAtPoint_withAttributes(
                NSPoint::new(pos.x + 8.0, pos.y + grid_h + 24.0),
                Some(&attrs_muted),
            );
        }

        ctx.restoreGraphicsState();
    }

    // Crisp outer rim.
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.22).setStroke();
    clip.setLineWidth(1.0);
    clip.stroke();
}

#[allow(deprecated)]
fn apply_cursor(hint: CursorHint) {
    let cursor = match hint {
        CursorHint::Crosshair => NSCursor::crosshairCursor(),
        CursorHint::Move => NSCursor::openHandCursor(),
        CursorHint::ResizeEw => NSCursor::resizeLeftRightCursor(),
        CursorHint::ResizeNs => NSCursor::resizeUpDownCursor(),
        CursorHint::ResizeNwSe | CursorHint::ResizeNeSw => NSCursor::crosshairCursor(),
    };
    cursor.set();
}

struct CaptureSurfaceComponent {
    view: Retained<PixpasteCaptureNSView>,
}

impl NativeComponent for CaptureSurfaceComponent {
    fn view(&self) -> Retained<NSView> {
        Retained::into_super(self.view.clone())
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        let mut rebind = false;
        {
            let mut st = self.view.ivars().state.borrow_mut();
            match name {
                "sessionId" => {
                    let id = value.and_then(|v| v.as_u64()).unwrap_or(0);
                    if st.session_id != id {
                        st.session_id = id;
                        rebind = true;
                    }
                }
                "displayIndex" => {
                    let idx = value.and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    if st.display_index != idx {
                        st.display_index = idx;
                        rebind = true;
                    }
                }
                "showMagnifier" => {
                    st.show_magnifier = value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "doubleClickToCopy" => {
                    st.double_click_to_copy = value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "detectWindows" => {
                    st.detection_config.detect_windows =
                        value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "detectAccessibility" => {
                    st.detection_config.detect_accessibility =
                        value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "detectVisualRegions" => {
                    st.detection_config.detect_visual_regions =
                        value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                _ => {}
            }
        }
        if rebind {
            self.view.bind_session_display();
        } else {
            self.view.setNeedsDisplay(true);
        }
    }

    fn command(&mut self, name: &str, _args: &JsonValue) {
        if name == "refreshAx" {
            self.view
                .ivars()
                .state
                .borrow_mut()
                .refresh_smart_candidates();
            self.view.setNeedsDisplay(true);
        }
    }
}

pub fn register(components: &Components) {
    components.register(
        "pixpaste.capture_surface",
        Rc::new(|context: ComponentContext| -> Box<dyn NativeComponent> {
            let mtm = MainThreadMarker::new().expect("NativeComponent created on main thread");
            let view = PixpasteCaptureNSView::new(mtm, context);
            Box::new(CaptureSurfaceComponent { view })
        }),
    );
}
