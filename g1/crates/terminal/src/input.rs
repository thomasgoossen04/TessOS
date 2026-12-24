//! Keys as the program reads them: `g1-ui` keys and modifiers through libghostty-vt's encoder,
//! which follows the modes the program set, including the Kitty keyboard protocol.

use g1_ui::{Key, Modifiers};

use crate::emulator::Emulator;
use crate::ffi;

pub(crate) fn mods(m: Modifiers) -> u16 {
    u16::from(m.shift) | u16::from(m.ctrl) << 1 | u16::from(m.alt) << 2 | u16::from(m.meta) << 3
}

/// The `GhosttyKey` of `key`, and the character it types unshifted on a US keyboard.
fn code(key: Key) -> (i32, Option<char>) {
    use Key as K;
    const LETTERS: [Key; 26] = [
        K::A,
        K::B,
        K::C,
        K::D,
        K::E,
        K::F,
        K::G,
        K::H,
        K::I,
        K::J,
        K::K,
        K::L,
        K::M,
        K::N,
        K::O,
        K::P,
        K::Q,
        K::R,
        K::S,
        K::T,
        K::U,
        K::V,
        K::W,
        K::X,
        K::Y,
        K::Z,
    ];
    const DIGITS: [Key; 10] = [
        K::Num0,
        K::Num1,
        K::Num2,
        K::Num3,
        K::Num4,
        K::Num5,
        K::Num6,
        K::Num7,
        K::Num8,
        K::Num9,
    ];
    const FUNCTIONS: [Key; 12] = [
        K::F1,
        K::F2,
        K::F3,
        K::F4,
        K::F5,
        K::F6,
        K::F7,
        K::F8,
        K::F9,
        K::F10,
        K::F11,
        K::F12,
    ];
    if let Some(i) = LETTERS.iter().position(|&k| k == key) {
        return (20 + i as i32, Some(char::from(b'a' + i as u8)));
    }
    if let Some(i) = DIGITS.iter().position(|&k| k == key) {
        return (6 + i as i32, Some(char::from(b'0' + i as u8)));
    }
    if let Some(i) = FUNCTIONS.iter().position(|&k| k == key) {
        return (121 + i as i32, None);
    }
    match key {
        K::Backquote => (1, Some('`')),
        K::Backslash => (2, Some('\\')),
        K::LeftBracket => (3, Some('[')),
        K::RightBracket => (4, Some(']')),
        K::Comma => (5, Some(',')),
        K::Equal => (16, Some('=')),
        K::Minus => (46, Some('-')),
        K::Period => (47, Some('.')),
        K::Quote => (48, Some('\'')),
        K::Semicolon => (49, Some(';')),
        K::Slash => (50, Some('/')),
        K::Alt => (51, None),
        K::Backspace => (53, None),
        K::Ctrl => (56, None),
        K::Enter => (58, None),
        K::Meta => (59, None),
        K::Shift => (61, None),
        K::Space => (63, Some(' ')),
        K::Tab => (64, None),
        K::Delete => (68, None),
        K::End => (69, None),
        K::Home => (71, None),
        K::Insert => (72, None),
        K::PageDown => (73, None),
        K::PageUp => (74, None),
        K::Down => (75, None),
        K::Left => (76, None),
        K::Right => (77, None),
        K::Up => (78, None),
        K::Escape => (120, None),
        _ => (0, None),
    }
}

/// Whether `key` normally types a character, which then arrives as text.
pub(crate) fn types_text(key: Key) -> bool {
    code(key).1.is_some()
}

impl Emulator {
    /// The bytes for a key press or repeat. `text` is what the keyboard layout typed with it;
    /// `key` is `None` for text from no key, such as a composed character.
    pub fn key(
        &mut self,
        key: Option<Key>,
        modifiers: Modifiers,
        text: Option<&str>,
        repeat: bool,
    ) -> Vec<u8> {
        let (code, unshifted) = key.map_or((0, None), code);
        let mut modifiers = modifiers;
        // AltGr reports as Alt: a character the key doesn't have by itself came from the layout.
        if let (Some(text), Some(plain)) = (text, unshifted)
            && modifiers.alt
            && !text.eq_ignore_ascii_case(plain.encode_utf8(&mut [0; 4]))
            && !text.is_ascii()
        {
            modifiers.alt = false;
        }
        let mut utf8 = text.map(str::to_owned).unwrap_or_default();
        // Control combinations type nothing, but the encoder works from the key's character.
        if utf8.is_empty()
            && let Some(plain) = unshifted
        {
            utf8.push(plain);
        }
        let shifted = text.is_some_and(|t| t.chars().next() != unshifted);
        let consumed = u16::from(modifiers.shift && shifted);
        let api = self.api;
        let mut out = vec![0u8; 128];
        let mut written = 0;
        // SAFETY: the handles are live, `utf8` outlives the encode call that reads it, and `out`
        // has the length passed.
        let code = unsafe {
            (api.key_encoder_from_terminal)(self.key_encoder, self.terminal);
            (api.key_event_action)(self.key_event, if repeat { 2 } else { 1 });
            (api.key_event_key)(self.key_event, code);
            (api.key_event_mods)(self.key_event, mods(modifiers));
            (api.key_event_consumed)(self.key_event, consumed);
            (api.key_event_unshifted)(self.key_event, unshifted.map_or(0, u32::from));
            (api.key_event_utf8)(
                self.key_event,
                ffi::Str {
                    ptr: utf8.as_ptr(),
                    len: utf8.len(),
                },
            );
            let mut code = (api.key_encoder_encode)(
                self.key_encoder,
                self.key_event,
                out.as_mut_ptr(),
                out.len(),
                &mut written,
            );
            if code != ffi::SUCCESS && written > out.len() {
                out.resize(written, 0);
                code = (api.key_encoder_encode)(
                    self.key_encoder,
                    self.key_event,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut written,
                );
            }
            code
        };
        if code != ffi::SUCCESS {
            return Vec::new();
        }
        out.truncate(written);
        out
    }
}
