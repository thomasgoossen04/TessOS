//! Dead keys and the Compose key: `libxkbcommon`'s compose table for the user's locale turns a
//! sequence such as `~` `a` into `ã`.

use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr::null_mut;

use crate::sys::Library;

const COMPOSING: c_int = 1;
const COMPOSED: c_int = 2;

const MULTI_KEY: u32 = 0xff20;
/// Shift, Control, the locks, Meta, Alt, Super and Hyper; and the ISO levels, such as AltGr.
const MODIFIERS: [std::ops::RangeInclusive<u32>; 2] = [0xffe1..=0xffee, 0xfe01..=0xfe13];
const DEAD_KEYS: std::ops::Range<u32> = 0xfe50..0xfea0;

/// What a key does in a compose sequence.
#[derive(Debug, PartialEq)]
pub(super) enum Composed {
    /// The key is not part of a sequence and types its own text.
    Own,
    /// The key started, continued or broke off a sequence and types nothing.
    Nothing,
    /// The key has no sequence with the dead key before it: this text, the dead key's own
    /// character, goes before what the key types.
    Before(String),
    Text(String),
}

struct Fns {
    _library: Library,
    context_new: unsafe extern "C" fn(c_int) -> *mut c_void,
    context_unref: unsafe extern "C" fn(*mut c_void),
    table_new: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> *mut c_void,
    table_unref: unsafe extern "C" fn(*mut c_void),
    state_new: unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_void,
    state_unref: unsafe extern "C" fn(*mut c_void),
    state_feed: unsafe extern "C" fn(*mut c_void, u32) -> c_int,
    state_reset: unsafe extern "C" fn(*mut c_void),
    state_get_status: unsafe extern "C" fn(*mut c_void) -> c_int,
    state_get_utf8: unsafe extern "C" fn(*mut c_void, *mut c_char, usize) -> c_int,
}

impl Fns {
    fn load() -> Option<Fns> {
        let library = Library::open(&["libxkbcommon.so.0", "libxkbcommon.so"])?;
        // SAFETY: each field has the signature of the libxkbcommon function it is loaded from.
        unsafe {
            Some(Fns {
                context_new: library.function(c"xkb_context_new")?,
                context_unref: library.function(c"xkb_context_unref")?,
                table_new: library.function(c"xkb_compose_table_new_from_locale")?,
                table_unref: library.function(c"xkb_compose_table_unref")?,
                state_new: library.function(c"xkb_compose_state_new")?,
                state_unref: library.function(c"xkb_compose_state_unref")?,
                state_feed: library.function(c"xkb_compose_state_feed")?,
                state_reset: library.function(c"xkb_compose_state_reset")?,
                state_get_status: library.function(c"xkb_compose_state_get_status")?,
                state_get_utf8: library.function(c"xkb_compose_state_get_utf8")?,
                _library: library,
            })
        }
    }
}

/// The compose table and the sequence in progress in it.
struct Sequence {
    fns: Fns,
    state: *mut c_void,
    /// The dead key that is all of the sequence so far.
    dead: Option<u32>,
}

// SAFETY: the state is only reached through its owner, and libxkbcommon has no thread affinity.
unsafe impl Send for Sequence {}
// SAFETY: every call takes `&mut self`.
unsafe impl Sync for Sequence {}

impl Sequence {
    /// None when libxkbcommon or its compose tables are missing.
    fn load(locale: &str) -> Option<Sequence> {
        let fns = Fns::load()?;
        let locale = CString::new(locale).ok()?;
        // SAFETY: each object is checked before use and released once; the table keeps the
        // context alive and the state keeps the table.
        let state = unsafe {
            let context = (fns.context_new)(0);
            if context.is_null() {
                return None;
            }
            let mut table = (fns.table_new)(context, locale.as_ptr(), 0);
            if table.is_null() {
                table = (fns.table_new)(context, c"en_US.UTF-8".as_ptr(), 0);
            }
            (fns.context_unref)(context);
            if table.is_null() {
                return None;
            }
            let state = (fns.state_new)(table, 0);
            (fns.table_unref)(table);
            state
        };
        (!state.is_null()).then_some(Sequence {
            fns,
            state,
            dead: None,
        })
    }

    fn composing(&self) -> bool {
        // SAFETY: `state` is live.
        unsafe { (self.fns.state_get_status)(self.state) == COMPOSING }
    }

    fn reset(&mut self) {
        self.dead = None;
        // SAFETY: `state` is live.
        unsafe { (self.fns.state_reset)(self.state) };
    }

    /// Takes the next key of a sequence, or the first.
    fn feed(&mut self, keysym: u32) -> Composed {
        let first = !self.composing();
        let dead = self.dead.take();
        match self.step(keysym) {
            Composed::Nothing if self.composing() => {
                // A modifier leaves the sequence as it was.
                self.dead = match first {
                    true => Some(keysym).filter(|keysym| DEAD_KEYS.contains(keysym)),
                    false => dead.filter(|_| MODIFIERS.iter().any(|range| range.contains(&keysym))),
                };
                Composed::Nothing
            }
            Composed::Nothing => match dead.and_then(|dead| self.alone(dead)) {
                Some(text) => Composed::Before(text),
                None => Composed::Nothing,
            },
            composed => composed,
        }
    }

    /// The character of a dead key itself, which it types with Space.
    fn alone(&mut self, dead: u32) -> Option<String> {
        self.step(dead);
        let text = match self.step(' '.into()) {
            Composed::Text(text) => Some(text),
            _ => None,
        };
        self.reset();
        text
    }

    fn step(&mut self, keysym: u32) -> Composed {
        let mut buffer = [0u8; 64];
        // SAFETY: `state` is live and the buffer's size is passed.
        let written = unsafe {
            (self.fns.state_feed)(self.state, keysym);
            match (self.fns.state_get_status)(self.state) {
                COMPOSING => return Composed::Nothing,
                COMPOSED => {
                    (self.fns.state_get_utf8)(self.state, buffer.as_mut_ptr().cast(), buffer.len())
                }
                _ => 0,
            }
        };
        self.reset();
        let written = usize::try_from(written).unwrap_or(0).min(buffer.len() - 1);
        std::str::from_utf8(&buffer[..written])
            .ok()
            .and_then(super::xkb::printable)
            .map_or(Composed::Nothing, Composed::Text)
    }
}

impl Drop for Sequence {
    fn drop(&mut self) {
        // SAFETY: `state` was created by `load` and is released once.
        unsafe { (self.fns.state_unref)(self.state) };
        self.state = null_mut();
    }
}

/// Follows the pressed keys through compose sequences. The table is loaded at the first key that
/// starts one, since reading it takes a few milliseconds.
#[derive(Default)]
pub(super) struct Compose {
    loaded: bool,
    sequence: Option<Box<Sequence>>,
}

impl Compose {
    /// Takes the keysym of a pressed key.
    pub(super) fn feed(&mut self, keysym: u32) -> Composed {
        let starts = keysym == MULTI_KEY || DEAD_KEYS.contains(&keysym);
        if starts && !self.loaded {
            self.loaded = true;
            self.sequence = Sequence::load(&locale()).map(Box::new);
        }
        match &mut self.sequence {
            Some(sequence) if starts || sequence.composing() => sequence.feed(keysym),
            _ => Composed::Own,
        }
    }

    /// Drops the sequence in progress.
    pub(super) fn reset(&mut self) {
        if let Some(sequence) = &mut self.sequence {
            sequence.reset();
        }
    }
}

/// The locale that decides how characters are typed, by the order POSIX gives the variables.
fn locale() -> String {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_else(|| "C".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEAD_TILDE: u32 = 0xfe53;
    const SHIFT: u32 = 0xffe1;

    /// None where libxkbcommon or its compose tables are not installed.
    fn compose() -> Option<Compose> {
        Some(Compose {
            loaded: true,
            sequence: Some(Box::new(Sequence::load("en_US.UTF-8")?)),
        })
    }

    fn feed(compose: &mut Compose, keysym: impl Into<u32>) -> Composed {
        compose.feed(keysym.into())
    }

    #[test]
    fn dead_keys_compose() {
        let Some(mut c) = compose() else { return };
        for (second, text) in [(u32::from(' '), "~"), (DEAD_TILDE, "~"), ('a'.into(), "ã")] {
            assert_eq!(feed(&mut c, DEAD_TILDE), Composed::Nothing);
            assert_eq!(feed(&mut c, SHIFT), Composed::Nothing);
            assert_eq!(feed(&mut c, second), Composed::Text(text.into()));
            assert_eq!(feed(&mut c, 'a'), Composed::Own);
        }
    }

    #[test]
    fn the_compose_key_starts_a_sequence() {
        let Some(mut c) = compose() else { return };
        assert_eq!(feed(&mut c, MULTI_KEY), Composed::Nothing);
        assert_eq!(feed(&mut c, '\''), Composed::Nothing);
        assert_eq!(feed(&mut c, 'e'), Composed::Text("é".into()));
    }

    #[test]
    fn a_key_without_a_sequence_follows_the_character_of_the_dead_key() {
        let Some(mut c) = compose() else { return };
        for (dead, text) in [(DEAD_TILDE, "~"), (0xfe51, "'"), (0xfe57, "\"")] {
            assert_eq!(feed(&mut c, dead), Composed::Nothing);
            assert_eq!(feed(&mut c, SHIFT), Composed::Nothing);
            assert_eq!(feed(&mut c, '/'), Composed::Before(text.into()));
            assert_eq!(feed(&mut c, '/'), Composed::Own);
        }
    }

    #[test]
    fn a_broken_off_compose_key_or_a_reset_types_nothing() {
        let Some(mut c) = compose() else { return };
        assert_eq!(feed(&mut c, MULTI_KEY), Composed::Nothing);
        assert_eq!(feed(&mut c, 0xff1b_u32), Composed::Nothing);
        assert_eq!(feed(&mut c, 'x'), Composed::Own);
        assert_eq!(feed(&mut c, DEAD_TILDE), Composed::Nothing);
        c.reset();
        assert_eq!(feed(&mut c, 'a'), Composed::Own);
    }
}
