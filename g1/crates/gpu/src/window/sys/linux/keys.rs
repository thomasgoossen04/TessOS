//! Linux evdev scancodes to `Key`. X11 keycodes are the same numbers plus 8.

use crate::window::Key;

pub(crate) fn key_from_evdev(code: u32) -> Key {
    match code {
        1 => Key::Escape,
        2 => Key::Num1,
        3 => Key::Num2,
        4 => Key::Num3,
        5 => Key::Num4,
        6 => Key::Num5,
        7 => Key::Num6,
        8 => Key::Num7,
        9 => Key::Num8,
        10 => Key::Num9,
        11 => Key::Num0,
        12 => Key::Minus,
        13 => Key::Equal,
        26 => Key::LeftBracket,
        27 => Key::RightBracket,
        39 => Key::Semicolon,
        40 => Key::Quote,
        41 => Key::Backquote,
        43 => Key::Backslash,
        51 => Key::Comma,
        52 => Key::Period,
        53 => Key::Slash,
        14 => Key::Backspace,
        15 => Key::Tab,
        16 => Key::Q,
        17 => Key::W,
        18 => Key::E,
        19 => Key::R,
        20 => Key::T,
        21 => Key::Y,
        22 => Key::U,
        23 => Key::I,
        24 => Key::O,
        25 => Key::P,
        28 => Key::Enter,
        29 => Key::LeftCtrl,
        30 => Key::A,
        31 => Key::S,
        32 => Key::D,
        33 => Key::F,
        34 => Key::G,
        35 => Key::H,
        36 => Key::J,
        37 => Key::K,
        38 => Key::L,
        42 => Key::LeftShift,
        44 => Key::Z,
        45 => Key::X,
        46 => Key::C,
        47 => Key::V,
        48 => Key::B,
        49 => Key::N,
        50 => Key::M,
        54 => Key::RightShift,
        56 => Key::LeftAlt,
        57 => Key::Space,
        59 => Key::F1,
        60 => Key::F2,
        61 => Key::F3,
        62 => Key::F4,
        63 => Key::F5,
        64 => Key::F6,
        65 => Key::F7,
        66 => Key::F8,
        67 => Key::F9,
        68 => Key::F10,
        87 => Key::F11,
        88 => Key::F12,
        97 => Key::RightCtrl,
        96 => Key::Enter,
        100 => Key::RightAlt,
        102 => Key::Home,
        103 => Key::Up,
        104 => Key::PageUp,
        105 => Key::Left,
        106 => Key::Right,
        107 => Key::End,
        108 => Key::Down,
        109 => Key::PageDown,
        110 => Key::Insert,
        111 => Key::Delete,
        125 => Key::LeftSuper,
        126 => Key::RightSuper,
        _ => Key::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_keys() {
        assert_eq!(key_from_evdev(30), Key::A);
        assert_eq!(key_from_evdev(57), Key::Space);
        assert_eq!(key_from_evdev(1), Key::Escape);
        assert_eq!(key_from_evdev(9999), Key::Unknown);
    }
}
