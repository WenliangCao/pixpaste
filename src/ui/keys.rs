//! Keys of a window that is one surface: their names and who hears them.

use std::borrow::Cow;

use nsh_core::element::after_render;
use nsh_core::element::desktop::current_window;
use nsh_core::prelude::*;

/// The key's place on the keyboard as a DOM `code` (`"KeyA"`, `"Digit0"`, `"Escape"`).
///
/// A source that reports no place (a remapped or simulated key) is named by the character
/// it types, as on a US keyboard.
pub fn key_code(event: &KeyEvent) -> Cow<'_, str> {
    if !event.code.is_empty() {
        return Cow::Borrowed(&event.code);
    }
    let mut chars = event.key.chars();
    match (chars.next(), chars.next()) {
        (Some('='), None) => Cow::Borrowed("Equal"),
        (Some('-'), None) => Cow::Borrowed("Minus"),
        (Some(c), None) if c.is_ascii_digit() => Cow::Owned(format!("Digit{c}")),
        (Some(c), None) if c.is_ascii_alphabetic() => {
            Cow::Owned(format!("Key{}", c.to_ascii_uppercase()))
        }
        _ => Cow::Borrowed(&event.key),
    }
}

/// Gives the current window's keys to `surface`, from the start and whenever the window
/// gets the focus again.
pub fn focus_with_window(surface: ElementRef) {
    current_window().on_focus_change(move |focused| {
        if focused {
            surface.focus();
        }
    });
    // Once it is mounted (before, there is nothing to focus) but in the same frame: a task
    // runs a frame later, and a key pressed until then goes nowhere.
    after_render(move || surface.focus());
}
