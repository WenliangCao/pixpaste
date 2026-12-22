//! AppKit's own window animations.

use objc2_foundation::{NSUserDefaults, ns_string};

/// Has the app's windows open and close at once. AppKit fades a panel in and out for a
/// quarter of a second: a pin would linger after it is closed and a capture appear late.
pub fn disable_window_animations() {
    NSUserDefaults::standardUserDefaults()
        .setBool_forKey(false, ns_string!("NSAutomaticWindowAnimationsEnabled"));
}
