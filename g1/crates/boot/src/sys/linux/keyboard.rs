//! Turns evdev key codes into the events `Ui` takes: keys by position, text through the keymap and
//! key repeat. Typed text goes nowhere but into those events.

use std::time::{Duration, Instant};

use g1_ui::{InputEvent, Key};

use super::xkb::Xkb;

pub(super) struct Keyboard {
    xkb: Xkb,
    /// Held keys and what their press was reported as.
    held: Vec<(u16, Option<Key>)>,
    repeating: Option<(u16, Instant)>,
    delay: Duration,
    interval: Duration,
}

/// Modifiers by what the keymap makes of them, so options such as `ctrl:nocaps` apply.
fn modifier(symbol: u32) -> Option<Key> {
    match symbol {
        0xffe1 | 0xffe2 => Some(Key::Shift),
        0xffe3 | 0xffe4 => Some(Key::Ctrl),
        0xffe9 | 0xffea => Some(Key::Alt),
        0xffeb | 0xffec => Some(Key::Meta),
        _ => None,
    }
}

/// The key at evdev `code`, named by its position on a US keyboard.
fn key_at(code: u16) -> Option<Key> {
    use Key::*;
    const DIGITS: [Key; 10] = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0];
    const TOP: [Key; 10] = [Q, W, E, R, T, Y, U, I, O, P];
    const HOME_ROW: [Key; 9] = [A, S, D, F, G, H, J, K, L];
    const BOTTOM: [Key; 10] = [Z, X, C, V, B, N, M, Comma, Period, Slash];
    const FUNCTION: [Key; 10] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10];
    let at = |from: u16| usize::from(code - from);
    Some(match code {
        1 => Escape,
        2..=11 => DIGITS[at(2)],
        12 => Minus,
        13 => Equal,
        14 => Backspace,
        15 => Tab,
        16..=25 => TOP[at(16)],
        26 => LeftBracket,
        27 => RightBracket,
        28 | 96 => Enter,
        30..=38 => HOME_ROW[at(30)],
        39 => Semicolon,
        40 => Quote,
        41 => Backquote,
        43 => Backslash,
        44..=53 => BOTTOM[at(44)],
        57 => Space,
        59..=68 => FUNCTION[at(59)],
        87 => F11,
        88 => F12,
        102 => Home,
        103 => Up,
        104 => PageUp,
        105 => Left,
        106 => Right,
        107 => End,
        108 => Down,
        109 => PageDown,
        110 => Insert,
        111 => Delete,
        _ => return None,
    })
}

/// What a keypad key does while it types no digit.
fn keypad(code: u16) -> Option<Key> {
    Some(match code {
        71 => Key::Home,
        72 => Key::Up,
        73 => Key::PageUp,
        75 => Key::Left,
        77 => Key::Right,
        79 => Key::End,
        80 => Key::Down,
        81 => Key::PageDown,
        82 => Key::Insert,
        83 => Key::Delete,
        _ => return None,
    })
}

impl Keyboard {
    pub(super) fn new(xkb: Xkb, delay: Duration, interval: Duration) -> Keyboard {
        Keyboard {
            xkb,
            held: Vec::new(),
            repeating: None,
            delay,
            interval: interval.max(Duration::from_millis(1)),
        }
    }

    /// A key went down. A key already held, as on a second keyboard, is left alone.
    pub(super) fn press(&mut self, code: u16, now: Instant, out: &mut Vec<InputEvent>) {
        if self.held.iter().any(|&(held, _)| held == code) {
            return;
        }
        let key = self.emit(code, false, out);
        self.held.push((code, key));
        self.xkb.update(code, true);
        // Enter and Escape act once however long they are held.
        if self.xkb.repeats(code) && !matches!(key, Some(Key::Enter | Key::Escape)) {
            self.repeating = Some((code, now + self.delay));
        }
    }

    /// A key went up. One that was never seen going down is left alone.
    pub(super) fn release(&mut self, code: u16, out: &mut Vec<InputEvent>) {
        let Some(at) = self.held.iter().position(|&(held, _)| held == code) else {
            return;
        };
        let (_, key) = self.held.remove(at);
        self.xkb.update(code, false);
        if self.repeating.is_some_and(|(held, _)| held == code) {
            self.repeating = None;
        }
        if let Some(key) = key
            && !self.held.iter().any(|&(_, other)| other == Some(key))
        {
            out.push(InputEvent::KeyUp(key));
        }
    }

    /// Lets every key go, for when releases may have been missed.
    pub(super) fn release_all(&mut self, out: &mut Vec<InputEvent>) {
        while let Some(&(code, _)) = self.held.last() {
            self.release(code, out);
        }
    }

    pub(super) fn next_repeat(&self) -> Option<Instant> {
        self.repeating.map(|(_, at)| at)
    }

    /// Types the held key again when its time has come.
    pub(super) fn repeat(&mut self, now: Instant, out: &mut Vec<InputEvent>) {
        if let Some((code, at)) = self.repeating
            && now >= at
        {
            self.emit(code, true, out);
            // From now, so a slow frame is not followed by a burst.
            self.repeating = Some((code, now + self.interval));
        }
    }

    pub(super) fn lights(&self) -> (bool, bool) {
        self.xkb.lights()
    }

    /// The events of one press or repeat: the key, then its text.
    fn emit(&mut self, code: u16, repeat: bool, out: &mut Vec<InputEvent>) -> Option<Key> {
        let symbol = self.xkb.symbol(code);
        if let Some(key) = modifier(symbol) {
            out.push(InputEvent::KeyDown { key, repeat });
            return Some(key);
        }
        let text = self.xkb.text(code);
        let mut key = key_at(code);
        if text.is_none() {
            key = key.or_else(|| keypad(code));
        }
        if let Some(key) = key {
            out.push(InputEvent::KeyDown { key, repeat });
        }
        if let Some(text) = text {
            out.push(InputEvent::Text(text));
        }
        key
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::Keymap;

    const Q: u16 = 16;
    const W: u16 = 17;
    const E: u16 = 18;
    const Y: u16 = 21;
    const A: u16 = 30;
    const Z: u16 = 44;
    const M: u16 = 50;
    const SEMICOLON: u16 = 39;
    const APOSTROPHE: u16 = 40;
    const TWO: u16 = 3;
    const SHIFT: u16 = 42;
    const CTRL: u16 = 29;
    const ALT: u16 = 56;
    const ALTGR: u16 = 100;
    const CAPS: u16 = 58;
    const ENTER: u16 = 28;
    const BACKSPACE: u16 = 14;

    const COMPOSE: &str = "/usr/share/X11/locale/en_US.UTF-8/Compose";

    /// A keyboard with `layout`, or None where libxkbcommon or its data is not installed.
    #[allow(clippy::print_stderr)]
    fn keyboard(layout: &str, variant: &str) -> Option<Keyboard> {
        if !Path::new(COMPOSE).exists() {
            eprintln!("skipped: no XKB data");
            return None;
        }
        let xkb = Xkb::new(&Keymap::new(layout, variant), Path::new(COMPOSE))
            .expect("the keymap compiles");
        let (delay, interval) = (Duration::from_millis(600), Duration::from_millis(40));
        Some(Keyboard::new(xkb, delay, interval))
    }

    /// The text typed by pressing each chord's keys in order and releasing them.
    fn typed(keyboard: &mut Keyboard, chords: &[&[u16]]) -> String {
        let mut events = Vec::new();
        for chord in chords {
            for &code in *chord {
                keyboard.press(code, Instant::now(), &mut events);
            }
            for &code in chord.iter().rev() {
                keyboard.release(code, &mut events);
            }
        }
        events
            .iter()
            .filter_map(|event| match event {
                InputEvent::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn us_types_shifted_and_locked_letters() {
        let Some(mut k) = keyboard("us", "") else {
            return;
        };
        assert_eq!(
            typed(&mut k, &[&[Q], &[SHIFT, Y], &[Z], &[SHIFT, TWO]]),
            "qYz@"
        );
        assert_eq!(typed(&mut k, &[&[CAPS], &[A], &[SHIFT, A]]), "Aa");
        assert!(k.lights().0);
        assert_eq!(typed(&mut k, &[&[CAPS], &[A]]), "a");
        assert_eq!(
            typed(&mut k, &[&[CTRL, A], &[ALT, A], &[ENTER], &[BACKSPACE]]),
            ""
        );
    }

    #[test]
    fn german_swaps_y_and_z_and_has_altgr() {
        let Some(mut k) = keyboard("de", "") else {
            return;
        };
        assert_eq!(typed(&mut k, &[&[Y], &[Z], &[SEMICOLON]]), "zyö");
        assert_eq!(typed(&mut k, &[&[ALTGR, Q], &[ALTGR, E]]), "@€");
        assert_eq!(typed(&mut k, &[&[SHIFT, TWO]]), "\"");
    }

    #[test]
    fn french_is_azerty() {
        let Some(mut k) = keyboard("fr", "") else {
            return;
        };
        assert_eq!(
            typed(&mut k, &[&[Q], &[W], &[A], &[Z], &[SEMICOLON]]),
            "azqwm"
        );
        assert_eq!(typed(&mut k, &[&[TWO], &[SHIFT, TWO], &[ALTGR, 11]]), "é2@");
        assert_eq!(typed(&mut k, &[&[M]]), ",");
    }

    #[test]
    fn variants_change_the_layout_and_dead_keys_compose() {
        let Some(mut k) = keyboard("us", "intl") else {
            return;
        };
        assert_eq!(typed(&mut k, &[&[APOSTROPHE], &[E]]), "é");
        assert_eq!(typed(&mut k, &[&[ALTGR, Y]]), "ü");
        let Some(mut dvorak) = keyboard("us", "dvorak") else {
            return;
        };
        assert_eq!(typed(&mut dvorak, &[&[Q], &[W], &[E]]), "',.");
        let Some(mut plain) = keyboard("de", "nodeadkeys") else {
            return;
        };
        assert_eq!(typed(&mut plain, &[&[41]]), "^");
    }

    #[test]
    fn unknown_layouts_are_errors() {
        if keyboard("us", "").is_none() {
            return;
        }
        let result = Xkb::new(&Keymap::new("nowhere", ""), Path::new(COMPOSE));
        assert!(matches!(result, Err(crate::Error::Keymap { .. })));
    }

    #[test]
    fn held_keys_repeat_until_released_but_enter_does_not() {
        let Some(mut k) = keyboard("us", "") else {
            return;
        };
        let start = Instant::now();
        let mut events = Vec::new();
        k.press(A, start, &mut events);
        k.repeat(start + Duration::from_millis(599), &mut events);
        assert_eq!(events.len(), 2);
        k.repeat(start + Duration::from_millis(600), &mut events);
        assert_eq!(
            events[2..],
            [
                InputEvent::KeyDown {
                    key: Key::A,
                    repeat: true
                },
                InputEvent::Text("a".into())
            ]
        );
        k.release(A, &mut events);
        assert_eq!(k.next_repeat(), None);
        k.press(ENTER, start, &mut events);
        assert_eq!(k.next_repeat(), None);
    }

    #[test]
    fn releasing_all_keys_clears_modifiers_and_stray_releases_are_ignored() {
        let Some(mut k) = keyboard("us", "") else {
            return;
        };
        let mut events = Vec::new();
        k.release(ENTER, &mut events);
        assert!(events.is_empty());
        k.press(SHIFT, Instant::now(), &mut events);
        k.release_all(&mut events);
        assert_eq!(events.last(), Some(&InputEvent::KeyUp(Key::Shift)));
        assert_eq!(typed(&mut k, &[&[A]]), "a");
    }
}
