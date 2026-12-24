//! `libxkbcommon`, loaded at runtime: a keymap compiled from names, the keyboard state in it and
//! the compose table behind dead keys.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::null_mut;

use super::ffi::Library;
use crate::{Error, Keymap};

const NAME: &str = "libxkbcommon.so.0";
const NO_ENVIRONMENT_NAMES: c_int = 1 << 1;
const MODS_EFFECTIVE: c_int = 1 << 3;
const COMPOSE_TEXT_V1: c_int = 1;
const COMPOSING: c_int = 1;
const COMPOSED: c_int = 2;
const CANCELLED: c_int = 3;

#[repr(C)]
struct RuleNames {
    rules: *const c_char,
    model: *const c_char,
    layout: *const c_char,
    variant: *const c_char,
    options: *const c_char,
}

macro_rules! functions {
    ($($field:ident = $symbol:literal: $type:ty,)*) => {
        #[derive(Clone, Copy)]
        struct Functions { $($field: $type,)* }

        impl Functions {
            fn load() -> Option<Functions> {
                let library = Library::open(c"libxkbcommon.so.0")?;
                // SAFETY: each type is the signature of the function it is loaded from.
                unsafe { Some(Functions { $($field: library.function($symbol)?,)* }) }
            }
        }
    };
}

type Pointer = *mut c_void;

functions! {
    context_new = c"xkb_context_new": unsafe extern "C" fn(c_int) -> Pointer,
    context_unref = c"xkb_context_unref": unsafe extern "C" fn(Pointer),
    keymap_new = c"xkb_keymap_new_from_names":
        unsafe extern "C" fn(Pointer, *const RuleNames, c_int) -> Pointer,
    keymap_unref = c"xkb_keymap_unref": unsafe extern "C" fn(Pointer),
    key_repeats = c"xkb_keymap_key_repeats": unsafe extern "C" fn(Pointer, u32) -> c_int,
    state_new = c"xkb_state_new": unsafe extern "C" fn(Pointer) -> Pointer,
    state_unref = c"xkb_state_unref": unsafe extern "C" fn(Pointer),
    update_key = c"xkb_state_update_key": unsafe extern "C" fn(Pointer, u32, c_int) -> c_int,
    get_utf8 = c"xkb_state_key_get_utf8":
        unsafe extern "C" fn(Pointer, u32, *mut c_char, usize) -> c_int,
    get_sym = c"xkb_state_key_get_one_sym": unsafe extern "C" fn(Pointer, u32) -> u32,
    mod_active = c"xkb_state_mod_name_is_active":
        unsafe extern "C" fn(Pointer, *const c_char, c_int) -> c_int,
    led_active = c"xkb_state_led_name_is_active":
        unsafe extern "C" fn(Pointer, *const c_char) -> c_int,
    table_new = c"xkb_compose_table_new_from_buffer":
        unsafe extern "C" fn(Pointer, *const c_char, usize, *const c_char, c_int, c_int) -> Pointer,
    table_unref = c"xkb_compose_table_unref": unsafe extern "C" fn(Pointer),
    compose_new = c"xkb_compose_state_new": unsafe extern "C" fn(Pointer, c_int) -> Pointer,
    compose_unref = c"xkb_compose_state_unref": unsafe extern "C" fn(Pointer),
    compose_feed = c"xkb_compose_state_feed": unsafe extern "C" fn(Pointer, u32) -> c_int,
    compose_status = c"xkb_compose_state_get_status": unsafe extern "C" fn(Pointer) -> c_int,
    compose_utf8 = c"xkb_compose_state_get_utf8":
        unsafe extern "C" fn(Pointer, *mut c_char, usize) -> c_int,
    compose_reset = c"xkb_compose_state_reset": unsafe extern "C" fn(Pointer),
}

/// A compiled keymap and the state of the keys in it. Every keyboard shares one, as on a desktop.
pub(super) struct Xkb {
    f: Functions,
    context: Pointer,
    keymap: Pointer,
    state: Pointer,
    table: Pointer,
    compose: Pointer,
}

/// xkb counts keys from 8 above evdev's codes.
fn keycode(code: u16) -> u32 {
    u32::from(code) + 8
}

/// The text a `get_utf8` function wrote, when it has no control characters.
fn text(written: c_int, buffer: &[u8]) -> Option<String> {
    let written = usize::try_from(written).ok()?.min(buffer.len() - 1);
    let text = std::str::from_utf8(&buffer[..written]).ok()?;
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

impl Xkb {
    pub(super) fn new(keymap: &Keymap, compose: &Path) -> Result<Xkb, Error> {
        let f = Functions::load().ok_or(Error::Library { name: NAME })?;
        let failed = || Error::Keymap {
            layout: keymap.layout.clone(),
            variant: keymap.variant.clone(),
        };
        let string = |s: &str| CString::new(s).map_err(|_| failed());
        let layout = string(&keymap.layout)?;
        let variant = string(&keymap.variant)?;
        let model = string(&keymap.model)?;
        let options = string(&keymap.options)?;
        let names = RuleNames {
            rules: c"evdev".as_ptr(),
            model: model.as_ptr(),
            layout: layout.as_ptr(),
            variant: variant.as_ptr(),
            options: options.as_ptr(),
        };
        // Built in place so `Drop` releases whatever was made when a later step fails.
        let mut xkb = Xkb {
            f,
            context: null_mut(),
            keymap: null_mut(),
            state: null_mut(),
            table: null_mut(),
            compose: null_mut(),
        };
        // SAFETY: the names are C strings that outlive the calls, and each object is checked
        // before it is used.
        unsafe {
            xkb.context = (f.context_new)(NO_ENVIRONMENT_NAMES);
            if xkb.context.is_null() {
                return Err(failed());
            }
            xkb.keymap = (f.keymap_new)(xkb.context, &names, 0);
            if xkb.keymap.is_null() {
                return Err(failed());
            }
            xkb.state = (f.state_new)(xkb.keymap);
            if xkb.state.is_null() {
                return Err(failed());
            }
            if let Ok(source) = std::fs::read(compose) {
                xkb.table = (f.table_new)(
                    xkb.context,
                    source.as_ptr().cast(),
                    source.len(),
                    c"en_US.UTF-8".as_ptr(),
                    COMPOSE_TEXT_V1,
                    0,
                );
                if !xkb.table.is_null() {
                    xkb.compose = (f.compose_new)(xkb.table, 0);
                }
            }
        }
        Ok(xkb)
    }

    /// The symbol key `code` produces now.
    pub(super) fn symbol(&self, code: u16) -> u32 {
        // SAFETY: `state` is live.
        unsafe { (self.f.get_sym)(self.state, keycode(code)) }
    }

    /// The text pressing `code` types now, taking a dead key or compose sequence in progress into
    /// account. Keys held with Ctrl, Alt or Meta type nothing.
    pub(super) fn text(&mut self, code: u16) -> Option<String> {
        if ["Control", "Mod1", "Mod4"]
            .iter()
            .any(|name| self.modifier(name))
        {
            return None;
        }
        let mut buffer = [0u8; 64];
        if !self.compose.is_null() {
            let symbol = self.symbol(code);
            // SAFETY: `compose` is live and the buffer's size is passed.
            unsafe {
                (self.f.compose_feed)(self.compose, symbol);
                match (self.f.compose_status)(self.compose) {
                    COMPOSING => return None,
                    COMPOSED => {
                        let written = (self.f.compose_utf8)(
                            self.compose,
                            buffer.as_mut_ptr().cast(),
                            buffer.len(),
                        );
                        (self.f.compose_reset)(self.compose);
                        return text(written, &buffer);
                    }
                    CANCELLED => {
                        (self.f.compose_reset)(self.compose);
                        return None;
                    }
                    _ => {}
                }
            }
        }
        // SAFETY: `state` is live and the buffer's size is passed.
        let written = unsafe {
            (self.f.get_utf8)(
                self.state,
                keycode(code),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
            )
        };
        text(written, &buffer)
    }

    pub(super) fn update(&mut self, code: u16, down: bool) {
        // SAFETY: `state` is live.
        unsafe { (self.f.update_key)(self.state, keycode(code), c_int::from(down)) };
    }

    pub(super) fn repeats(&self, code: u16) -> bool {
        // SAFETY: `keymap` is live.
        unsafe { (self.f.key_repeats)(self.keymap, keycode(code)) != 0 }
    }

    fn modifier(&self, name: &str) -> bool {
        let name: &CStr = match name {
            "Control" => c"Control",
            "Mod1" => c"Mod1",
            _ => c"Mod4",
        };
        // SAFETY: `state` is live and `name` is a C string.
        unsafe { (self.f.mod_active)(self.state, name.as_ptr(), MODS_EFFECTIVE) > 0 }
    }

    /// Whether the Caps Lock and Num Lock lights are on.
    pub(super) fn lights(&self) -> (bool, bool) {
        let on = |name: &CStr| {
            // SAFETY: `state` is live and `name` is a C string.
            unsafe { (self.f.led_active)(self.state, name.as_ptr()) > 0 }
        };
        (on(c"Caps Lock"), on(c"Num Lock"))
    }
}

impl Drop for Xkb {
    fn drop(&mut self) {
        // SAFETY: each object is null or live, and released once; the library accepts null.
        unsafe {
            (self.f.compose_unref)(self.compose);
            (self.f.table_unref)(self.table);
            (self.f.state_unref)(self.state);
            (self.f.keymap_unref)(self.keymap);
            (self.f.context_unref)(self.context);
        }
    }
}
