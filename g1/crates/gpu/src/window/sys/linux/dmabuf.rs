//! Which GPU the Wayland compositor draws on: the `main_device` of `zwp_linux_dmabuf_v1`'s default
//! feedback (version 4), asked on a connection of its own.

use std::ffi::{CStr, c_char, c_void};

use super::close;
use super::wayland::{Described, Lib, add_listener, describe, marshal};
use crate::window::DrmNode;

/// `struct wl_array`.
#[repr(C)]
struct WlArray {
    size: usize,
    alloc: usize,
    data: *const u8,
}

#[derive(Default)]
struct State {
    dmabuf: Option<(u32, u32)>,
    main_device: Option<u64>,
}

unsafe extern "C" fn global(
    data: *mut c_void,
    _registry: *mut c_void,
    name: u32,
    interface: *const c_char,
    version: u32,
) {
    // SAFETY: `data` is the `State` of `main_device`, and `interface` is a C string.
    let (state, interface) = unsafe { (&mut *data.cast::<State>(), CStr::from_ptr(interface)) };
    if interface.to_bytes() == b"zwp_linux_dmabuf_v1" {
        state.dmabuf = Some((name, version));
    }
}

unsafe extern "C" fn global_remove(_: *mut c_void, _: *mut c_void, _: u32) {}

unsafe extern "C" fn done(_: *mut c_void, _: *mut c_void) {}

unsafe extern "C" fn format_table(_: *mut c_void, _: *mut c_void, fd: i32, _: u32) {
    // SAFETY: the compositor passed us ownership of `fd`.
    unsafe { close(fd) };
}

unsafe extern "C" fn main_device_event(data: *mut c_void, _: *mut c_void, device: *const WlArray) {
    // SAFETY: `data` is the `State` of `main_device`; libwayland passes a valid array, whose
    // bytes are a `dev_t`.
    unsafe {
        let array = &*device;
        if array.size == size_of::<u64>() {
            (*data.cast::<State>()).main_device = Some(array.data.cast::<u64>().read_unaligned());
        }
    }
}

unsafe extern "C" fn tranche_done(_: *mut c_void, _: *mut c_void) {}
unsafe extern "C" fn tranche_array(_: *mut c_void, _: *mut c_void, _: *const WlArray) {}
unsafe extern "C" fn tranche_flags(_: *mut c_void, _: *mut c_void, _: u32) {}

/// Splits a Linux `dev_t` as glibc's `major` and `minor` do.
fn node(device: u64) -> DrmNode {
    DrmNode {
        major: ((device >> 8) & 0xfff) | ((device >> 32) & 0xffff_f000),
        minor: (device & 0xff) | ((device >> 12) & 0xffff_ff00),
    }
}

/// The compositor's main device; `None` without a compositor or one that doesn't name it.
pub(crate) fn compositor_device() -> Option<DrmNode> {
    // Connecting uses up an inherited socket, which the window needs.
    if std::env::var_os("WAYLAND_SOCKET").is_some() {
        return None;
    }
    let lib = Lib::load().ok()?;
    // SAFETY: a null name connects to `$WAYLAND_DISPLAY`.
    let display = unsafe { (lib.connect)(std::ptr::null()) };
    if display.is_null() {
        return None;
    }
    let dmabuf: Described = describe(
        c"zwp_linux_dmabuf_v1",
        4,
        &[
            (c"destroy", c""),
            (c"create_params", c"n"),
            (c"get_default_feedback", c"4n"),
        ],
        &[(c"format", c"u"), (c"modifier", c"3uuu")],
    );
    let feedback: Described = describe(
        c"zwp_linux_dmabuf_feedback_v1",
        4,
        &[(c"destroy", c"")],
        &[
            (c"done", c""),
            (c"format_table", c"hu"),
            (c"main_device", c"a"),
            (c"tranche_done", c""),
            (c"tranche_target_device", c"a"),
            (c"tranche_formats", c"a"),
            (c"tranche_flags", c"u"),
        ],
    );
    let registry_listener = [global as *const c_void, global_remove as *const c_void];
    let feedback_listener = [
        done as *const c_void,
        format_table as *const c_void,
        main_device_event as *const c_void,
        tranche_done as *const c_void,
        tranche_array as *const c_void,
        tranche_array as *const c_void,
        tranche_flags as *const c_void,
    ];
    let mut state = State::default();
    let data: *mut State = &mut state;
    // SAFETY: `get_registry` is request 1 of wl_display; the listeners have an entry per event and
    // they, the interfaces and `state` outlive the connection. `bind` is request 0 of wl_registry
    // (name, interface name, version, new id), and `get_default_feedback` request 2 of the dmabuf
    // global from version 4, where binding it sends no events.
    unsafe {
        let registry = marshal(&lib, display, 1, lib.registry, 1);
        add_listener(&lib, registry, registry_listener.as_ptr().cast(), data);
        (lib.roundtrip)(display);
        let global = (*data).dmabuf.filter(|(_, version)| *version >= 4);
        if let Some((name, _)) = global {
            let interface = &*dmabuf.interface;
            let proxy = (lib.marshal_flags)(
                registry,
                0,
                interface,
                4,
                0,
                name,
                c"zwp_linux_dmabuf_v1".as_ptr(),
                4u32,
                std::ptr::null::<c_void>(),
            );
            let answer = marshal(&lib, proxy, 2, &*feedback.interface, 4);
            add_listener(&lib, answer, feedback_listener.as_ptr().cast(), data);
            (lib.roundtrip)(display);
            (lib.proxy_destroy)(answer);
            (lib.proxy_destroy)(proxy);
        }
        (lib.proxy_destroy)(registry);
        (lib.disconnect)(display);
    }
    state.main_device.map(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dev_t_splits_into_major_and_minor() {
        assert_eq!(
            node(0xe280),
            DrmNode {
                major: 226,
                minor: 128
            }
        );
        assert_eq!(
            node(0x0000_1000_0010_0001 | 2 << 8),
            DrmNode {
                major: 0x1002,
                minor: 0x101
            }
        );
    }
}
