//! A Wayland window: `libwayland-client` loaded at runtime, the core protocol through the
//! library's own interface tables and `xdg-shell` (plus server-side decorations when the
//! compositor offers them) through interface descriptions written here. With
//! `wp_fractional_scale_v1` and `wp_viewporter` the buffer has the monitor's pixels while the
//! window keeps its logical size, `wp_cursor_shape_manager_v1` sets the pointer and
//! `org_kde_kwin_blur_manager` blurs what is behind the window. `zxdg_exporter_v2` names the window
//! for the dialogs of other programs. Events are collected by listener
//! callbacks into `Inner`, which `poll_events` drains. A surface takes either the `xdg_toplevel`
//! role or, with `LinuxOptions::layer`, the `zwlr_layer_surface_v1` one.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::keys::key_from_evdev;
use super::monitors::Outputs;
use super::xkb;
use super::{Waker, close, wait_readable};
use crate::error::{Error, Result};
use crate::sys::Library;
use crate::window::{
    Cursor, DropAction, Event, FileDrag, FocusGrab, Key, KeyboardInteractivity, Layer,
    LayerOptions, MouseButton, NativeHandle, NativeWindow, WindowOptions,
};

mod clipboard;
pub(super) mod lock;

#[repr(C)]
pub(super) struct WlMessage {
    name: *const c_char,
    signature: *const c_char,
    types: *const *const WlInterface,
}

#[repr(C)]
pub(super) struct WlInterface {
    pub(super) name: *const c_char,
    version: c_int,
    method_count: c_int,
    methods: *const WlMessage,
    event_count: c_int,
    events: *const WlMessage,
}

type MarshalFlags =
    unsafe extern "C" fn(*mut c_void, u32, *const WlInterface, u32, u32, ...) -> *mut c_void;

pub(super) struct Lib {
    _library: Library,
    pub(super) connect: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub(super) disconnect: unsafe extern "C" fn(*mut c_void),
    dispatch_pending: unsafe extern "C" fn(*mut c_void) -> c_int,
    prepare_read: unsafe extern "C" fn(*mut c_void) -> c_int,
    read_events: unsafe extern "C" fn(*mut c_void) -> c_int,
    cancel_read: unsafe extern "C" fn(*mut c_void),
    pub(super) flush: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) roundtrip: unsafe extern "C" fn(*mut c_void) -> c_int,
    get_fd: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) marshal_flags: MarshalFlags,
    pub(super) add_listener: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> c_int,
    pub(super) get_version: unsafe extern "C" fn(*mut c_void) -> u32,
    pub(super) proxy_destroy: unsafe extern "C" fn(*mut c_void),
    pub(super) registry: *const WlInterface,
    compositor: *const WlInterface,
    surface: *const WlInterface,
    region: *const WlInterface,
    callback: *const WlInterface,
    seat: *const WlInterface,
    pointer: *const WlInterface,
    keyboard: *const WlInterface,
    pub(super) output: *const WlInterface,
    data_device_manager: *const WlInterface,
    data_device: *const WlInterface,
    data_source: *const WlInterface,
    shm: *const WlInterface,
    shm_pool: *const WlInterface,
    buffer: *const WlInterface,
}

impl Lib {
    pub(super) fn load() -> Result<Lib> {
        let library = Library::open(&["libwayland-client.so.0", "libwayland-client.so"])
            .ok_or_else(|| window_error("libwayland-client is not installed"))?;
        macro_rules! function {
            ($name:literal) => {{
                // SAFETY: the field this initializes has the signature of the named function.
                match unsafe { library.function($name) } {
                    Some(function) => function,
                    None => {
                        return Err(window_error(&format!(
                            "libwayland-client lacks {}",
                            $name.to_string_lossy()
                        )));
                    }
                }
            }};
        }
        macro_rules! interface {
            ($name:literal) => {{
                let symbol = library.symbol($name);
                if symbol.is_null() {
                    return Err(window_error(&format!(
                        "libwayland-client lacks {}",
                        $name.to_string_lossy()
                    )));
                }
                symbol.cast::<WlInterface>()
            }};
        }
        Ok(Lib {
            connect: function!(c"wl_display_connect"),
            disconnect: function!(c"wl_display_disconnect"),
            dispatch_pending: function!(c"wl_display_dispatch_pending"),
            prepare_read: function!(c"wl_display_prepare_read"),
            read_events: function!(c"wl_display_read_events"),
            cancel_read: function!(c"wl_display_cancel_read"),
            flush: function!(c"wl_display_flush"),
            roundtrip: function!(c"wl_display_roundtrip"),
            get_fd: function!(c"wl_display_get_fd"),
            marshal_flags: function!(c"wl_proxy_marshal_flags"),
            add_listener: function!(c"wl_proxy_add_listener"),
            get_version: function!(c"wl_proxy_get_version"),
            proxy_destroy: function!(c"wl_proxy_destroy"),
            registry: interface!(c"wl_registry_interface"),
            compositor: interface!(c"wl_compositor_interface"),
            surface: interface!(c"wl_surface_interface"),
            region: interface!(c"wl_region_interface"),
            callback: interface!(c"wl_callback_interface"),
            seat: interface!(c"wl_seat_interface"),
            pointer: interface!(c"wl_pointer_interface"),
            keyboard: interface!(c"wl_keyboard_interface"),
            output: interface!(c"wl_output_interface"),
            data_device_manager: interface!(c"wl_data_device_manager_interface"),
            data_device: interface!(c"wl_data_device_interface"),
            data_source: interface!(c"wl_data_source_interface"),
            shm: interface!(c"wl_shm_interface"),
            shm_pool: interface!(c"wl_shm_pool_interface"),
            buffer: interface!(c"wl_buffer_interface"),
            _library: library,
        })
    }
}

pub(super) fn window_error(message: &str) -> Error {
    Error::Window {
        message: message.into(),
    }
}

/// An interface description built at runtime: names and signatures as C strings, argument types
/// left null (libwayland takes the interface of a created object from the request itself).
pub(super) struct Described {
    pub(super) interface: Box<WlInterface>,
    _messages: Vec<Box<[WlMessage]>>,
    _types: Vec<Box<[*const WlInterface]>>,
    _strings: Vec<&'static CStr>,
}

pub(super) fn describe(
    name: &'static CStr,
    version: i32,
    methods: &[(&'static CStr, &'static CStr)],
    events: &[(&'static CStr, &'static CStr)],
) -> Described {
    let mut types: Vec<Box<[*const WlInterface]>> = Vec::new();
    let mut build = |list: &[(&'static CStr, &'static CStr)]| -> Box<[WlMessage]> {
        list.iter()
            .map(|(name, signature)| {
                let count = signature
                    .to_bytes()
                    .iter()
                    .filter(|c| c.is_ascii_alphabetic())
                    .count();
                let nulls: Box<[*const WlInterface]> =
                    vec![std::ptr::null(); count].into_boxed_slice();
                let pointer = nulls.as_ptr();
                types.push(nulls);
                WlMessage {
                    name: name.as_ptr(),
                    signature: signature.as_ptr(),
                    types: pointer,
                }
            })
            .collect()
    };
    let method_messages = build(methods);
    let event_messages = build(events);
    let interface = Box::new(WlInterface {
        name: name.as_ptr(),
        version,
        method_count: methods.len() as c_int,
        methods: method_messages.as_ptr(),
        event_count: events.len() as c_int,
        events: event_messages.as_ptr(),
    });
    Described {
        interface,
        _messages: vec![method_messages, event_messages],
        _types: types,
        _strings: vec![name],
    }
}

struct Interfaces {
    wm_base: Described,
    xdg_surface: Described,
    toplevel: Described,
    decoration_manager: Described,
    decoration: Described,
    viewporter: Described,
    viewport: Described,
    scale_manager: Described,
    fractional_scale: Described,
    layer_shell: Described,
    layer_surface: Described,
    cursor_manager: Described,
    cursor_device: Described,
    blur_manager: Described,
    blur: Described,
    grab_manager: Described,
    grab: Described,
    exporter: Described,
    exported: Described,
}

fn interfaces() -> Interfaces {
    Interfaces {
        wm_base: describe(
            c"xdg_wm_base",
            1,
            &[
                (c"destroy", c""),
                (c"create_positioner", c"n"),
                (c"get_xdg_surface", c"no"),
                (c"pong", c"u"),
            ],
            &[(c"ping", c"u")],
        ),
        xdg_surface: describe(
            c"xdg_surface",
            1,
            &[
                (c"destroy", c""),
                (c"get_toplevel", c"n"),
                (c"get_popup", c"n?oo"),
                (c"set_window_geometry", c"iiii"),
                (c"ack_configure", c"u"),
            ],
            &[(c"configure", c"u")],
        ),
        toplevel: describe(
            c"xdg_toplevel",
            1,
            &[
                (c"destroy", c""),
                (c"set_parent", c"?o"),
                (c"set_title", c"s"),
                (c"set_app_id", c"s"),
                (c"show_window_menu", c"ouii"),
                (c"move", c"ou"),
                (c"resize", c"ouu"),
                (c"set_max_size", c"ii"),
                (c"set_min_size", c"ii"),
                (c"set_maximized", c""),
                (c"unset_maximized", c""),
                (c"set_fullscreen", c"?o"),
                (c"unset_fullscreen", c""),
                (c"set_minimized", c""),
            ],
            &[(c"configure", c"iia"), (c"close", c"")],
        ),
        decoration_manager: describe(
            c"zxdg_decoration_manager_v1",
            1,
            &[(c"destroy", c""), (c"get_toplevel_decoration", c"no")],
            &[],
        ),
        decoration: describe(
            c"zxdg_toplevel_decoration_v1",
            1,
            &[(c"destroy", c""), (c"set_mode", c"u"), (c"unset_mode", c"")],
            &[(c"configure", c"u")],
        ),
        viewporter: describe(
            c"wp_viewporter",
            1,
            &[(c"destroy", c""), (c"get_viewport", c"no")],
            &[],
        ),
        viewport: describe(
            c"wp_viewport",
            1,
            &[
                (c"destroy", c""),
                (c"set_source", c"ffff"),
                (c"set_destination", c"ii"),
            ],
            &[],
        ),
        scale_manager: describe(
            c"wp_fractional_scale_manager_v1",
            1,
            &[(c"destroy", c""), (c"get_fractional_scale", c"no")],
            &[],
        ),
        fractional_scale: describe(
            c"wp_fractional_scale_v1",
            1,
            &[(c"destroy", c"")],
            &[(c"preferred_scale", c"u")],
        ),
        layer_shell: describe(
            c"zwlr_layer_shell_v1",
            4,
            &[(c"get_layer_surface", c"no?ous"), (c"destroy", c"")],
            &[],
        ),
        layer_surface: describe(
            c"zwlr_layer_surface_v1",
            4,
            &[
                (c"set_size", c"uu"),
                (c"set_anchor", c"u"),
                (c"set_exclusive_zone", c"i"),
                (c"set_margin", c"iiii"),
                (c"set_keyboard_interactivity", c"u"),
                (c"get_popup", c"o"),
                (c"ack_configure", c"u"),
                (c"destroy", c""),
                (c"set_layer", c"u"),
            ],
            &[(c"configure", c"uuu"), (c"closed", c"")],
        ),
        cursor_manager: describe(
            c"wp_cursor_shape_manager_v1",
            1,
            &[
                (c"destroy", c""),
                (c"get_pointer", c"no"),
                (c"get_tablet_tool_v2", c"no"),
            ],
            &[],
        ),
        cursor_device: describe(
            c"wp_cursor_shape_device_v1",
            1,
            &[(c"destroy", c""), (c"set_shape", c"uu")],
            &[],
        ),
        blur_manager: describe(
            c"org_kde_kwin_blur_manager",
            1,
            &[(c"create", c"no"), (c"unset", c"o")],
            &[],
        ),
        blur: describe(
            c"org_kde_kwin_blur",
            1,
            &[(c"commit", c""), (c"set_region", c"?o"), (c"release", c"")],
            &[],
        ),
        grab_manager: describe(
            c"hyprland_focus_grab_manager_v1",
            1,
            &[(c"create_grab", c"n"), (c"destroy", c"")],
            &[],
        ),
        grab: describe(
            c"hyprland_focus_grab_v1",
            1,
            &[
                (c"add_surface", c"o"),
                (c"remove_surface", c"o"),
                (c"commit", c""),
                (c"destroy", c""),
            ],
            &[(c"cleared", c"")],
        ),
        exporter: describe(
            c"zxdg_exporter_v2",
            1,
            &[(c"destroy", c""), (c"export_toplevel", c"no")],
            &[],
        ),
        exported: describe(
            c"zxdg_exported_v2",
            1,
            &[(c"destroy", c"")],
            &[(c"handle", c"s")],
        ),
    }
}

/// The number of a cursor in `wp_cursor_shape_device_v1`; `None` is no pointer.
fn cursor_shape(cursor: Cursor) -> Option<u32> {
    Some(match cursor {
        Cursor::Hidden => return None,
        Cursor::Default => 1,
        Cursor::Pointer => 4,
        Cursor::Crosshair => 8,
        Cursor::Text => 9,
        Cursor::Move => 13,
        Cursor::NotAllowed => 15,
        Cursor::Grab => 16,
        Cursor::Grabbing => 17,
        Cursor::ResizeColumn => 30,
        Cursor::ResizeRow => 31,
    })
}

/// The denominator of the scale `wp_fractional_scale_v1` sends.
const SCALE_UNIT: u32 = 120;

/// The buffer size for a logical size, rounded as the fractional scale protocol asks.
fn pixel_size(logical: (u32, u32), scale: u32) -> (u32, u32) {
    let pixels = |length: u32| (length * scale + SCALE_UNIT / 2) / SCALE_UNIT;
    (pixels(logical.0), pixels(logical.1))
}

/// State the listener callbacks write to.
struct Inner {
    events: Vec<Event>,
    /// The size in logical pixels.
    size: (u32, u32),
    /// Pixels per logical pixel, in `SCALE_UNIT`ths.
    scale: u32,
    viewport: *mut c_void,
    pending_size: Option<(u32, u32)>,
    configured: bool,
    resizable: bool,
    // proxies filled in by the registry listener
    registry: *mut c_void,
    compositor: Option<(u32, u32)>,
    wm_base: Option<(u32, u32)>,
    seat: Option<(u32, u32)>,
    decoration_manager: Option<(u32, u32)>,
    viewporter: Option<(u32, u32)>,
    scale_manager: Option<(u32, u32)>,
    layer_shell: Option<(u32, u32)>,
    lib: *const Lib,
    wm_base_proxy: *mut c_void,
    seat_proxy: *mut c_void,
    pointer: *mut c_void,
    keyboard: *mut c_void,
    interfaces: *const Interfaces,
    pointer_listener: *const c_void,
    keyboard_listener: *const c_void,
    keyboard_layout: Option<xkb::Keyboard>,
    /// Key repeats per second and the delay before the first, as the compositor asks.
    repeat_rate: i32,
    repeat_delay: Duration,
    held: Option<HeldKey>,
    lock_manager: Option<(u32, u32)>,
    cursor_manager: Option<(u32, u32)>,
    cursor_manager_proxy: *mut c_void,
    /// Sets the shape for `pointer`; null without the protocol.
    cursor_device: *mut c_void,
    cursor: Cursor,
    blur_manager: Option<(u32, u32)>,
    /// Null without the protocol.
    blur_manager_proxy: *mut c_void,
    /// The surface's `org_kde_kwin_blur`; null while the blur is off.
    blur: *mut c_void,
    grab_manager: Option<(u32, u32)>,
    /// Null without the protocol or a grab in the options.
    grab_manager_proxy: *mut c_void,
    grab: *mut c_void,
    /// The grab waits for the first frame, as only a surface on the screen can have the focus.
    grab_waits: bool,
    grab_kind: FocusGrab,
    exporter: Option<(u32, u32)>,
    /// Null without the protocol.
    exporter_proxy: *mut c_void,
    /// Keeps `exported_handle` valid; null until the window is exported.
    exported: *mut c_void,
    exported_listener: *const c_void,
    exported_handle: Option<String>,
    /// The serial of the pointer's latest entry, while it is over the surface.
    pointer_serial: Option<u32>,
    /// Which surface the input events from `at` on belong to, for connections with several.
    focus_changes: Vec<FocusChange>,
    clipboard: clipboard::Clipboard,
    /// The `wl_callback` of the latest frame request, until the compositor answers it.
    frame_callback: *mut c_void,
    frame_listener: *const c_void,
}

struct FocusChange {
    at: usize,
    keyboard: bool,
    surface: *mut c_void,
}

/// A held key that repeats; Wayland leaves repeating to the client.
struct HeldKey {
    key: Key,
    scancode: u32,
    next: Instant,
}

impl Inner {
    /// Tells the compositor the logical size the buffer stands for, and reports its pixels.
    fn new(lib: &Lib, interfaces: &Interfaces, size: (u32, u32), resizable: bool) -> Inner {
        Inner {
            events: Vec::new(),
            size,
            scale: SCALE_UNIT,
            viewport: std::ptr::null_mut(),
            pending_size: None,
            configured: false,
            resizable,
            registry: std::ptr::null_mut(),
            compositor: None,
            wm_base: None,
            seat: None,
            decoration_manager: None,
            viewporter: None,
            scale_manager: None,
            layer_shell: None,
            lib,
            wm_base_proxy: std::ptr::null_mut(),
            seat_proxy: std::ptr::null_mut(),
            pointer: std::ptr::null_mut(),
            keyboard: std::ptr::null_mut(),
            interfaces,
            pointer_listener: std::ptr::null(),
            keyboard_listener: std::ptr::null(),
            keyboard_layout: None,
            repeat_rate: 25,
            repeat_delay: Duration::from_millis(600),
            held: None,
            lock_manager: None,
            cursor_manager: None,
            cursor_manager_proxy: std::ptr::null_mut(),
            cursor_device: std::ptr::null_mut(),
            cursor: Cursor::Default,
            blur_manager: None,
            blur_manager_proxy: std::ptr::null_mut(),
            blur: std::ptr::null_mut(),
            grab_manager: None,
            grab_manager_proxy: std::ptr::null_mut(),
            grab: std::ptr::null_mut(),
            grab_waits: false,
            grab_kind: FocusGrab::None,
            exporter: None,
            exporter_proxy: std::ptr::null_mut(),
            exported: std::ptr::null_mut(),
            exported_listener: std::ptr::null(),
            exported_handle: None,
            pointer_serial: None,
            clipboard: clipboard::Clipboard::default(),
            focus_changes: Vec::new(),
            frame_callback: std::ptr::null_mut(),
            frame_listener: std::ptr::null(),
        }
    }

    fn focus(&mut self, keyboard: bool, surface: *mut c_void) {
        self.focus_changes.push(FocusChange {
            at: self.events.len(),
            keyboard,
            surface,
        });
    }

    fn resized(&mut self) {
        let (width, height) = self.size;
        // A stretched layer surface has no width or height before its first configure.
        if !self.viewport.is_null() && width > 0 && height > 0 {
            // SAFETY: the lib outlives the connection; `set_destination` is request 2 of
            // wp_viewport with two ints.
            unsafe {
                let lib = &*self.lib;
                (lib.marshal_flags)(
                    self.viewport,
                    2,
                    std::ptr::null(),
                    1,
                    0,
                    self.size.0 as i32,
                    self.size.1 as i32,
                );
            }
        }
        let (width, height) = pixel_size(self.size, self.scale);
        self.events.push(Event::Resized { width, height });
    }

    fn pointer_moved(&mut self, x: i32, y: i32) {
        let scale = f64::from(self.scale) / f64::from(SCALE_UNIT);
        self.events.push(Event::MouseMoved {
            x: fixed(x) * scale,
            y: fixed(y) * scale,
        });
    }

    /// The compositor forgets the shape whenever the pointer enters, so each entry sends it again.
    fn show_cursor(&self) {
        let Some(serial) = self.pointer_serial.filter(|_| !self.pointer.is_null()) else {
            return;
        };
        let Some(shape) = cursor_shape(self.cursor) else {
            // SAFETY: the lib outlives the connection; `set_cursor` is request 0 of wl_pointer with
            // a serial, a surface, of which none hides the pointer, and the hotspot.
            unsafe {
                ((*self.lib).marshal_flags)(
                    self.pointer,
                    0,
                    std::ptr::null(),
                    1,
                    0,
                    serial,
                    std::ptr::null::<c_void>(),
                    0i32,
                    0i32,
                );
            }
            return;
        };
        if self.cursor_device.is_null() {
            return;
        }
        // SAFETY: the lib outlives the connection; `set_shape` is request 1 of
        // wp_cursor_shape_device_v1 with two uints.
        unsafe {
            ((*self.lib).marshal_flags)(
                self.cursor_device,
                1,
                std::ptr::null(),
                1,
                0,
                serial,
                shape,
            );
        }
    }

    /// Takes effect with the surface's next commit, which presenting makes.
    fn set_blur_behind(&mut self, surface: *mut c_void, blur: bool) {
        if self.blur_manager_proxy.is_null() || blur != self.blur.is_null() {
            return;
        }
        // SAFETY: the lib and the interfaces outlive the connection. `create` (new id, wl_surface)
        // and `unset` (wl_surface) are requests 0 and 1 of the manager; `commit` and the destructor
        // `release` are requests 0 and 2 of the blur. A blur without a region covers the surface.
        unsafe {
            let lib = &*self.lib;
            if blur {
                self.blur = (lib.marshal_flags)(
                    self.blur_manager_proxy,
                    0,
                    &*(*self.interfaces).blur.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    surface,
                );
                if !self.blur.is_null() {
                    (lib.marshal_flags)(self.blur, 0, std::ptr::null(), 1, 0);
                }
            } else {
                (lib.marshal_flags)(self.blur_manager_proxy, 1, std::ptr::null(), 1, 0, surface);
                (lib.marshal_flags)(self.blur, 2, std::ptr::null(), 1, 1);
                self.blur = std::ptr::null_mut();
            }
        }
    }

    fn push_text(&mut self, scancode: u32) {
        if let Some(text) = self.keyboard_layout.as_mut().and_then(|k| k.text(scancode)) {
            self.events.push(Event::Text(text));
        }
    }

    fn repeat_held_keys(&mut self, now: Instant) {
        if self.repeat_rate <= 0 {
            return;
        }
        let interval = Duration::from_secs(1) / self.repeat_rate as u32;
        while let Some(held) = &mut self.held {
            if held.next > now {
                break;
            }
            held.next += interval;
            let (key, scancode) = (held.key, held.scancode);
            self.events.push(Event::KeyDown {
                key,
                scancode,
                repeat: true,
            });
            self.push_text(scancode);
        }
    }

    fn until_next_repeat(&self, now: Instant) -> Option<Duration> {
        let held = self.held.as_ref()?;
        (self.repeat_rate > 0).then(|| held.next.saturating_duration_since(now))
    }
}

pub(crate) struct Connection {
    lib: Box<Lib>,
    display: *mut c_void,
    surface: *mut c_void,
    xdg_surface: *mut c_void,
    toplevel: *mut c_void,
    decoration: *mut c_void,
    layer_shell: *mut c_void,
    layer_surface: *mut c_void,
    viewport: *mut c_void,
    fractional_scale: *mut c_void,
    compositor: *mut c_void,
    interfaces: Box<Interfaces>,
    /// Owned (freed in `Drop`); callbacks and `Window` methods touch it from one thread.
    inner: *mut Inner,
    _listeners: Vec<Box<[*const c_void]>>,
}

// SAFETY: the connection's proxies are only driven from the thread that owns the `Window`; other
// threads (the Vulkan driver) only use `display` and `surface` through libwayland, which is
// thread-safe for that.
unsafe impl Send for Connection {}
// SAFETY: as above.
unsafe impl Sync for Connection {}

pub(crate) struct Window {
    connection: Arc<Connection>,
    transparent: bool,
    /// Input regions are ignored; see `Window::set_input_region`.
    whole_input: bool,
}

pub(super) unsafe fn marshal(
    lib: &Lib,
    proxy: *mut c_void,
    opcode: u32,
    interface: *const WlInterface,
    version: u32,
) -> *mut c_void {
    // SAFETY: the caller passes a request with no arguments and a valid proxy.
    unsafe {
        (lib.marshal_flags)(
            proxy,
            opcode,
            interface,
            version,
            0,
            std::ptr::null::<c_void>(),
        )
    }
}

impl Lib {
    pub(super) fn version(&self, proxy: *mut c_void) -> u32 {
        // SAFETY: a valid proxy.
        unsafe { (self.get_version)(proxy) }
    }
}

pub(super) fn add_listener<T>(
    lib: &Lib,
    proxy: *mut c_void,
    listener: *const c_void,
    data: *mut T,
) {
    // SAFETY: `listener` outlives the proxy (the connection keeps it) and has an entry per event.
    unsafe { (lib.add_listener)(proxy, listener, data.cast()) };
}

unsafe extern "C" fn registry_global(
    data: *mut c_void,
    _registry: *mut c_void,
    name: u32,
    interface: *const c_char,
    version: u32,
) {
    // SAFETY: `data` is our `Inner`, alive while the connection is, and `interface` is a C string.
    let (inner, interface) = unsafe { (&mut *data.cast::<Inner>(), CStr::from_ptr(interface)) };
    match interface.to_bytes() {
        b"wl_compositor" => inner.compositor = Some((name, version.min(4))),
        b"xdg_wm_base" => inner.wm_base = Some((name, 1)),
        b"wl_seat" => inner.seat = Some((name, version.min(5))),
        b"wl_data_device_manager" => inner.clipboard.manager = Some((name, version.min(3))),
        b"wl_shm" => inner.clipboard.shm = Some((name, 1)),
        b"zxdg_decoration_manager_v1" => inner.decoration_manager = Some((name, 1)),
        b"wp_viewporter" => inner.viewporter = Some((name, 1)),
        b"wp_fractional_scale_manager_v1" => inner.scale_manager = Some((name, 1)),
        b"zwlr_layer_shell_v1" => inner.layer_shell = Some((name, version.min(4))),
        b"wp_cursor_shape_manager_v1" => inner.cursor_manager = Some((name, 1)),
        b"org_kde_kwin_blur_manager" => inner.blur_manager = Some((name, 1)),
        b"hyprland_focus_grab_manager_v1" => inner.grab_manager = Some((name, 1)),
        b"zxdg_exporter_v2" => inner.exporter = Some((name, 1)),
        b"ext_session_lock_manager_v1" => inner.lock_manager = Some((name, 1)),
        _ => {}
    }
}

unsafe extern "C" fn registry_remove(_: *mut c_void, _: *mut c_void, _: u32) {}

unsafe extern "C" fn wm_base_ping(data: *mut c_void, wm_base: *mut c_void, serial: u32) {
    // SAFETY: `data` is our `Inner`; `wm_base` is the bound proxy.
    let inner = unsafe { &*data.cast::<Inner>() };
    // SAFETY: the lib outlives the connection that owns this callback.
    let lib = unsafe { &*inner.lib };
    // SAFETY: `pong` is request 3 of xdg_wm_base with one uint argument.
    unsafe {
        (lib.marshal_flags)(
            wm_base,
            3,
            std::ptr::null(),
            lib.version(wm_base),
            0,
            serial,
        );
    }
}

unsafe extern "C" fn surface_configure(data: *mut c_void, xdg_surface: *mut c_void, serial: u32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    // SAFETY: `ack_configure` is request 4 of xdg_surface with one uint argument.
    unsafe {
        (lib.marshal_flags)(
            xdg_surface,
            4,
            std::ptr::null(),
            lib.version(xdg_surface),
            0,
            serial,
        );
    }
    if let Some(size) = inner.pending_size.take()
        && size != inner.size
    {
        inner.size = size;
        inner.resized();
    }
    inner.configured = true;
}

unsafe extern "C" fn frame_done(data: *mut c_void, callback: *mut c_void, _time: u32) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.frame_callback = std::ptr::null_mut();
    // SAFETY: a wl_callback is done after its one event and has no destructor request.
    unsafe { ((*inner.lib).proxy_destroy)(callback) };
    if std::mem::take(&mut inner.grab_waits) {
        // SAFETY: `commit` is request 2 of the grab, which lives as long as the connection.
        unsafe { ((*inner.lib).marshal_flags)(inner.grab, 2, std::ptr::null(), 1, 0) };
    }
}

unsafe extern "C" fn grab_cleared(data: *mut c_void, _grab: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if inner.grab_kind == FocusGrab::CloseOnClick {
        inner.events.push(Event::CloseRequested);
    }
}

unsafe extern "C" fn exported_handle(data: *mut c_void, _: *mut c_void, handle: *const c_char) {
    // SAFETY: `data` is our `Inner` and `handle` a C string.
    let (inner, handle) = unsafe { (&mut *data.cast::<Inner>(), CStr::from_ptr(handle)) };
    inner.exported_handle = handle.to_str().ok().map(String::from);
}

unsafe extern "C" fn toplevel_configure(
    data: *mut c_void,
    _toplevel: *mut c_void,
    width: i32,
    height: i32,
    _states: *mut c_void,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if width > 0 && height > 0 {
        inner.pending_size = Some((width as u32, height as u32));
    }
}

unsafe extern "C" fn toplevel_close(data: *mut c_void, _toplevel: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.events.push(Event::CloseRequested);
}

unsafe extern "C" fn layer_configure(
    data: *mut c_void,
    layer_surface: *mut c_void,
    serial: u32,
    width: u32,
    height: u32,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    // SAFETY: `ack_configure` is request 6 of zwlr_layer_surface_v1 with one uint argument.
    unsafe {
        (lib.marshal_flags)(
            layer_surface,
            6,
            std::ptr::null(),
            lib.version(layer_surface),
            0,
            serial,
        );
    }
    // Zero leaves that dimension to the client.
    let or_current = |new: u32, current: u32| if new > 0 { new } else { current };
    let size = (
        or_current(width, inner.size.0),
        or_current(height, inner.size.1),
    );
    if size != inner.size {
        inner.size = size;
        inner.resized();
    }
    inner.configured = true;
}

unsafe extern "C" fn layer_closed(data: *mut c_void, _layer_surface: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.events.push(Event::CloseRequested);
}

/// What layer-shell would answer with a protocol error, which breaks the connection.
fn check_layer_size(size: (u32, u32), layer: &LayerOptions) -> Result<()> {
    let anchor = layer.anchor;
    if size.0 == 0 && !(anchor.left && anchor.right) {
        return Err(window_error(
            "a layer surface of width 0 must be anchored left and right",
        ));
    }
    if size.1 == 0 && !(anchor.top && anchor.bottom) {
        return Err(window_error(
            "a layer surface of height 0 must be anchored top and bottom",
        ));
    }
    Ok(())
}

/// The `layer` argument of `get_layer_surface`.
fn layer_number(layer: Layer) -> u32 {
    match layer {
        Layer::Background => 0,
        Layer::Bottom => 1,
        Layer::Top => 2,
        Layer::Overlay => 3,
    }
}

fn namespace(options: &LayerOptions) -> std::ffi::CString {
    let name = match options.namespace.as_str() {
        "" => "g1",
        name => name,
    };
    std::ffi::CString::new(name.replace('\0', " ")).unwrap_or_default()
}

/// Sends a layer surface's state, which takes effect on the next commit.
///
/// # Safety
///
/// `proxy` is a live `zwlr_layer_surface_v1`.
unsafe fn set_layer_state(lib: &Lib, proxy: *mut c_void, size: (u32, u32), options: &LayerOptions) {
    let version = lib.version(proxy);
    let anchor = options.anchor;
    let anchor_bits = u32::from(anchor.top)
        | u32::from(anchor.bottom) << 1
        | u32::from(anchor.left) << 2
        | u32::from(anchor.right) << 3;
    let keyboard: u32 = match options.keyboard {
        KeyboardInteractivity::None => 0,
        KeyboardInteractivity::Exclusive => 1,
        KeyboardInteractivity::OnDemand if version >= 4 => 2,
        KeyboardInteractivity::OnDemand => 0,
    };
    let margin = options.margin;
    let null = std::ptr::null::<WlInterface>();
    // SAFETY: requests 0 to 4 of zwlr_layer_surface_v1 are `set_size`, `set_anchor`,
    // `set_exclusive_zone`, `set_margin` and `set_keyboard_interactivity`, with these arguments.
    unsafe {
        (lib.marshal_flags)(proxy, 0, null, version, 0, size.0, size.1);
        (lib.marshal_flags)(proxy, 1, null, version, 0, anchor_bits);
        (lib.marshal_flags)(proxy, 2, null, version, 0, options.exclusive_zone);
        (lib.marshal_flags)(
            proxy,
            3,
            null,
            version,
            0,
            margin.top,
            margin.right,
            margin.bottom,
            margin.left,
        );
        (lib.marshal_flags)(proxy, 4, null, version, 0, keyboard);
    }
}

unsafe extern "C" fn preferred_scale(data: *mut c_void, _: *mut c_void, scale: u32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if scale > 0 && scale != inner.scale {
        inner.scale = scale;
        inner.resized();
    }
}

unsafe extern "C" fn decoration_configure(_: *mut c_void, _: *mut c_void, _: u32) {}

unsafe extern "C" fn seat_capabilities(data: *mut c_void, seat: *mut c_void, capabilities: u32) {
    const POINTER: u32 = 1;
    const KEYBOARD: u32 = 2;
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    // An object of a device that left is dead: the next device needs a new one.
    if capabilities & POINTER == 0 && !inner.pointer.is_null() {
        // SAFETY: `destroy` is request 0 of the cursor device and `release` request 1 of
        // wl_pointer, and both proxies are dropped here.
        unsafe {
            if !inner.cursor_device.is_null() {
                (lib.marshal_flags)(inner.cursor_device, 0, std::ptr::null(), 1, 1);
            }
            release_input(lib, inner.pointer, 1);
        }
        inner.cursor_device = std::ptr::null_mut();
        inner.pointer = std::ptr::null_mut();
        inner.pointer_serial = None;
    }
    if capabilities & KEYBOARD == 0 && !inner.keyboard.is_null() {
        // SAFETY: `release` is request 0 of wl_keyboard, and the proxy is dropped here.
        unsafe { release_input(lib, inner.keyboard, 0) };
        inner.keyboard = std::ptr::null_mut();
        inner.held = None;
    }
    // SAFETY: `get_pointer` and `get_keyboard` are requests 0 and 1 of wl_seat creating one object,
    // and `get_pointer` is request 1 of the cursor manager (new id, wl_pointer).
    unsafe {
        let version = lib.version(seat);
        if capabilities & POINTER != 0 && inner.pointer.is_null() {
            inner.pointer =
                (lib.marshal_flags)(seat, 0, lib.pointer, version, 0, std::ptr::null::<c_void>());
            (lib.add_listener)(inner.pointer, inner.pointer_listener, data);
            if !inner.cursor_manager_proxy.is_null() {
                inner.cursor_device = (lib.marshal_flags)(
                    inner.cursor_manager_proxy,
                    1,
                    &*(*inner.interfaces).cursor_device.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    inner.pointer,
                );
            }
        }
        if capabilities & KEYBOARD != 0 && inner.keyboard.is_null() {
            inner.keyboard = (lib.marshal_flags)(
                seat,
                1,
                lib.keyboard,
                version,
                0,
                std::ptr::null::<c_void>(),
            );
            (lib.add_listener)(inner.keyboard, inner.keyboard_listener, data);
        }
    }
}

/// # Safety
///
/// `proxy` is a live `wl_pointer` or `wl_keyboard`, not used again, and `release` its request.
unsafe fn release_input(lib: &Lib, proxy: *mut c_void, release: u32) {
    let version = lib.version(proxy);
    // SAFETY: `release` came with version 3; before it only the proxy can go.
    unsafe {
        if version >= 3 {
            (lib.marshal_flags)(proxy, release, std::ptr::null(), version, 1);
        } else {
            (lib.proxy_destroy)(proxy);
        }
    }
}

unsafe extern "C" fn seat_name(_: *mut c_void, _: *mut c_void, _: *const c_char) {}

fn pointer_button(code: u32) -> MouseButton {
    match code {
        0x110 => MouseButton::Left,
        0x111 => MouseButton::Right,
        0x112 => MouseButton::Middle,
        other => MouseButton::Other(other as u16),
    }
}

fn fixed(value: i32) -> f64 {
    f64::from(value) / 256.0
}

unsafe extern "C" fn pointer_enter(
    data: *mut c_void,
    _: *mut c_void,
    serial: u32,
    surface: *mut c_void,
    x: i32,
    y: i32,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.pointer_serial = Some(serial);
    inner.show_cursor();
    inner.focus(false, surface);
    inner.pointer_moved(x, y);
}

unsafe extern "C" fn pointer_leave(data: *mut c_void, _: *mut c_void, _: u32, _: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.pointer_serial = None;
}

unsafe extern "C" fn pointer_motion(data: *mut c_void, _: *mut c_void, _: u32, x: i32, y: i32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.pointer_moved(x, y);
}

unsafe extern "C" fn pointer_button_event(
    data: *mut c_void,
    _: *mut c_void,
    serial: u32,
    _time: u32,
    button: u32,
    state: u32,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.clipboard.serial = serial;
    if state == 1 {
        inner.clipboard.press = serial;
    }
    let button = pointer_button(button);
    inner.events.push(if state == 1 {
        Event::MouseDown(button)
    } else {
        Event::MouseUp(button)
    });
}

unsafe extern "C" fn pointer_axis(
    data: *mut c_void,
    _: *mut c_void,
    _time: u32,
    axis: u32,
    value: i32,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lines = (fixed(value) / -10.0) as f32;
    inner.events.push(if axis == 0 {
        Event::Scroll { x: 0.0, y: lines }
    } else {
        Event::Scroll { x: -lines, y: 0.0 }
    });
}

unsafe extern "C" fn pointer_frame(_: *mut c_void, _: *mut c_void) {}
unsafe extern "C" fn pointer_axis_source(_: *mut c_void, _: *mut c_void, _: u32) {}
unsafe extern "C" fn pointer_axis_stop(_: *mut c_void, _: *mut c_void, _: u32, _: u32) {}
unsafe extern "C" fn pointer_axis_discrete(_: *mut c_void, _: *mut c_void, _: u32, _: i32) {}

unsafe extern "C" fn keyboard_keymap(
    data: *mut c_void,
    _: *mut c_void,
    format: u32,
    fd: i32,
    size: u32,
) {
    const XKB_V1: u32 = 1;
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if format == XKB_V1 {
        inner.keyboard_layout = xkb::Keyboard::from_fd(fd, size);
    }
    // SAFETY: the compositor passed us ownership of `fd`.
    unsafe { close(fd) };
}

unsafe extern "C" fn keyboard_enter(
    data: *mut c_void,
    _: *mut c_void,
    _: u32,
    surface: *mut c_void,
    _: *mut c_void,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.focus(true, surface);
    inner.events.push(Event::Focused(true));
}

unsafe extern "C" fn keyboard_leave(data: *mut c_void, _: *mut c_void, _: u32, _: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.held = None;
    if let Some(layout) = &mut inner.keyboard_layout {
        layout.reset_compose();
    }
    inner.events.push(Event::Focused(false));
}

unsafe extern "C" fn keyboard_key(
    data: *mut c_void,
    _: *mut c_void,
    serial: u32,
    _time: u32,
    key: u32,
    state: u32,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.clipboard.serial = serial;
    let mapped = key_from_evdev(key);
    if state == 0 {
        if inner.held.as_ref().is_some_and(|held| held.scancode == key) {
            inner.held = None;
        }
        inner.events.push(Event::KeyUp {
            key: mapped,
            scancode: key,
        });
        return;
    }
    inner.events.push(Event::KeyDown {
        key: mapped,
        scancode: key,
        repeat: false,
    });
    inner.push_text(key);
    let repeats = match &inner.keyboard_layout {
        Some(layout) => layout.repeats(key),
        None => !mapped.is_modifier(),
    };
    inner.held = repeats.then(|| HeldKey {
        key: mapped,
        scancode: key,
        next: Instant::now() + inner.repeat_delay,
    });
}

unsafe extern "C" fn keyboard_modifiers(
    data: *mut c_void,
    _: *mut c_void,
    _serial: u32,
    depressed: u32,
    latched: u32,
    locked: u32,
    group: u32,
) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if let Some(layout) = &mut inner.keyboard_layout {
        layout.update_modifiers(depressed, latched, locked, group);
    }
}

unsafe extern "C" fn keyboard_repeat(data: *mut c_void, _: *mut c_void, rate: i32, delay: i32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    inner.repeat_rate = rate;
    inner.repeat_delay = Duration::from_millis(delay.max(0) as u64);
}

/// Makes the pointer and keyboard listeners of `inner` and returns the seat's.
fn input_listeners(
    inner: &mut Inner,
    keep: &mut impl FnMut(Vec<*const c_void>) -> *const c_void,
) -> *const c_void {
    inner.pointer_listener = keep(vec![
        pointer_enter as *const c_void,
        pointer_leave as *const c_void,
        pointer_motion as *const c_void,
        pointer_button_event as *const c_void,
        pointer_axis as *const c_void,
        pointer_frame as *const c_void,
        pointer_axis_source as *const c_void,
        pointer_axis_stop as *const c_void,
        pointer_axis_discrete as *const c_void,
    ]);
    inner.keyboard_listener = keep(vec![
        keyboard_keymap as *const c_void,
        keyboard_enter as *const c_void,
        keyboard_leave as *const c_void,
        keyboard_key as *const c_void,
        keyboard_modifiers as *const c_void,
        keyboard_repeat as *const c_void,
    ]);
    keep(vec![
        seat_capabilities as *const c_void,
        seat_name as *const c_void,
    ])
}

impl Window {
    pub(crate) fn open(options: &WindowOptions) -> Result<Window> {
        let layer = options.linux.layer.as_ref();
        if let Some(layer) = layer {
            check_layer_size(options.size, layer)?;
        }
        let lib = Box::new(Lib::load()?);
        // SAFETY: a null name connects to `$WAYLAND_DISPLAY`.
        let display = unsafe { (lib.connect)(std::ptr::null()) };
        if display.is_null() {
            return Err(window_error("no Wayland compositor is running"));
        }
        let interfaces = Box::new(interfaces());
        let mut inner = Box::new(Inner::new(
            &lib,
            &interfaces,
            options.size,
            options.resizable,
        ));
        let data: *mut Inner = &mut *inner;

        let mut listeners: Vec<Box<[*const c_void]>> = Vec::new();
        let mut keep = |entries: Vec<*const c_void>| -> *const c_void {
            let boxed = entries.into_boxed_slice();
            let pointer = boxed.as_ptr().cast();
            listeners.push(boxed);
            pointer
        };
        let registry_listener = keep(vec![
            registry_global as *const c_void,
            registry_remove as *const c_void,
        ]);
        let wm_base_listener = keep(vec![wm_base_ping as *const c_void]);
        let surface_listener = keep(vec![surface_configure as *const c_void]);
        let toplevel_listener = keep(vec![
            toplevel_configure as *const c_void,
            toplevel_close as *const c_void,
        ]);
        let decoration_listener = keep(vec![decoration_configure as *const c_void]);
        let scale_listener = keep(vec![preferred_scale as *const c_void]);
        let layer_listener = keep(vec![
            layer_configure as *const c_void,
            layer_closed as *const c_void,
        ]);
        inner.frame_listener = keep(vec![frame_done as *const c_void]);
        let grab_listener = keep(vec![grab_cleared as *const c_void]);
        inner.exported_listener = keep(vec![exported_handle as *const c_void]);
        let seat_listener = input_listeners(&mut inner, &mut keep);
        clipboard::listeners(&mut inner.clipboard, &mut keep);

        // SAFETY: `get_registry` is request 1 of wl_display; the registry listener has two entries.
        let registry = unsafe { marshal(&lib, display, 1, lib.registry, 1) };
        inner.registry = registry;
        add_listener(&lib, registry, registry_listener, data);
        // SAFETY: the display is connected.
        unsafe { (lib.roundtrip)(display) };

        let bind = |name: u32, interface: *const WlInterface, version: u32| -> *mut c_void {
            // SAFETY: `bind` is request 0 of wl_registry: name, interface name, version, new id.
            unsafe {
                (lib.marshal_flags)(
                    registry,
                    0,
                    interface,
                    version,
                    0,
                    name,
                    (*interface).name,
                    version,
                    std::ptr::null::<c_void>(),
                )
            }
        };
        let missing = |message: &str| {
            // SAFETY: nothing else uses the display after a failed open.
            unsafe { (lib.disconnect)(display) };
            Err(window_error(message))
        };
        let (Some(compositor_global), Some(wm_base_global)) = (inner.compositor, inner.wm_base)
        else {
            return missing("the compositor lacks wl_compositor or xdg_wm_base");
        };
        if layer.is_some() && inner.layer_shell.is_none() {
            return missing("the compositor lacks zwlr_layer_shell_v1");
        }
        let wanted = layer.and_then(|layer| layer.monitor.as_deref());
        // Kept until the surface is made, which is what needs its `wl_output`.
        let outputs = match wanted.map(|_| Outputs::bind(&lib, display)) {
            Some(Ok(outputs)) => Some(outputs),
            Some(Err(error)) => return missing(&error.to_string()),
            None => None,
        };
        let output = match (wanted, &outputs) {
            (Some(name), Some(outputs)) => outputs.proxy(name),
            _ => Some(std::ptr::null_mut()),
        };
        let Some(output) = output else {
            drop(outputs);
            return missing(&format!(
                "there is no monitor `{}`",
                wanted.unwrap_or_default()
            ));
        };
        let compositor = bind(compositor_global.0, lib.compositor, compositor_global.1);
        let wm_base = bind(wm_base_global.0, &*interfaces.wm_base.interface, 1);
        inner.wm_base_proxy = wm_base;
        add_listener(&lib, wm_base, wm_base_listener, data);
        if let Some((name, version)) = inner.cursor_manager {
            inner.cursor_manager_proxy = bind(name, &*interfaces.cursor_manager.interface, version);
        }
        if let Some((name, version)) = inner.blur_manager {
            inner.blur_manager_proxy = bind(name, &*interfaces.blur_manager.interface, version);
        }
        if let Some((name, version)) = inner.exporter {
            inner.exporter_proxy = bind(name, &*interfaces.exporter.interface, version);
        }
        if let Some((name, version)) = inner.seat {
            let seat = bind(name, lib.seat, version);
            inner.seat_proxy = seat;
            add_listener(&lib, seat, seat_listener, data);
            if let Some((name, version)) = inner.clipboard.manager {
                let manager = bind(name, lib.data_device_manager, version);
                clipboard::attach(&mut inner, manager, seat);
            }
        }
        let decoration_manager = inner
            .decoration_manager
            .map(|(name, version)| bind(name, &*interfaces.decoration_manager.interface, version));

        // SAFETY: `create_surface` is request 0 of wl_compositor.
        let surface = unsafe { marshal(&lib, compositor, 0, lib.surface, lib.version(compositor)) };
        let mut xdg_surface = std::ptr::null_mut();
        let mut toplevel = std::ptr::null_mut();
        let mut layer_shell = std::ptr::null_mut();
        let mut layer_surface = std::ptr::null_mut();
        if let (Some(layer), Some((name, version))) = (layer, inner.layer_shell) {
            layer_shell = bind(name, &*interfaces.layer_shell.interface, version);
            let namespace = namespace(layer);
            // SAFETY: `get_layer_surface` is request 0 of the shell (new id, wl_surface, output or
            // null, layer, namespace); the listener has its two entries and the connection keeps
            // it and `inner`.
            unsafe {
                layer_surface = (lib.marshal_flags)(
                    layer_shell,
                    0,
                    &*interfaces.layer_surface.interface,
                    version,
                    0,
                    std::ptr::null::<c_void>(),
                    surface,
                    output,
                    layer_number(layer.layer),
                    namespace.as_ptr(),
                );
                add_listener(&lib, layer_surface, layer_listener, data);
                set_layer_state(&lib, layer_surface, options.size, layer);
            }
        } else {
            // SAFETY: `get_xdg_surface` is request 2 of xdg_wm_base (new id, wl_surface);
            // `get_toplevel` is request 1 of xdg_surface.
            unsafe {
                xdg_surface = (lib.marshal_flags)(
                    wm_base,
                    2,
                    &*interfaces.xdg_surface.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    surface,
                );
                add_listener(&lib, xdg_surface, surface_listener, data);
                toplevel = marshal(&lib, xdg_surface, 1, &*interfaces.toplevel.interface, 1);
                add_listener(&lib, toplevel, toplevel_listener, data);
            }
        }
        let grab = layer.map_or(FocusGrab::None, |layer| layer.grab);
        if let Some((name, version)) = inner.grab_manager
            && grab != FocusGrab::None
        {
            inner.grab_kind = grab;
            inner.grab_manager_proxy = bind(name, &*interfaces.grab_manager.interface, version);
            // SAFETY: `create_grab` is request 0 of the manager (new id) and `add_surface` request 0
            // of the grab (wl_surface); the listener has the grab's one entry.
            unsafe {
                let interface = &*interfaces.grab.interface;
                inner.grab = marshal(&lib, inner.grab_manager_proxy, 0, interface, version);
                add_listener(&lib, inner.grab, grab_listener, data);
                (lib.marshal_flags)(inner.grab, 0, std::ptr::null(), version, 0, surface);
            }
            inner.grab_waits = true;
        }
        drop(outputs);
        // A scaled buffer needs the viewport to keep the window's size, so both or neither.
        let mut viewport = std::ptr::null_mut();
        let mut fractional_scale = std::ptr::null_mut();
        if let (Some(viewporter), Some(manager)) = (inner.viewporter, inner.scale_manager) {
            let viewporter = bind(viewporter.0, &*interfaces.viewporter.interface, 1);
            let manager = bind(manager.0, &*interfaces.scale_manager.interface, 1);
            // SAFETY: `get_viewport` and `get_fractional_scale` are request 1 of their managers
            // (new id, wl_surface).
            unsafe {
                viewport = (lib.marshal_flags)(
                    viewporter,
                    1,
                    &*interfaces.viewport.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    surface,
                );
                fractional_scale = (lib.marshal_flags)(
                    manager,
                    1,
                    &*interfaces.fractional_scale.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    surface,
                );
            }
            inner.viewport = viewport;
            add_listener(&lib, fractional_scale, scale_listener, data);
        }
        let mut decoration = std::ptr::null_mut();
        if let Some(manager) = decoration_manager.filter(|_| !toplevel.is_null()) {
            // SAFETY: `get_toplevel_decoration` is request 1 (new id, xdg_toplevel); `set_mode`
            // is request 1 of the decoration with one uint (2 = server side).
            unsafe {
                decoration = (lib.marshal_flags)(
                    manager,
                    1,
                    &*interfaces.decoration.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    toplevel,
                );
                add_listener(&lib, decoration, decoration_listener, data);
                (lib.marshal_flags)(decoration, 1, std::ptr::null(), 1, 0, 2u32);
            }
        }
        if !toplevel.is_null() {
            let title =
                std::ffi::CString::new(options.title.replace('\0', " ")).unwrap_or_default();
            let app_id = super::app_id(options);
            let limits = size_limits(options);
            // SAFETY: `set_title` and `set_app_id` are requests 2 and 3 of xdg_toplevel with a
            // string; `set_min_size`/`set_max_size` are requests 8 and 7 with two ints.
            unsafe {
                (lib.marshal_flags)(toplevel, 2, std::ptr::null(), 1, 0, title.as_ptr());
                (lib.marshal_flags)(toplevel, 3, std::ptr::null(), 1, 0, app_id.as_ptr());
                if let Some((w, h)) = limits.min {
                    (lib.marshal_flags)(toplevel, 8, std::ptr::null(), 1, 0, w, h);
                }
                if let Some((w, h)) = limits.max {
                    (lib.marshal_flags)(toplevel, 7, std::ptr::null(), 1, 0, w, h);
                }
            }
        }
        if options.blur_behind {
            inner.set_blur_behind(surface, true);
        }
        // SAFETY: `commit` is request 6 of wl_surface.
        unsafe { (lib.marshal_flags)(surface, 6, std::ptr::null(), lib.version(surface), 0) };
        let grabs = !inner.grab.is_null();
        let connection = Connection {
            lib,
            display,
            surface,
            xdg_surface,
            toplevel,
            decoration,
            layer_shell,
            layer_surface,
            viewport,
            fractional_scale,
            compositor,
            interfaces,
            inner: Box::into_raw(inner),
            _listeners: listeners,
        };
        connection.wait_until_configured()?;
        Ok(Window {
            connection: Arc::new(connection),
            transparent: options.transparent,
            whole_input: grab == FocusGrab::CloseOnClick && !grabs,
        })
    }

    pub(crate) fn set_input_region(&mut self, region: Option<[i32; 4]>) {
        if self.whole_input {
            return;
        }
        let connection = &self.connection;
        let lib = &connection.lib;
        // SAFETY: `create_region` is request 1 of wl_compositor; `add` (four ints) and the
        // destructor are requests 1 and 0 of wl_region; `set_input_region` is request 5 of
        // wl_surface with a region or null, which it copies.
        unsafe {
            let version = lib.version(connection.surface);
            let mut proxy = std::ptr::null_mut();
            if let Some([x, y, width, height]) = region {
                proxy = marshal(lib, connection.compositor, 1, lib.region, version);
                (lib.marshal_flags)(proxy, 1, std::ptr::null(), version, 0, x, y, width, height);
            }
            (lib.marshal_flags)(connection.surface, 5, std::ptr::null(), version, 0, proxy);
            if !proxy.is_null() {
                (lib.marshal_flags)(proxy, 0, std::ptr::null(), version, 1);
            }
        }
    }

    pub(crate) fn set_clipboard(&mut self, text: &str) {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        clipboard::set(unsafe { &mut *connection.inner }, text);
        // SAFETY: the display is connected.
        unsafe { (connection.lib.flush)(connection.display) };
    }

    pub(crate) fn start_drag(&mut self, drag: &FileDrag) -> bool {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        let started = clipboard::start_drag(
            unsafe { &mut *connection.inner },
            connection.compositor,
            connection.surface,
            drag,
        );
        // SAFETY: the display is connected.
        unsafe { (connection.lib.flush)(connection.display) };
        started
    }

    pub(crate) fn accept_files(&mut self, action: Option<DropAction>) {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        clipboard::accept(unsafe { &mut *connection.inner }, action);
        // SAFETY: the display is connected.
        unsafe { (connection.lib.flush)(connection.display) };
    }

    /// Files whose list arrived on another thread, which wakes the window with `waker`.
    pub(crate) fn take_dropped(&mut self) -> Option<Event> {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        let event = clipboard::take_dropped(unsafe { &mut *connection.inner })?;
        // SAFETY: the display is connected.
        unsafe { (connection.lib.flush)(connection.display) };
        Some(event)
    }

    pub(crate) fn set_waker(&mut self, waker: Waker) {
        // SAFETY: see `poll_events`.
        unsafe { (*self.connection.inner).clipboard.waker = Some(waker) };
    }

    pub(crate) fn clipboard(&mut self) -> Option<String> {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        clipboard::get(unsafe { &mut *connection.inner }, connection.display)
    }

    pub(crate) fn poll_events(
        &mut self,
        out: &mut Vec<Event>,
        timeout: Duration,
        wake: i32,
    ) -> Result<()> {
        let connection = &self.connection;
        // SAFETY: only this thread runs callbacks, and none runs while this reference is used.
        let until_repeat = unsafe { (*connection.inner).until_next_repeat(Instant::now()) };
        let timeout = until_repeat.map_or(timeout, |d| d.min(timeout));
        dispatch_waking(&connection.lib, connection.display, timeout, wake)?;
        // SAFETY: as above; `dispatch` has returned, so no callback runs.
        let inner = unsafe { &mut *connection.inner };
        inner.repeat_held_keys(Instant::now());
        inner.focus_changes.clear();
        out.append(&mut inner.events);
        Ok(())
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        // SAFETY: see `poll_events`.
        let inner = unsafe { &*self.connection.inner };
        pixel_size(inner.size, inner.scale)
    }

    pub(crate) fn scale(&self) -> f32 {
        // SAFETY: see `poll_events`.
        unsafe { (*self.connection.inner).scale as f32 / SCALE_UNIT as f32 }
    }

    pub(crate) fn set_title(&mut self, title: &str) {
        let title = std::ffi::CString::new(title.replace('\0', " ")).unwrap_or_default();
        let connection = &self.connection;
        if connection.toplevel.is_null() {
            return;
        }
        // SAFETY: `set_title` is request 2 of xdg_toplevel with one string.
        unsafe {
            (connection.lib.marshal_flags)(
                connection.toplevel,
                2,
                std::ptr::null(),
                1,
                0,
                title.as_ptr(),
            );
            (connection.lib.flush)(connection.display);
        }
    }

    pub(crate) fn set_cursor(&mut self, cursor: Cursor) {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        let inner = unsafe { &mut *connection.inner };
        inner.cursor = cursor;
        inner.show_cursor();
        // SAFETY: the display is connected.
        unsafe { (connection.lib.flush)(connection.display) };
    }

    pub(crate) fn set_blur_behind(&mut self, blur: bool) {
        let connection = &self.connection;
        // SAFETY: see `poll_events`.
        unsafe { (*connection.inner).set_blur_behind(connection.surface, blur) };
    }

    pub(crate) fn portal_handle(&mut self) -> Option<String> {
        let connection = &self.connection;
        let (lib, data) = (&connection.lib, connection.inner);
        // SAFETY: see `poll_events`; the reference ends before the roundtrip runs callbacks.
        let inner = unsafe { &mut *data };
        // Exporting anything but a toplevel is a protocol error.
        if inner.exporter_proxy.is_null() || connection.toplevel.is_null() {
            return None;
        }
        if inner.exported.is_null() {
            // SAFETY: `export_toplevel` is request 1 of zxdg_exporter_v2 (new id, wl_surface).
            let exported = unsafe {
                (lib.marshal_flags)(
                    inner.exporter_proxy,
                    1,
                    &*connection.interfaces.exported.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    connection.surface,
                )
            };
            if exported.is_null() {
                return None;
            }
            inner.exported = exported;
            add_listener(lib, exported, inner.exported_listener, data);
            // SAFETY: the display is connected, and the listener has the one entry of
            // zxdg_exported_v2.
            unsafe { (lib.roundtrip)(connection.display) };
        }
        // SAFETY: see `poll_events`; the roundtrip has returned, so no callback runs.
        let handle = unsafe { (*data).exported_handle.as_ref() };
        handle.map(|handle| format!("wayland:{handle}"))
    }

    pub(crate) fn request_frame(&mut self) {
        let connection = &self.connection;
        let lib = &connection.lib;
        // SAFETY: see `poll_events`.
        let inner = unsafe { &mut *connection.inner };
        if !inner.frame_callback.is_null() {
            return;
        }
        // SAFETY: `frame` is request 3 of wl_surface, creating one object; it applies to the next
        // commit, which presenting makes. The listener has the one entry of wl_callback.
        unsafe {
            inner.frame_callback = marshal(lib, connection.surface, 3, lib.callback, 1);
        }
        if !inner.frame_callback.is_null() {
            let (callback, listener) = (inner.frame_callback, inner.frame_listener);
            add_listener(lib, callback, listener, connection.inner);
        }
    }

    pub(crate) fn frame_ready(&self) -> bool {
        // SAFETY: see `poll_events`.
        unsafe { (*self.connection.inner).frame_callback.is_null() }
    }

    pub(crate) fn native_window(&self) -> NativeWindow {
        NativeWindow {
            handle: NativeHandle::Wayland {
                display: self.connection.display,
                surface: self.connection.surface,
            },
            size: self.size(),
            transparent: self.transparent,
            keep_alive: self.connection.clone(),
        }
    }
}

impl Connection {
    fn wait_until_configured(&self) -> Result<()> {
        for _ in 0..100 {
            // SAFETY: see `Window::poll_events`.
            let inner = unsafe { &*self.inner };
            if inner.configured {
                return Ok(());
            }
            if inner.events.contains(&Event::CloseRequested) {
                return Err(window_error("the compositor closed the surface"));
            }
            self.dispatch(Duration::from_millis(50))?;
        }
        Err(window_error("the compositor never configured the window"))
    }

    fn dispatch(&self, timeout: Duration) -> Result<()> {
        dispatch(&self.lib, self.display, timeout)
    }
}

/// Reads and dispatches the pending events of `display`, waiting up to `timeout` for the first.
pub(super) fn dispatch(lib: &Lib, display: *mut c_void, timeout: Duration) -> Result<()> {
    dispatch_waking(lib, display, timeout, -1)
}

/// `dispatch` that also returns once `wake` is readable; `-1` waits for the display only.
fn dispatch_waking(lib: &Lib, display: *mut c_void, timeout: Duration, wake: i32) -> Result<()> {
    let broke = || window_error("the Wayland connection broke");
    // SAFETY: standard libwayland read protocol on a connected display.
    unsafe {
        while (lib.prepare_read)(display) != 0 {
            if (lib.dispatch_pending)(display) < 0 {
                return Err(broke());
            }
        }
        (lib.flush)(display);
        if wait_readable((lib.get_fd)(display), wake, timeout) {
            if (lib.read_events)(display) < 0 {
                return Err(broke());
            }
        } else {
            (lib.cancel_read)(display);
        }
        if (lib.dispatch_pending)(display) < 0 {
            return Err(broke());
        }
    }
    Ok(())
}

impl Drop for Connection {
    fn drop(&mut self) {
        let lib = &self.lib;
        // SAFETY: destroys the objects this connection created, children before parents, then
        // closes the connection. Destructor requests are marshalled with the destroy flag.
        unsafe {
            let destroy = |proxy: *mut c_void, opcode: u32| {
                if !proxy.is_null() {
                    (lib.marshal_flags)(proxy, opcode, std::ptr::null(), lib.version(proxy), 1);
                }
            };
            destroy((*self.inner).exported, 0);
            destroy((*self.inner).exporter_proxy, 0);
            destroy((*self.inner).grab, 3);
            destroy((*self.inner).grab_manager_proxy, 1);
            destroy(self.fractional_scale, 0);
            destroy(self.viewport, 0);
            destroy(self.decoration, 0);
            destroy(self.toplevel, 0);
            destroy(self.xdg_surface, 0);
            destroy(self.layer_surface, 7);
            if !self.layer_shell.is_null() {
                // The `destroy` request came with version 3.
                if lib.version(self.layer_shell) >= 3 {
                    destroy(self.layer_shell, 1);
                } else {
                    (lib.proxy_destroy)(self.layer_shell);
                }
            }
            destroy(self.surface, 0);
            let mut inner = Box::from_raw(self.inner);
            clipboard::drop_proxies(&mut inner);
            if !inner.frame_callback.is_null() {
                (lib.proxy_destroy)(inner.frame_callback);
            }
            destroy(inner.cursor_device, 0);
            destroy(inner.cursor_manager_proxy, 0);
            destroy(inner.blur, 2);
            // The manager has no destructor request.
            for proxy in [
                inner.pointer,
                inner.keyboard,
                inner.seat_proxy,
                inner.blur_manager_proxy,
            ] {
                if !proxy.is_null() {
                    (lib.proxy_destroy)(proxy);
                }
            }
            destroy(inner.wm_base_proxy, 0);
            let _ = (self.compositor, inner.registry);
            let _ = (&self.interfaces, inner.resizable, inner.interfaces);
            drop(inner);
            (lib.flush)(self.display);
            (lib.disconnect)(self.display);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SizeLimits {
    min: Option<(i32, i32)>,
    max: Option<(i32, i32)>,
}

fn size_limits(options: &WindowOptions) -> SizeLimits {
    let clamp = |(w, h): (u32, u32)| (w.min(i32::MAX as u32) as i32, h.min(i32::MAX as u32) as i32);
    if !options.resizable {
        let fixed = clamp(options.size);
        SizeLimits {
            min: Some(fixed),
            max: Some(fixed),
        }
    } else {
        SizeLimits {
            min: options.min_size.map(clamp),
            max: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_limits_follow_resizable_and_min_size() {
        let default = WindowOptions::default();
        assert_eq!(
            size_limits(&default),
            SizeLimits {
                min: None,
                max: None
            }
        );

        let with_min = WindowOptions {
            min_size: Some((320, 240)),
            ..WindowOptions::default()
        };
        assert_eq!(
            size_limits(&with_min),
            SizeLimits {
                min: Some((320, 240)),
                max: None
            }
        );

        let fixed = WindowOptions {
            size: (640, 480),
            min_size: Some((320, 240)),
            resizable: false,
            ..WindowOptions::default()
        };
        assert_eq!(
            size_limits(&fixed),
            SizeLimits {
                min: Some((640, 480)),
                max: Some((640, 480))
            }
        );
    }

    #[test]
    fn a_stretched_layer_surface_needs_both_edges() {
        let mut layer = LayerOptions::default();
        layer.anchor.left = true;
        assert!(check_layer_size((0, 30), &layer).is_err());
        layer.anchor.right = true;
        assert!(check_layer_size((0, 30), &layer).is_ok());
        assert!(check_layer_size((0, 0), &layer).is_err());
    }

    #[test]
    fn the_buffer_has_the_scaled_size_rounded_half_up() {
        assert_eq!(pixel_size((800, 600), SCALE_UNIT), (800, 600));
        assert_eq!(pixel_size((801, 601), 150), (1001, 751));
        assert_eq!(pixel_size((1, 3), 180), (2, 5));
    }
}
