//! Zero-copy floating pinned image `NSView` (`pixpaste.pin_surface`).
//!
//! Displays a cropped lossless `CGImage` directly on a hardware `CALayer` at native
//! Retina resolution. Supports:
//! - Smooth 120Hz OS dragging (`window.performWindowDragWithEvent:`)
//! - Scroll-wheel zoom (`25%`–`500%`, aspect-preserving around center)
//! - `Alt + Scroll` opacity adjustment (`20%`–`100%`)
//! - Double-click to close (configurable)
//! - Keyboard shortcuts: `Esc` / `⌘W` close, `⌘C` copy, `⌘S` save, `+`/`-`/`0` zoom
//! - Native macOS right-click context menu (`Copy`, `Save As…`, `Reset Size`, `Opacity`, `Close`, `Close All Pins`)

use std::cell::RefCell;
use std::rc::Rc;

use nsh_core::JsonValue;
use nsh_platform_macos::objc2::rc::Retained;
use nsh_platform_macos::objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use nsh_platform_macos::objc2_app_kit::{
    NSBezierPath, NSColor, NSEvent, NSEventModifierFlags, NSMenu, NSMenuItem, NSTrackingArea,
    NSTrackingAreaOptions, NSView,
};
use nsh_platform_macos::objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use nsh_platform_macos::{ComponentContext, Components, NativeComponent};
use objc2_quartz_core::{CALayer, CATransaction};
use serde_json::json;

use super::{PinImageData, get_pin_image};

struct PinViewState {
    context: ComponentContext,
    pin_id: u64,
    data: Option<PinImageData>,
    image_layer: Option<Retained<CALayer>>,
    hovered: bool,
    zoom: f64,
    opacity: f64,
    double_click_close: bool,
    scroll_zoom: bool,
}

impl PinViewState {
    fn new(context: ComponentContext) -> Self {
        Self {
            context,
            pin_id: 0,
            data: None,
            image_layer: None,
            hovered: false,
            zoom: 1.0,
            opacity: 1.0,
            double_click_close: true,
            scroll_zoom: true,
        }
    }

    fn emit_action(&self, action: &str) {
        self.context.emit(
            "pinAction",
            json!({
                "pinId": self.pin_id,
                "action": action,
            }),
        );
    }
}

struct PinViewIvars {
    state: RefCell<PinViewState>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PinViewIvars]
    struct PixpastePinNSView;

    impl PixpastePinNSView {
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

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, new_size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: new_size] };
            self.sync_layer_frame();
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
            for area in self.trackingAreas().iter() {
                self.removeTrackingArea(&area);
            }
            let opts = NSTrackingAreaOptions::MouseEnteredAndExited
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

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.ivars().state.borrow_mut().hovered = true;
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.ivars().state.borrow_mut().hovered = false;
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(win) = self.window() {
                let _ = win.makeFirstResponder(Some(self));
            }
            let clicks = event.clickCount();
            {
                let st = self.ivars().state.borrow();
                if clicks >= 2 && st.double_click_close {
                    st.emit_action("close");
                    return;
                }
            }
            // Native 120Hz hardware-accelerated window drag!
            if let Some(win) = self.window() {
                win.performWindowDragWithEvent(event);
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let dy = event.scrollingDeltaY();
            if dy.abs() < 0.1 {
                return;
            }
            let alt = event.modifierFlags().contains(NSEventModifierFlags::Option);
            if alt {
                let step = if event.hasPreciseScrollingDeltas() {
                    dy * 0.004
                } else {
                    dy.signum() * 0.08
                };
                let next_alpha = {
                    let mut st = self.ivars().state.borrow_mut();
                    st.opacity = (st.opacity + step).clamp(0.20, 1.0);
                    st.opacity
                };
                if let Some(win) = self.window() {
                    win.setAlphaValue(next_alpha);
                }
                return;
            }

            let allow_zoom = self.ivars().state.borrow().scroll_zoom;
            if !allow_zoom {
                return;
            }
            let factor = if event.hasPreciseScrollingDeltas() {
                (1.0 + dy * 0.005).clamp(0.85, 1.15)
            } else if dy > 0.0 {
                1.08
            } else {
                1.0 / 1.08
            };
            self.apply_zoom_factor(factor);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let code = event.keyCode();
            let cmd = event.modifierFlags().contains(NSEventModifierFlags::Command);
            match code {
                // Escape (53) or Cmd+W (13) -> Close
                53 => self.ivars().state.borrow().emit_action("close"),
                13 if cmd => self.ivars().state.borrow().emit_action("close"),
                // Cmd+C (8) -> Copy
                8 if cmd => self.ivars().state.borrow().emit_action("copy"),
                // Cmd+S (1) -> Save
                1 if cmd => self.ivars().state.borrow().emit_action("save"),
                // 0 (29) -> Reset 100%
                29 => self.reset_zoom(),
                // + / = (24) -> Zoom in
                24 => self.apply_zoom_factor(1.12),
                // - (27) -> Zoom out
                27 => self.apply_zoom_factor(1.0 / 1.12),
                _ => {}
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            let mtm = MainThreadMarker::from(self);
            let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Pin"));

            unsafe {
                let add = |title: &str, action: objc2::runtime::Sel, key: &str| {
                    let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(title),
                        Some(action),
                        &NSString::from_str(key),
                    );
                    item.setTarget(Some(self));
                    menu.addItem(&item);
                };

                add("复制图片", sel!(menuCopy:), "c");
                add("保存图片…", sel!(menuSave:), "s");
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                add("重置大小 (100%)", sel!(menuResetZoom:), "0");
                add("不透明度 100%", sel!(menuOpacity100:), "");
                add("不透明度 75%", sel!(menuOpacity75:), "");
                add("不透明度 50%", sel!(menuOpacity50:), "");
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                add("关闭贴图", sel!(menuClose:), "w");
                add("关闭全部贴图", sel!(menuCloseAll:), "");

                NSMenu::popUpContextMenu_withEvent_forView(&menu, event, self);
            }
        }

        #[unsafe(method(menuCopy:))]
        fn menu_copy(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.ivars().state.borrow().emit_action("copy");
        }

        #[unsafe(method(menuSave:))]
        fn menu_save(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.ivars().state.borrow().emit_action("save");
        }

        #[unsafe(method(menuResetZoom:))]
        fn menu_reset_zoom(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.reset_zoom();
        }

        #[unsafe(method(menuOpacity100:))]
        fn menu_opacity_100(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.set_opacity(1.0);
        }

        #[unsafe(method(menuOpacity75:))]
        fn menu_opacity_75(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.set_opacity(0.75);
        }

        #[unsafe(method(menuOpacity50:))]
        fn menu_opacity_50(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.set_opacity(0.50);
        }

        #[unsafe(method(menuClose:))]
        fn menu_close(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.ivars().state.borrow().emit_action("close");
        }

        #[unsafe(method(menuCloseAll:))]
        fn menu_close_all(&self, _sender: Option<&objc2_foundation::NSObject>) {
            self.ivars().state.borrow().emit_action("closeAll");
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let st = self.ivars().state.borrow();
            let bounds = self.bounds();
            let border = NSBezierPath::bezierPathWithRect(bounds);
            if st.hovered {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.04, 0.52, 1.0, 0.85).setStroke();
                border.setLineWidth(2.0);
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.5, 0.5, 0.55, 0.25).setStroke();
                border.setLineWidth(1.0);
            }
            border.stroke();
        }
    }
);

impl PixpastePinNSView {
    fn new(mtm: MainThreadMarker, context: ComponentContext) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PinViewIvars {
            state: RefCell::new(PinViewState::new(context)),
        });
        let view: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        view.setWantsLayer(true);

        if let Some(root_layer) = view.layer() {
            let img_layer = CALayer::layer();
            img_layer.setZPosition(-1.0);
            root_layer.insertSublayer_atIndex(&img_layer, 0);
            view.ivars().state.borrow_mut().image_layer = Some(img_layer);
        }
        view
    }

    fn sync_layer_frame(&self) {
        let bounds = self.bounds();
        let st = self.ivars().state.borrow();
        if let Some(layer) = &st.image_layer {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            layer.setFrame(bounds);
            CATransaction::commit();
        }
    }

    fn bind_pin(&self) {
        let mut st = self.ivars().state.borrow_mut();
        let Some(pin) = get_pin_image(st.pin_id) else {
            return;
        };
        if let Some(layer) = &st.image_layer {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            unsafe {
                let ptr = pin.image.as_objc_ptr();
                let _: () = msg_send![&**layer, setContents: ptr];
            }
            layer.setContentsScale(pin.scale_factor);
            layer.setFrame(self.bounds());
            CATransaction::commit();
        }
        st.data = Some(pin);
        drop(st);
        self.setNeedsDisplay(true);
    }

    fn apply_zoom_factor(&self, factor: f64) {
        let Some(win) = self.window() else { return };
        let (base_w, base_h, next_zoom) = {
            let mut st = self.ivars().state.borrow_mut();
            let (bw, bh) = match st.data.as_ref() {
                Some(data) => (
                    data.initial_bounds.width.max(24.0),
                    data.initial_bounds.height.max(24.0),
                ),
                None => return,
            };
            st.zoom = (st.zoom * factor).clamp(0.25, 5.0);
            (bw, bh, st.zoom)
        };
        let frame = win.frame();
        let cx = frame.origin.x + frame.size.width * 0.5;
        let cy = frame.origin.y + frame.size.height * 0.5;
        let new_w = (base_w * next_zoom).max(24.0);
        let new_h = (base_h * next_zoom).max(24.0);
        let next_frame = NSRect::new(
            NSPoint::new(cx - new_w * 0.5, cy - new_h * 0.5),
            NSSize::new(new_w, new_h),
        );
        win.setFrame_display(next_frame, true);
    }

    fn reset_zoom(&self) {
        let Some(win) = self.window() else { return };
        let (base_w, base_h) = {
            let mut st = self.ivars().state.borrow_mut();
            let (bw, bh) = match st.data.as_ref() {
                Some(data) => (
                    data.initial_bounds.width.max(24.0),
                    data.initial_bounds.height.max(24.0),
                ),
                None => return,
            };
            st.zoom = 1.0;
            (bw, bh)
        };
        let frame = win.frame();
        let cx = frame.origin.x + frame.size.width * 0.5;
        let cy = frame.origin.y + frame.size.height * 0.5;
        let next_frame = NSRect::new(
            NSPoint::new(cx - base_w * 0.5, cy - base_h * 0.5),
            NSSize::new(base_w, base_h),
        );
        win.setFrame_display(next_frame, true);
    }

    fn set_opacity(&self, alpha: f64) {
        self.ivars().state.borrow_mut().opacity = alpha.clamp(0.2, 1.0);
        if let Some(win) = self.window() {
            win.setAlphaValue(alpha.clamp(0.2, 1.0));
        }
    }
}

struct PinSurfaceComponent {
    view: Retained<PixpastePinNSView>,
}

impl NativeComponent for PinSurfaceComponent {
    fn view(&self) -> Retained<NSView> {
        Retained::into_super(self.view.clone())
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        let mut rebind = false;
        {
            let mut st = self.view.ivars().state.borrow_mut();
            match name {
                "pinId" => {
                    let id = value.and_then(|v| v.as_u64()).unwrap_or(0);
                    if st.pin_id != id {
                        st.pin_id = id;
                        rebind = true;
                    }
                }
                "doubleClickClose" => {
                    st.double_click_close = value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "scrollZoom" => {
                    st.scroll_zoom = value.and_then(|v| v.as_bool()).unwrap_or(true);
                }
                _ => {}
            }
        }
        if rebind {
            self.view.bind_pin();
        }
    }
}

pub fn register(components: &Components) {
    components.register(
        "pixpaste.pin_surface",
        Rc::new(|context: ComponentContext| -> Box<dyn NativeComponent> {
            let mtm = MainThreadMarker::new().expect("NativeComponent created on main thread");
            let view = PixpastePinNSView::new(mtm, context);
            Box::new(PinSurfaceComponent { view })
        }),
    );
}
