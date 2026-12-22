//! Recording a global shortcut: press the button, then the keys.

use std::cell::Cell;
use std::rc::Rc;

use nsh_base::button;
use nsh_core::desktop::{Key, Shortcut};
use nsh_core::keymap::Modifiers;
use nsh_core::platform::Os;
use nsh_core::prelude::*;

use super::keys::key_code;
use super::tokens::{Motion, TextSize, ui_tokens};

/// How the system writes `stroke` (`"alt+a"` is `⌥A` on macOS).
pub fn shortcut_label(stroke: &str) -> String {
    match Shortcut::parse(stroke, os() == Os::MacOs) {
        Ok(shortcut) => shortcut.label_for(os()),
        Err(_) => stroke.to_owned(),
    }
}

/// Shows the shortcut `stroke` and records another one. `on_start` runs when a
/// recording starts, and `on_end` once when it ends: with the new shortcut, or `None`.
pub fn shortcut_field(
    accessibility_label: &'static str,
    stroke: impl Fn() -> String + Copy + 'static,
    on_start: impl Fn() + 'static,
    on_end: impl Fn(Option<String>) + 'static,
) -> impl IntoElement {
    let recording = signal(false);
    let prompt = signal(SharedString::default());
    let root = element_ref();
    // The field's signals go with its window; a recording can end after that, as it closes.
    let field = Owner::current();
    let active = Rc::new(Cell::new(false));

    let end: Rc<dyn Fn(Option<String>)> = Rc::new({
        let active = Rc::clone(&active);
        move |new| {
            if active.replace(false) {
                if field.is_live() {
                    recording.set(false);
                }
                on_end(new);
            }
        }
    });
    root.on_focus_out({
        let end = Rc::clone(&end);
        move || end(None)
    });
    cleanup({
        let end = Rc::clone(&end);
        move || end(None)
    });

    let on_press = {
        let end = Rc::clone(&end);
        let active = Rc::clone(&active);
        move || {
            if active.get() {
                end(None);
            } else {
                active.set(true);
                prompt.set("按下快捷键".into());
                recording.set(true);
                root.focus();
                on_start();
            }
        }
    };
    let on_key_down = move |e: &KeyEvent| {
        if !active.get() || e.repeat {
            return;
        }
        let held = e.modifiers;
        if &*key_code(e) == "Escape" && !(held.ctrl || held.alt || held.shift || held.cmd) {
            end(None);
            return;
        }
        match key_name(e) {
            None => prompt.set(held_label(held)),
            Some(key) => match global_stroke(&key, held) {
                Some(stroke) => end(Some(stroke)),
                None => prompt.set("需要加 ⌃、⌥ 或 ⌘".into()),
            },
        }
    };
    let on_key_up = move |e: &KeyEvent| {
        if recording.get_untracked() && key_name(e).is_none() {
            prompt.set(held_label(e.modifiers));
        }
    };

    let control = button()
        .element_ref(&root)
        .accessibility_label(accessibility_label)
        .on_press(on_press)
        .h(px(30.0))
        .min_w(px(164.0))
        .px(px(10.0))
        .items_center()
        .justify_center()
        .rounded(move || ui_tokens().radius_control)
        .border_1()
        .border_color(move || {
            if recording.get() {
                ui_tokens().primary
            } else {
                ui_tokens().border
            }
        })
        .bg(move || ui_tokens().surface)
        .cursor_pointer()
        .transition_colors()
        .duration(Motion::INSTANT)
        .hover(|s| s.bg(move || ui_tokens().secondary))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || ui_tokens().ring))
        .child(
            text(move || {
                if recording.get() {
                    prompt.get()
                } else {
                    shortcut_label(&stroke()).into()
                }
            })
            .text_size(TextSize::BODY)
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || {
                if recording.get() {
                    ui_tokens().primary
                } else {
                    ui_tokens().foreground
                }
            }),
        );

    // The button has the focus; keys it does not take come here.
    view()
        .capture_keys(move || {
            if recording.get() {
                KeyCapture::All
            } else {
                KeyCapture::None
            }
        })
        .on_key_down(on_key_down)
        .on_key_up(on_key_up)
        .child(control)
}

/// The modifiers held so far, or the request for keys when none is.
fn held_label(held: Modifiers) -> SharedString {
    let symbols: String = [
        (held.ctrl, '⌃'),
        (held.alt, '⌥'),
        (held.shift, '⇧'),
        (held.cmd, '⌘'),
    ]
    .into_iter()
    .filter_map(|(on, symbol)| on.then_some(symbol))
    .collect();
    if symbols.is_empty() {
        "按下快捷键".into()
    } else {
        format!("{symbols}…").into()
    }
}

/// `key` with `held` as a shortcut for the whole system. A key that types or moves needs
/// Control, Option or Command, or no other app could use it; function keys stand alone.
fn global_stroke(key: &str, held: Modifiers) -> Option<String> {
    let stroke: String = [
        (held.ctrl, "ctrl+"),
        (held.alt, "alt+"),
        (held.shift, "shift+"),
        (held.cmd, "cmd+"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .chain([key])
    .collect();
    let shortcut = Shortcut::parse(&stroke, true).ok()?;
    let alone = matches!(shortcut.key, Key::F(_));
    (alone || held.ctrl || held.alt || held.cmd).then_some(stroke)
}

/// The key of `event` as a shortcut names it; `None` for a modifier or a key no shortcut has.
fn key_name(event: &KeyEvent) -> Option<String> {
    // Without Option and Shift the key reports the letter of the layout in use.
    let mut typed = event.key.chars();
    if let (Some(c), None) = (typed.next(), typed.next())
        && c.is_ascii_alphabetic()
    {
        return Some(c.to_ascii_lowercase().to_string());
    }
    let code = key_code(event);
    let named = match &*code {
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Backquote" => "`",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        code => code
            .strip_prefix("Key")
            .or_else(|| code.strip_prefix("Digit"))
            .unwrap_or(code),
    }
    .to_ascii_lowercase();
    Shortcut::parse(&named, true).is_ok().then_some(named)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(key: &str, code: &str, modifiers: Modifiers) -> KeyEvent {
        let mut event = KeyEvent::default();
        event.key = key.to_owned().into();
        event.code = code.to_owned().into();
        event.modifiers = modifiers;
        event
    }

    fn recorded(key: &str, code: &str, modifiers: Modifiers) -> Option<String> {
        global_stroke(&key_name(&event(key, code, modifiers))?, modifiers)
    }

    #[test]
    fn names_keys_by_place_when_option_or_shift_change_what_they_type() {
        let (alt, shift, cmd) = (true, true, true);
        let none = Modifiers::default();
        assert_eq!(
            recorded("å", "KeyA", Modifiers { alt, ..none }).as_deref(),
            Some("alt+a")
        );
        assert_eq!(
            recorded("!", "Digit1", Modifiers { shift, cmd, ..none }).as_deref(),
            Some("shift+cmd+1")
        );
        assert_eq!(
            recorded("≠", "Equal", Modifiers { alt, ..none }).as_deref(),
            Some("alt+=")
        );
        assert_eq!(
            recorded(" ", "Space", Modifiers { alt, ..none }).as_deref(),
            Some("alt+space")
        );
        assert_eq!(
            recorded("ArrowUp", "ArrowUp", Modifiers { cmd, ..none }).as_deref(),
            Some("cmd+arrowup")
        );
    }

    #[test]
    fn only_function_keys_stand_alone() {
        let none = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..none
        };
        assert_eq!(recorded("F6", "F6", none).as_deref(), Some("f6"));
        assert_eq!(recorded("a", "KeyA", none), None);
        assert_eq!(recorded("A", "KeyA", shift), None);
        assert_eq!(recorded("Meta", "MetaLeft", none), None);
        assert_eq!(recorded("Shift", "ShiftLeft", shift), None);
    }
}
