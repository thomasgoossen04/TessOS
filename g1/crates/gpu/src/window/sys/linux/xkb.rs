//! Keyboard layouts on Wayland: `libxkbcommon`, loaded at runtime, turns the compositor's keymap
//! and modifier state into the text a key types and says which keys repeat.

use std::ffi::{c_char, c_int, c_void};

use crate::sys::Library;

unsafe extern "C" {
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        off: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

const PROT_READ: c_int = 1;
const MAP_PRIVATE: c_int = 2;
const KEYMAP_FORMAT_TEXT_V1: c_int = 1;

struct Fns {
    _library: Library,
    context_new: unsafe extern "C" fn(c_int) -> *mut c_void,
    context_unref: unsafe extern "C" fn(*mut c_void),
    keymap_new_from_buffer:
        unsafe extern "C" fn(*mut c_void, *const c_char, usize, c_int, c_int) -> *mut c_void,
    keymap_unref: unsafe extern "C" fn(*mut c_void),
    keymap_key_repeats: unsafe extern "C" fn(*mut c_void, u32) -> c_int,
    state_new: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    state_unref: unsafe extern "C" fn(*mut c_void),
    state_update_mask: unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32, u32) -> c_int,
    state_key_get_utf8: unsafe extern "C" fn(*mut c_void, u32, *mut c_char, usize) -> c_int,
}

impl Fns {
    fn load() -> Option<Fns> {
        let library = Library::open(&["libxkbcommon.so.0", "libxkbcommon.so"])?;
        // SAFETY: each field has the signature of the libxkbcommon function it is loaded from.
        unsafe {
            Some(Fns {
                context_new: library.function(c"xkb_context_new")?,
                context_unref: library.function(c"xkb_context_unref")?,
                keymap_new_from_buffer: library.function(c"xkb_keymap_new_from_buffer")?,
                keymap_unref: library.function(c"xkb_keymap_unref")?,
                keymap_key_repeats: library.function(c"xkb_keymap_key_repeats")?,
                state_new: library.function(c"xkb_state_new")?,
                state_unref: library.function(c"xkb_state_unref")?,
                state_update_mask: library.function(c"xkb_state_update_mask")?,
                state_key_get_utf8: library.function(c"xkb_state_key_get_utf8")?,
                _library: library,
            })
        }
    }
}

/// A compiled keymap and the keyboard's state in it.
pub(super) struct Keyboard {
    fns: Fns,
    context: *mut c_void,
    keymap: *mut c_void,
    state: *mut c_void,
}

impl Keyboard {
    /// Compiles the keymap the compositor shared through `fd`. None when libxkbcommon is missing
    /// or the keymap can't be read.
    pub(super) fn from_fd(fd: c_int, size: u32) -> Option<Keyboard> {
        let fns = Fns::load()?;
        let size = size as usize;
        // SAFETY: the compositor shares a read-only keymap of `size` bytes through `fd`.
        let map = unsafe { mmap(std::ptr::null_mut(), size, PROT_READ, MAP_PRIVATE, fd, 0) };
        if map as isize == -1 {
            return None;
        }
        // SAFETY: `map` holds `size` bytes ending in a NUL, which the length leaves out.
        let (context, keymap) = unsafe {
            let context = (fns.context_new)(0);
            let keymap = if context.is_null() {
                std::ptr::null_mut()
            } else {
                (fns.keymap_new_from_buffer)(
                    context,
                    map.cast(),
                    size.saturating_sub(1),
                    KEYMAP_FORMAT_TEXT_V1,
                    0,
                )
            };
            munmap(map, size);
            (context, keymap)
        };
        // SAFETY: `keymap` is checked before use; every object is released once.
        unsafe {
            let state = if keymap.is_null() {
                std::ptr::null_mut()
            } else {
                (fns.state_new)(keymap)
            };
            if state.is_null() {
                if !keymap.is_null() {
                    (fns.keymap_unref)(keymap);
                }
                if !context.is_null() {
                    (fns.context_unref)(context);
                }
                return None;
            }
            Some(Keyboard {
                fns,
                context,
                keymap,
                state,
            })
        }
    }

    pub(super) fn update_modifiers(
        &mut self,
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    ) {
        // SAFETY: `state` is live.
        unsafe {
            (self.fns.state_update_mask)(self.state, depressed, latched, locked, 0, 0, group)
        };
    }

    /// The text key `scancode` (an evdev code) types now, without control characters.
    pub(super) fn text(&self, scancode: u32) -> Option<String> {
        let mut buffer = [0u8; 64];
        // SAFETY: the buffer's size is passed; xkb keycodes are evdev codes plus 8.
        let written = unsafe {
            (self.fns.state_key_get_utf8)(
                self.state,
                scancode + 8,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
            )
        };
        let written = usize::try_from(written).ok()?.min(buffer.len() - 1);
        let text = std::str::from_utf8(&buffer[..written]).ok()?;
        printable(text)
    }

    pub(super) fn repeats(&self, scancode: u32) -> bool {
        // SAFETY: `keymap` is live.
        unsafe { (self.fns.keymap_key_repeats)(self.keymap, scancode + 8) != 0 }
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        // SAFETY: the objects were created by `from_fd` and are released once.
        unsafe {
            (self.fns.state_unref)(self.state);
            (self.fns.keymap_unref)(self.keymap);
            (self.fns.context_unref)(self.context);
        }
    }
}

/// `text` when it is non-empty and has no control characters.
pub(super) fn printable(text: &str) -> Option<String> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    Some(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_rejects_control_characters() {
        assert_eq!(printable("a"), Some("a".into()));
        assert_eq!(printable("é"), Some("é".into()));
        assert_eq!(printable("\u{1}"), None);
        assert_eq!(printable("\r"), None);
        assert_eq!(printable(""), None);
    }
}
