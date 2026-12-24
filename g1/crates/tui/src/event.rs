//! Keys, pastes and resizes, and decoding them from the bytes a terminal sends.

use crate::Size;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Key(KeyEvent),
    /// Text pasted in one piece, on terminals with bracketed paste.
    Paste(String),
    /// The screen changed size; draw again.
    Resize(Size),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Tab,
    /// Shift+Tab.
    BackTab,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// A function key, from 1 to 12.
    F(u8),
}

/// The keys held along. A terminal reports only some combinations: Shift is part of the character,
/// and the Linux console sends arrows without any.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: Modifiers,
}

impl KeyEvent {
    pub fn is_ctrl(&self, c: char) -> bool {
        self.modifiers.ctrl && self.code == KeyCode::Char(c)
    }
}

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// The bytes read from the terminal that don't make an event yet.
#[derive(Default)]
pub(crate) struct Decoder {
    pub(crate) pending: Vec<u8>,
}

enum Parsed {
    /// An event, or `None` for a sequence without meaning here, and the bytes it took.
    Done(Option<Event>, usize),
    Incomplete,
}

impl Decoder {
    pub(crate) fn is_pasting(&self) -> bool {
        self.pending.starts_with(PASTE_START)
    }

    /// The next event that is complete.
    pub(crate) fn next(&mut self) -> Option<Event> {
        while !self.pending.is_empty() {
            let Parsed::Done(event, len) = parse(&self.pending) else {
                break;
            };
            self.pending.drain(..len);
            if event.is_some() {
                return event;
            }
        }
        None
    }

    /// Reads an unfinished sequence as typed keys, once nothing more is coming: a lone escape byte
    /// is the Esc key.
    pub(crate) fn flush(&mut self) -> Option<Event> {
        if self.is_pasting() {
            let text = paste(&self.pending[PASTE_START.len()..]);
            self.pending.clear();
            return Some(text);
        }
        let (event, len) = match self.pending[..] {
            [] => return None,
            [0x1b] => (Some(key(KeyCode::Esc)), 1),
            [0x1b, second, ..] => (Some(alt(key(KeyCode::Char(char::from(second))))), 2),
            _ => (None, 1),
        };
        self.pending.drain(..len);
        event.or_else(|| self.next())
    }
}

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent {
        code,
        modifiers: Modifiers::default(),
    })
}

fn ctrl(c: char) -> Event {
    Event::Key(KeyEvent {
        code: KeyCode::Char(c),
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    })
}

fn alt(mut event: Event) -> Event {
    if let Event::Key(key) = &mut event {
        key.modifiers.alt = true;
    }
    event
}

fn paste(bytes: &[u8]) -> Event {
    let text = String::from_utf8_lossy(bytes);
    Event::Paste(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn parse(bytes: &[u8]) -> Parsed {
    let code = match bytes[0] {
        0x1b => return escape(bytes),
        b'\r' => KeyCode::Enter,
        b'\t' => KeyCode::Tab,
        0x7f | 0x08 => KeyCode::Backspace,
        0 => return Parsed::Done(Some(ctrl(' ')), 1),
        b @ 1..=26 => return Parsed::Done(Some(ctrl(char::from(b'a' + b - 1))), 1),
        b @ 28..=31 => return Parsed::Done(Some(ctrl(char::from(b'4' + b - 28))), 1),
        first => return utf8(first, bytes),
    };
    Parsed::Done(Some(key(code)), 1)
}

fn utf8(first: u8, bytes: &[u8]) -> Parsed {
    let len = match first {
        0x00..0x80 => 1,
        0xc2..0xe0 => 2,
        0xe0..0xf0 => 3,
        0xf0..0xf5 => 4,
        _ => return Parsed::Done(None, 1),
    };
    let Some(char_bytes) = bytes.get(..len) else {
        return Parsed::Incomplete;
    };
    match std::str::from_utf8(char_bytes)
        .ok()
        .and_then(|s| s.chars().next())
    {
        Some(c) => Parsed::Done(Some(key(KeyCode::Char(c))), len),
        None => Parsed::Done(None, 1),
    }
}

fn escape(bytes: &[u8]) -> Parsed {
    match bytes.get(1) {
        None => Parsed::Incomplete,
        Some(b'[') => csi(bytes),
        Some(b'O') => match bytes.get(2) {
            None => Parsed::Incomplete,
            Some(&last) => Parsed::Done(final_key(last).map(key), 3),
        },
        Some(0x1b) => Parsed::Done(Some(key(KeyCode::Esc)), 1),
        Some(_) => match parse(&bytes[1..]) {
            Parsed::Done(event, len) => Parsed::Done(event.map(alt), len + 1),
            Parsed::Incomplete => Parsed::Incomplete,
        },
    }
}

/// The keys that `ESC O x` and `ESC [ x` name by their last byte.
fn final_key(last: u8) -> Option<KeyCode> {
    Some(match last {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P'..=b'S' => KeyCode::F(last - b'P' + 1),
        _ => return None,
    })
}

fn csi(bytes: &[u8]) -> Parsed {
    // The Linux console sends `ESC [ [ A` to `ESC [ [ E` for F1 to F5.
    if bytes.get(2) == Some(&b'[') {
        return match bytes.get(3) {
            None => Parsed::Incomplete,
            Some(&last @ b'A'..=b'E') => Parsed::Done(Some(key(KeyCode::F(last - b'A' + 1))), 4),
            Some(_) => Parsed::Done(None, 4),
        };
    }
    let Some(end) = bytes[2..].iter().position(|b| (0x40..=0x7e).contains(b)) else {
        return if bytes.len() < 32 {
            Parsed::Incomplete
        } else {
            Parsed::Done(None, bytes.len())
        };
    };
    let (params, last) = (&bytes[2..2 + end], bytes[2 + end]);
    let len = end + 3;
    let mut numbers = params.split(|&b| b == b';').map(|n| {
        std::str::from_utf8(n)
            .ok()
            .and_then(|n| n.parse::<u16>().ok())
    });
    let number = numbers.next().flatten().unwrap_or(1);
    let held = numbers.next().flatten().unwrap_or(1).saturating_sub(1);
    let code = match (last, number) {
        (b'~', 200) => {
            let body = &bytes[len..];
            return match body.windows(PASTE_END.len()).position(|w| w == PASTE_END) {
                Some(at) => Parsed::Done(Some(paste(&body[..at])), len + at + PASTE_END.len()),
                None => Parsed::Incomplete,
            };
        }
        (b'~', 1 | 7) => Some(KeyCode::Home),
        (b'~', 4 | 8) => Some(KeyCode::End),
        (b'~', 2) => Some(KeyCode::Insert),
        (b'~', 3) => Some(KeyCode::Delete),
        (b'~', 5) => Some(KeyCode::PageUp),
        (b'~', 6) => Some(KeyCode::PageDown),
        (b'~', 11..=15) => Some(KeyCode::F((number - 10) as u8)),
        (b'~', 17..=21) => Some(KeyCode::F((number - 11) as u8)),
        (b'~', 23..=24) => Some(KeyCode::F((number - 12) as u8)),
        (b'Z', _) => Some(KeyCode::BackTab),
        (b'~', _) => None,
        _ => final_key(last),
    };
    let event = code.map(|code| {
        let modifiers = Modifiers {
            shift: held & 1 != 0,
            alt: held & 2 != 0,
            ctrl: held & 4 != 0,
        };
        Event::Key(KeyEvent { code, modifiers })
    });
    Parsed::Done(event, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Event> {
        let mut decoder = Decoder {
            pending: bytes.to_vec(),
        };
        let mut events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        events.extend(std::iter::from_fn(|| decoder.flush()));
        events
    }

    #[test]
    fn linux_console_and_xterm_keys_decode() {
        use KeyCode::*;
        let codes = |bytes| {
            let events = decode(bytes).into_iter();
            events
                .map(|e| match e {
                    Event::Key(k) => k.code,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(codes(b"a\r\x7f\t"), [Char('a'), Enter, Backspace, Tab]);
        assert_eq!(codes(b"\x1b[[A\x1bOQ\x1b[17~"), [F(1), F(2), F(6)]);
        assert_eq!(
            codes(b"\x1b[A\x1b[5~\x1b[3~\x1b[Z"),
            [Up, PageUp, Delete, BackTab]
        );
        assert_eq!(codes("é日".as_bytes()), [Char('é'), Char('日')]);
        assert_eq!(codes(b"\x1b[?1;2c\x1b"), [Esc]);
        assert_eq!(codes(b"\x1b\x1b"), [Esc, Esc]);
    }

    #[test]
    fn modifiers_and_pastes_decode() {
        assert_eq!(decode(b"\x03"), [ctrl('c')]);
        assert_eq!(decode(b"\x1b\r"), [alt(key(KeyCode::Enter))]);
        assert_eq!(decode(b"\x1b["), [alt(key(KeyCode::Char('[')))]);
        let Event::Key(right) = decode(b"\x1b[1;5C")[0].clone() else {
            panic!("not a key");
        };
        assert!(right.modifiers.ctrl && right.code == KeyCode::Right);
        assert_eq!(
            decode(b"\x1b[200~a\r\nb\x1b[A\x1b[201~"),
            [Event::Paste("a\nb\x1b[A".into())]
        );
    }
}
