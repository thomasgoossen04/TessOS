//! What the browser calls keys and mouse buttons.

use crate::event::{Key, MouseButton};

/// The key a `KeyboardEvent.code` names.
pub(super) fn key_of_code(code: &str) -> Option<Key> {
    let name = match code {
        "ShiftLeft" | "ShiftRight" => return Some(Key::Shift),
        "ControlLeft" | "ControlRight" => return Some(Key::Ctrl),
        "AltLeft" | "AltRight" => return Some(Key::Alt),
        "MetaLeft" | "MetaRight" => return Some(Key::Meta),
        "NumpadEnter" => "enter",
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
        _ => ["Key", "Digit", "Arrow"]
            .iter()
            .find_map(|prefix| code.strip_prefix(prefix))
            .unwrap_or(code),
    };
    Key::from_name(name)
}

/// The button a `MouseEvent.button` names.
pub(super) fn button_of(button: u32) -> Option<MouseButton> {
    match button {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Middle),
        2 => Some(MouseButton::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_name_keys_by_their_position() {
        for (code, key) in [
            ("KeyA", Key::A),
            ("Digit7", Key::Num7),
            ("ArrowLeft", Key::Left),
            ("PageDown", Key::PageDown),
            ("Escape", Key::Escape),
            ("F12", Key::F12),
            ("Slash", Key::Slash),
            ("ControlRight", Key::Ctrl),
            ("NumpadEnter", Key::Enter),
        ] {
            assert_eq!(key_of_code(code), Some(key), "{code}");
        }
        for code in ["", "AudioVolumeUp", "Numpad4", "IntlBackslash"] {
            assert_eq!(key_of_code(code), None, "{code}");
        }
    }

    #[test]
    fn buttons_follow_the_browsers_order() {
        assert_eq!(button_of(1), Some(MouseButton::Middle));
        assert_eq!(button_of(2), Some(MouseButton::Right));
        assert_eq!(button_of(3), None);
    }
}
