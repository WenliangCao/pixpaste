//! What AppKit does with the app's windows and NSH does not offer.

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
use objc2_foundation::{NSProcessInfo, NSUserDefaults, ns_string};

/// Has the app's windows open and close at once. AppKit fades a panel in and out for a
/// quarter of a second: a pin would linger after it is closed and a capture appear late.
pub fn disable_window_animations() {
    NSUserDefaults::standardUserDefaults()
        .setBool_forKey(false, ns_string!("NSAutomaticWindowAnimationsEnabled"));
}

/// Hands the window the left button was just pressed on to the window server, which moves it
/// with the pointer until the release, without waking the app.
pub fn drag_window_under_pointer() {
    // NSH runs the app on its engine thread; AppKit's windows live on the main thread.
    DispatchQueue::main().exec_async(|| {
        // Only the left button, and not a click that is over already.
        let (Some(mtm), 1) = (MainThreadMarker::new(), NSEvent::pressedMouseButtons()) else {
            return;
        };
        let pointer = NSEvent::mouseLocation();
        let number =
            NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(pointer, 0, mtm);
        let Some(window) = NSApplication::sharedApplication(mtm).windowWithWindowNumber(number)
        else {
            return;
        };
        // A press, and at the pointer: the window server ignores a drag event, which may have
        // followed the real press by now.
        let press = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDown,
            window.convertPointFromScreen(pointer),
            NSEventModifierFlags::empty(),
            NSProcessInfo::processInfo().systemUptime(),
            number,
            None,
            0,
            1,
            1.0,
        );
        if let Some(press) = press {
            window.performWindowDragWithEvent(&press);
        }
    });
}
