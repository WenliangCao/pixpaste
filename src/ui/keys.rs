//! Key names that do not depend on the keyboard layout or an input method.

use std::borrow::Cow;

use nsh_core::prelude::KeyEvent;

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
