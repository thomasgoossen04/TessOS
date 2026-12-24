//! An X11 window through `libX11`, loaded at runtime. Used when no Wayland compositor is
//! running (or when `LinuxOptions::x11` asks for it, which also works under XWayland).

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::compose::{Compose, Composed};
use super::keys::key_from_evdev;
use super::wait_readable;
use crate::error::{Error, Result};
use crate::sys::Library;
use crate::window::{Cursor, Event, MouseButton, NativeHandle, NativeWindow, WindowOptions};

#[repr(C)]
#[derive(Clone, Copy)]
union XEvent {
    kind: c_int,
    pad: [c_long; 24],
}

/// Xlib only reads the strings, though its header has them mutable.
#[repr(C)]
struct XClassHint {
    name: *const c_char,
    class: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XKeyEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    detail: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XConfigureEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    event: c_ulong,
    window: c_ulong,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    message_type: c_ulong,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XSelectionRequestEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    owner: c_ulong,
    requestor: c_ulong,
    selection: c_ulong,
    target: c_ulong,
    property: c_ulong,
    time: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XSelectionEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    requestor: c_ulong,
    selection: c_ulong,
    target: c_ulong,
    property: c_ulong,
    time: c_ulong,
}

struct Clipboard {
    selection: c_ulong,
    utf8: c_ulong,
    targets: c_ulong,
    property: c_ulong,
    /// What we answer requests with while we own the selection.
    content: String,
}

#[repr(C)]
#[derive(Default)]
struct XSizeHints {
    flags: c_long,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    min_width: c_int,
    min_height: c_int,
    max_width: c_int,
    max_height: c_int,
    width_inc: c_int,
    height_inc: c_int,
    min_aspect: [c_int; 2],
    max_aspect: [c_int; 2],
    base_width: c_int,
    base_height: c_int,
    win_gravity: c_int,
}

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const MOTION_NOTIFY: c_int = 6;
const FOCUS_IN: c_int = 9;
const FOCUS_OUT: c_int = 10;
const CONFIGURE_NOTIFY: c_int = 22;
const SELECTION_REQUEST: c_int = 30;
const SELECTION_NOTIFY: c_int = 31;
const XA_ATOM: c_ulong = 4;
const XA_STRING: c_ulong = 31;
const CLIENT_MESSAGE: c_int = 33;

const EVENT_MASK: c_long = 1 | 1 << 1 | 1 << 2 | 1 << 3 | 1 << 6 | 1 << 17 | 1 << 21;
const P_MIN_SIZE: c_long = 16;
const P_MAX_SIZE: c_long = 32;

/// `XVisualInfo` of `Xutil.h`.
#[repr(C)]
struct XVisualInfo {
    visual: *mut c_void,
    visual_id: c_ulong,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}

/// `XSetWindowAttributes` of `Xlib.h`.
#[repr(C)]
struct XSetWindowAttributes {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    colormap: c_ulong,
    cursor: c_ulong,
}

const TRUE_COLOR: c_int = 4;
const INPUT_OUTPUT: c_uint = 1;
/// `CWBackPixel | CWBorderPixel | CWColormap`.
const TRANSPARENT_ATTRIBUTES: c_ulong = 1 << 1 | 1 << 3 | 1 << 13;

struct Lib {
    _library: Library,
    open_display: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    close_display: unsafe extern "C" fn(*mut c_void) -> c_int,
    default_screen: unsafe extern "C" fn(*mut c_void) -> c_int,
    root_window: unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong,
    create_simple_window: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_uint,
        c_ulong,
        c_ulong,
    ) -> c_ulong,
    match_visual_info:
        unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, *mut XVisualInfo) -> c_int,
    create_colormap: unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_void, c_int) -> c_ulong,
    create_window: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_uint,
        c_int,
        c_uint,
        *mut c_void,
        c_ulong,
        *mut XSetWindowAttributes,
    ) -> c_ulong,
    destroy_window: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    map_window: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    select_input: unsafe extern "C" fn(*mut c_void, c_ulong, c_long) -> c_int,
    store_name: unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char) -> c_int,
    set_class_hint: unsafe extern "C" fn(*mut c_void, c_ulong, *mut XClassHint) -> c_int,
    intern_atom: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong,
    set_wm_protocols: unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_ulong, c_int) -> c_int,
    set_wm_normal_hints: unsafe extern "C" fn(*mut c_void, c_ulong, *mut XSizeHints),
    pending: unsafe extern "C" fn(*mut c_void) -> c_int,
    next_event: unsafe extern "C" fn(*mut c_void, *mut XEvent) -> c_int,
    peek_event: unsafe extern "C" fn(*mut c_void, *mut XEvent) -> c_int,
    lookup_string: unsafe extern "C" fn(
        *mut XKeyEvent,
        *mut c_char,
        c_int,
        *mut c_ulong,
        *mut c_void,
    ) -> c_int,
    set_selection_owner: unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, c_ulong) -> c_int,
    get_selection_owner: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_ulong,
    convert_selection:
        unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, c_ulong, c_ulong, c_ulong) -> c_int,
    change_property: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_ulong,
        c_ulong,
        c_int,
        c_int,
        *const u8,
        c_int,
    ) -> c_int,
    get_window_property: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_ulong,
        c_long,
        c_long,
        c_int,
        c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_ulong,
        *mut c_ulong,
        *mut *mut u8,
    ) -> c_int,
    send_event: unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_long, *mut XEvent) -> c_int,
    check_typed_window_event:
        unsafe extern "C" fn(*mut c_void, c_ulong, c_int, *mut XEvent) -> c_int,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
    flush: unsafe extern "C" fn(*mut c_void) -> c_int,
    connection_number: unsafe extern "C" fn(*mut c_void) -> c_int,
    resource_manager_string: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    create_font_cursor: unsafe extern "C" fn(*mut c_void, c_uint) -> c_ulong,
    define_cursor: unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong) -> c_int,
    create_bitmap_from_data:
        unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char, c_uint, c_uint) -> c_ulong,
    create_pixmap_cursor: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_ulong,
        *mut XColor,
        *mut XColor,
        c_uint,
        c_uint,
    ) -> c_ulong,
    free_pixmap: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
}

/// Xlib's `XColor`.
#[repr(C)]
#[derive(Default)]
struct XColor {
    pixel: c_ulong,
    red: u16,
    green: u16,
    blue: u16,
    flags: c_char,
    pad: c_char,
}

struct Shared {
    lib: Lib,
    display: *mut c_void,
    window: c_ulong,
}

// SAFETY: the display connection is only used by the owning `Window` for events; the Vulkan
// driver makes its own calls with the handles, which Xlib allows with `XInitThreads`-free single
// use per connection in practice for surface creation.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the window and display were created by `open` and are released once.
        unsafe {
            (self.lib.destroy_window)(self.display, self.window);
            (self.lib.close_display)(self.display);
        }
    }
}

pub(crate) struct Window {
    clipboard: Clipboard,
    shared: Arc<Shared>,
    size: (u32, u32),
    scale: f32,
    delete_atom: c_ulong,
    transparent: bool,
    /// The cursors made so far, which the server frees with the connection.
    cursors: Vec<(Cursor, c_ulong)>,
    compose: Compose,
}

/// The shape in the X cursor font, which Xlib replaces by that of the user's cursor theme. `None`
/// is no pointer.
fn cursor_shape(cursor: Cursor) -> Option<c_uint> {
    Some(match cursor {
        Cursor::Hidden => return None,
        Cursor::Default => 68,
        Cursor::Pointer => 60,
        Cursor::Text => 152,
        Cursor::Crosshair => 34,
        Cursor::Grab => 58,
        Cursor::Move | Cursor::Grabbing => 52,
        Cursor::NotAllowed => 24,
        Cursor::ResizeColumn => 108,
        Cursor::ResizeRow => 116,
    })
}

/// A cursor of one pixel that its own mask leaves out.
///
/// # Safety
/// `display` is open and `window` is on it.
unsafe fn blank_cursor(lib: &Lib, display: *mut c_void, window: c_ulong) -> c_ulong {
    let mut black = XColor::default();
    let color = &raw mut black;
    // SAFETY: the caller's promise; the bitmap reads one byte, and the cursor keeps its own copy.
    unsafe {
        let bits = (lib.create_bitmap_from_data)(display, window, c"".as_ptr(), 1, 1);
        let cursor = (lib.create_pixmap_cursor)(display, bits, bits, color, color, 0, 0);
        (lib.free_pixmap)(display, bits);
        cursor
    }
}

/// The scale desktops publish on X11: the `Xft.dpi` resource over the 96 dpi it defaults to.
fn dpi_scale(resources: &str) -> f32 {
    resources
        .lines()
        .find_map(|line| line.strip_prefix("Xft.dpi:"))
        .and_then(|value| value.trim().parse::<f32>().ok())
        .map(|dpi| dpi / 96.0)
        .filter(|scale| (0.5..=4.0).contains(scale))
        .unwrap_or(1.0)
}

fn window_error(message: &str) -> Error {
    Error::Window {
        message: message.into(),
    }
}

impl Window {
    pub(crate) fn open(options: &WindowOptions) -> Result<Window> {
        let library = Library::open(&["libX11.so.6", "libX11.so"])
            .ok_or_else(|| window_error("libX11 is not installed"))?;
        macro_rules! function {
            ($name:literal) => {{
                // SAFETY: the field this initializes has the signature of the named function.
                match unsafe { library.function($name) } {
                    Some(function) => function,
                    None => {
                        return Err(window_error(&format!(
                            "libX11 lacks {}",
                            $name.to_string_lossy()
                        )));
                    }
                }
            }};
        }
        let lib = Lib {
            open_display: function!(c"XOpenDisplay"),
            close_display: function!(c"XCloseDisplay"),
            default_screen: function!(c"XDefaultScreen"),
            root_window: function!(c"XRootWindow"),
            create_simple_window: function!(c"XCreateSimpleWindow"),
            match_visual_info: function!(c"XMatchVisualInfo"),
            create_colormap: function!(c"XCreateColormap"),
            create_window: function!(c"XCreateWindow"),
            destroy_window: function!(c"XDestroyWindow"),
            map_window: function!(c"XMapWindow"),
            select_input: function!(c"XSelectInput"),
            store_name: function!(c"XStoreName"),
            set_class_hint: function!(c"XSetClassHint"),
            intern_atom: function!(c"XInternAtom"),
            set_wm_protocols: function!(c"XSetWMProtocols"),
            set_wm_normal_hints: function!(c"XSetWMNormalHints"),
            pending: function!(c"XPending"),
            next_event: function!(c"XNextEvent"),
            peek_event: function!(c"XPeekEvent"),
            lookup_string: function!(c"XLookupString"),
            set_selection_owner: function!(c"XSetSelectionOwner"),
            get_selection_owner: function!(c"XGetSelectionOwner"),
            convert_selection: function!(c"XConvertSelection"),
            change_property: function!(c"XChangeProperty"),
            get_window_property: function!(c"XGetWindowProperty"),
            send_event: function!(c"XSendEvent"),
            check_typed_window_event: function!(c"XCheckTypedWindowEvent"),
            free: function!(c"XFree"),
            flush: function!(c"XFlush"),
            connection_number: function!(c"XConnectionNumber"),
            resource_manager_string: function!(c"XResourceManagerString"),
            create_font_cursor: function!(c"XCreateFontCursor"),
            define_cursor: function!(c"XDefineCursor"),
            create_bitmap_from_data: function!(c"XCreateBitmapFromData"),
            create_pixmap_cursor: function!(c"XCreatePixmapCursor"),
            free_pixmap: function!(c"XFreePixmap"),
            _library: library,
        };
        // SAFETY: a null name opens `$DISPLAY`.
        let display = unsafe { (lib.open_display)(std::ptr::null()) };
        if display.is_null() {
            return Err(window_error("cannot open the X display"));
        }
        // SAFETY: the display is open; the string is null or lives as long as the display.
        let scale = unsafe {
            let resources = (lib.resource_manager_string)(display);
            if resources.is_null() {
                1.0
            } else {
                dpi_scale(&CStr::from_ptr(resources).to_string_lossy())
            }
        };
        let pixels = |logical: u32| (logical as f32 * scale).round() as u32;
        let size = (pixels(options.size.0), pixels(options.size.1));
        let min_size = options.min_size.map(|(w, h)| (pixels(w), pixels(h)));
        let title = CString::new(options.title.replace('\0', " ")).unwrap_or_default();
        // A window has an alpha channel only with a visual of 32 bits, chosen when it is made.
        let argb = if options.transparent {
            let mut visual = std::mem::MaybeUninit::<XVisualInfo>::zeroed();
            // SAFETY: the display is open and the call fills `visual` when it returns non-zero.
            let found = unsafe {
                let screen = (lib.default_screen)(display);
                (lib.match_visual_info)(display, screen, 32, TRUE_COLOR, visual.as_mut_ptr())
            };
            if found == 0 {
                // SAFETY: the display is open and closed once.
                unsafe { (lib.close_display)(display) };
                return Err(window_error(
                    "the X server has no visual with an alpha channel",
                ));
            }
            // SAFETY: zeroed is a valid value, and the call filled it.
            Some(unsafe { visual.assume_init() })
        } else {
            None
        };
        let app_id = super::app_id(options);
        // SAFETY: the display is open; every pointer passed below is valid for its call.
        let (window, delete_atom) = unsafe {
            let screen = (lib.default_screen)(display);
            let root = (lib.root_window)(display, screen);
            let window = match &argb {
                None => (lib.create_simple_window)(display, root, 0, 0, size.0, size.1, 0, 0, 0),
                Some(info) => {
                    let mut attributes: XSetWindowAttributes = std::mem::zeroed();
                    attributes.colormap = (lib.create_colormap)(display, root, info.visual, 0);
                    (lib.create_window)(
                        display,
                        root,
                        0,
                        0,
                        size.0,
                        size.1,
                        0,
                        info.depth,
                        INPUT_OUTPUT,
                        info.visual,
                        TRANSPARENT_ATTRIBUTES,
                        &mut attributes,
                    )
                }
            };
            (lib.select_input)(display, window, EVENT_MASK);
            (lib.store_name)(display, window, title.as_ptr());
            let mut class = XClassHint {
                name: app_id.as_ptr(),
                class: app_id.as_ptr(),
            };
            (lib.set_class_hint)(display, window, &mut class);
            let mut delete_atom = (lib.intern_atom)(display, c"WM_DELETE_WINDOW".as_ptr(), 0);
            (lib.set_wm_protocols)(display, window, &mut delete_atom, 1);
            if let Some(mut hints) = size_hints(size, min_size, options.resizable) {
                (lib.set_wm_normal_hints)(display, window, &mut hints);
            }
            (lib.map_window)(display, window);
            (lib.flush)(display);
            (window, delete_atom)
        };
        // SAFETY: the display is open and the names are C strings.
        let atom = |name: &CStr| unsafe { (lib.intern_atom)(display, name.as_ptr(), 0) };
        let clipboard = Clipboard {
            selection: atom(c"CLIPBOARD"),
            utf8: atom(c"UTF8_STRING"),
            targets: atom(c"TARGETS"),
            property: atom(c"G1_CLIPBOARD"),
            content: String::new(),
        };
        Ok(Window {
            clipboard,
            shared: Arc::new(Shared {
                lib,
                display,
                window,
            }),
            size,
            scale,
            delete_atom,
            transparent: options.transparent,
            cursors: Vec::new(),
            compose: Compose::default(),
        })
    }

    pub(crate) fn set_clipboard(&mut self, text: &str) {
        self.clipboard.content = text.to_owned();
        let Shared {
            lib,
            display,
            window,
        } = &*self.shared;
        // SAFETY: the display and window are open; time 0 is `CurrentTime`.
        unsafe {
            (lib.set_selection_owner)(*display, self.clipboard.selection, *window, 0);
            (lib.flush)(*display);
        }
    }

    /// Asks the selection's owner for text and waits for the answer. Transfers in increments, which
    /// owners use for very large texts, read as nothing.
    pub(crate) fn clipboard(&mut self) -> Option<String> {
        let Shared {
            lib,
            display,
            window,
        } = &*self.shared;
        let (display, window) = (*display, *window);
        let clipboard = &self.clipboard;
        // SAFETY: the display and window are open, and each pointer is valid for its call.
        unsafe {
            if (lib.get_selection_owner)(display, clipboard.selection) == window {
                return Some(clipboard.content.clone());
            }
            (lib.convert_selection)(
                display,
                clipboard.selection,
                clipboard.utf8,
                clipboard.property,
                window,
                0,
            );
            (lib.flush)(display);
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut event = XEvent { pad: [0; 24] };
            while (lib.check_typed_window_event)(display, window, SELECTION_NOTIFY, &mut event) == 0
            {
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let notify: XSelectionEvent = *(&event as *const XEvent).cast();
            if notify.property == 0 {
                return None;
            }
            let (mut kind, mut format, mut items, mut rest) = (0, 0, 0, 0);
            let mut data = std::ptr::null_mut();
            let status = (lib.get_window_property)(
                display,
                window,
                notify.property,
                0,
                1 << 22,
                1,
                0,
                &mut kind,
                &mut format,
                &mut items,
                &mut rest,
                &mut data,
            );
            if status != 0 || data.is_null() {
                return None;
            }
            let text = (format == 8 && kind == clipboard.utf8).then(|| {
                let bytes = std::slice::from_raw_parts(data, items as usize);
                String::from_utf8_lossy(bytes).into_owned()
            });
            (lib.free)(data.cast());
            text
        }
    }

    fn answer(&self, request: &XSelectionRequestEvent) {
        let Shared { lib, display, .. } = &*self.shared;
        let display = *display;
        let clipboard = &self.clipboard;
        let property = match request.property {
            0 => request.target,
            property => property,
        };
        let mut reply = XEvent { pad: [0; 24] };
        // SAFETY: the display is open; the property data has the length and format passed, and
        // `reply` is large enough for the selection event written into it.
        unsafe {
            let mut answered = property;
            if request.target == clipboard.targets {
                let types = [clipboard.targets, clipboard.utf8, XA_STRING];
                (lib.change_property)(
                    display,
                    request.requestor,
                    property,
                    XA_ATOM,
                    32,
                    0,
                    types.as_ptr().cast(),
                    types.len() as c_int,
                );
            } else if request.target == clipboard.utf8 || request.target == XA_STRING {
                (lib.change_property)(
                    display,
                    request.requestor,
                    property,
                    request.target,
                    8,
                    0,
                    clipboard.content.as_ptr(),
                    c_int::try_from(clipboard.content.len()).unwrap_or(0),
                );
            } else {
                answered = 0;
            }
            (&mut reply as *mut XEvent)
                .cast::<XSelectionEvent>()
                .write(XSelectionEvent {
                    kind: SELECTION_NOTIFY,
                    serial: 0,
                    send_event: 1,
                    display,
                    requestor: request.requestor,
                    selection: request.selection,
                    target: request.target,
                    property: answered,
                    time: request.time,
                });
            (lib.send_event)(display, request.requestor, 0, 0, &mut reply);
            (lib.flush)(display);
        }
    }

    pub(crate) fn poll_events(
        &mut self,
        out: &mut Vec<Event>,
        timeout: Duration,
        wake: i32,
    ) -> Result<()> {
        let shared = self.shared.clone();
        let lib = &shared.lib;
        let display = shared.display;
        // SAFETY: the display is open.
        unsafe {
            (lib.flush)(display);
            if (lib.pending)(display) == 0 && !timeout.is_zero() {
                wait_readable((lib.connection_number)(display), wake, timeout);
            }
            let mut repeating = false;
            while (lib.pending)(display) > 0 {
                let mut event = XEvent { pad: [0; 24] };
                (lib.next_event)(display, &mut event);
                if event.kind == KEY_RELEASE && self.is_autorepeat(&event) {
                    repeating = true;
                    continue;
                }
                self.translate(&event, repeating, out);
                repeating = false;
            }
        }
        Ok(())
    }

    /// X11 repeats a held key as a release and a press with the same time.
    fn is_autorepeat(&self, release: &XEvent) -> bool {
        let lib = &self.shared.lib;
        // SAFETY: the display is open, an event is pending, and both events are key events.
        unsafe {
            if (lib.pending)(self.shared.display) == 0 {
                return false;
            }
            let mut next = XEvent { pad: [0; 24] };
            (lib.peek_event)(self.shared.display, &mut next);
            let release: XKeyEvent = *(release as *const XEvent).cast();
            let press: XKeyEvent = *(&next as *const XEvent).cast();
            next.kind == KEY_PRESS && press.detail == release.detail && press.time == release.time
        }
    }

    fn text(&mut self, key: &XKeyEvent) -> Option<String> {
        /// Control, Mod1 (Alt) and Mod4 (Meta).
        const SHORTCUT_MODIFIERS: c_uint = 1 << 2 | 1 << 3 | 1 << 6;
        let mut key = *key;
        let mut keysym: c_ulong = 0;
        let mut buffer = [0u8; 32];
        // SAFETY: the buffer's length is passed; XLookupString writes Latin-1 bytes into it.
        let written = unsafe {
            (self.shared.lib.lookup_string)(
                &mut key,
                buffer.as_mut_ptr().cast(),
                buffer.len() as c_int,
                &mut keysym,
                std::ptr::null_mut(),
            )
        };
        let mut before = String::new();
        if key.state & SHORTCUT_MODIFIERS == 0 {
            match self.compose.feed(keysym as u32) {
                Composed::Own => {}
                Composed::Nothing => return None,
                Composed::Before(text) => before = text,
                Composed::Text(text) => return Some(text),
            }
        }
        let written = usize::try_from(written).ok()?.min(buffer.len());
        let text: String = buffer[..written].iter().map(|&b| char::from(b)).collect();
        super::xkb::printable(&text).map(|text| before + &text)
    }

    fn translate(&mut self, event: &XEvent, repeat: bool, out: &mut Vec<Event>) {
        // SAFETY: every X event starts with its type, and each cast below matches that type.
        unsafe {
            match event.kind {
                KEY_PRESS | KEY_RELEASE => {
                    let key: XKeyEvent = *(event as *const XEvent).cast();
                    let scancode = key.detail.saturating_sub(8);
                    let mapped = key_from_evdev(scancode);
                    if event.kind == KEY_RELEASE {
                        out.push(Event::KeyUp {
                            key: mapped,
                            scancode,
                        });
                    } else {
                        out.push(Event::KeyDown {
                            key: mapped,
                            scancode,
                            repeat,
                        });
                        out.extend(self.text(&key).map(Event::Text));
                    }
                }
                BUTTON_PRESS | BUTTON_RELEASE => {
                    let button: XKeyEvent = *(event as *const XEvent).cast();
                    let pressed = event.kind == BUTTON_PRESS;
                    match button.detail {
                        4 | 5 if pressed => out.push(Event::Scroll {
                            x: 0.0,
                            y: if button.detail == 4 { 1.0 } else { -1.0 },
                        }),
                        6 | 7 if pressed => out.push(Event::Scroll {
                            x: if button.detail == 6 { -1.0 } else { 1.0 },
                            y: 0.0,
                        }),
                        4..=7 => {}
                        detail => {
                            let mapped = match detail {
                                1 => MouseButton::Left,
                                2 => MouseButton::Middle,
                                3 => MouseButton::Right,
                                other => MouseButton::Other(other as u16),
                            };
                            out.push(if pressed {
                                Event::MouseDown(mapped)
                            } else {
                                Event::MouseUp(mapped)
                            });
                        }
                    }
                }
                MOTION_NOTIFY => {
                    let motion: XKeyEvent = *(event as *const XEvent).cast();
                    out.push(Event::MouseMoved {
                        x: f64::from(motion.x),
                        y: f64::from(motion.y),
                    });
                }
                SELECTION_REQUEST => {
                    let request: XSelectionRequestEvent = *(event as *const XEvent).cast();
                    self.answer(&request);
                }
                FOCUS_IN | FOCUS_OUT => {
                    self.compose.reset();
                    out.push(Event::Focused(event.kind == FOCUS_IN));
                }
                CONFIGURE_NOTIFY => {
                    let configure: XConfigureEvent = *(event as *const XEvent).cast();
                    let size = (
                        configure.width.max(0) as u32,
                        configure.height.max(0) as u32,
                    );
                    if size != self.size && size.0 > 0 && size.1 > 0 {
                        self.size = size;
                        out.push(Event::Resized {
                            width: size.0,
                            height: size.1,
                        });
                    }
                }
                CLIENT_MESSAGE => {
                    let message: XClientMessageEvent = *(event as *const XEvent).cast();
                    if message.data[0] as c_ulong == self.delete_atom {
                        out.push(Event::CloseRequested);
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    pub(crate) fn set_title(&mut self, title: &str) {
        let title = CString::new(title.replace('\0', " ")).unwrap_or_default();
        // SAFETY: the display and window are open.
        unsafe {
            (self.shared.lib.store_name)(self.shared.display, self.shared.window, title.as_ptr());
            (self.shared.lib.flush)(self.shared.display);
        }
    }

    pub(crate) fn set_cursor(&mut self, cursor: Cursor) {
        let Shared {
            lib,
            display,
            window,
        } = &*self.shared;
        let made = self.cursors.iter().find(|(c, _)| *c == cursor);
        let id = made.map(|&(_, id)| id).unwrap_or_else(|| {
            // SAFETY: the display and window are open.
            let id = unsafe {
                match cursor_shape(cursor) {
                    Some(shape) => (lib.create_font_cursor)(*display, shape),
                    None => blank_cursor(lib, *display, *window),
                }
            };
            self.cursors.push((cursor, id));
            id
        });
        // SAFETY: the display and window are open, and the cursor is never freed before them.
        unsafe {
            (lib.define_cursor)(*display, *window, id);
            (lib.flush)(*display);
        }
    }

    pub(crate) fn portal_handle(&self) -> String {
        format!("x11:{:x}", self.shared.window)
    }

    pub(crate) fn native_window(&self) -> NativeWindow {
        NativeWindow {
            handle: NativeHandle::Xlib {
                display: self.shared.display,
                #[allow(
                    clippy::unnecessary_cast,
                    reason = "c_ulong is 32 bits on 32-bit targets"
                )]
                window: self.shared.window as u64,
            },
            size: self.size,
            transparent: self.transparent,
            keep_alive: self.shared.clone(),
        }
    }
}

fn size_hints(
    size: (u32, u32),
    min_size: Option<(u32, u32)>,
    resizable: bool,
) -> Option<XSizeHints> {
    let clamp = |v: u32| v.min(c_int::MAX as u32) as c_int;
    if !resizable {
        Some(XSizeHints {
            flags: P_MIN_SIZE | P_MAX_SIZE,
            min_width: clamp(size.0),
            min_height: clamp(size.1),
            max_width: clamp(size.0),
            max_height: clamp(size.1),
            ..XSizeHints::default()
        })
    } else {
        min_size.map(|(w, h)| XSizeHints {
            flags: P_MIN_SIZE,
            min_width: clamp(w),
            min_height: clamp(h),
            ..XSizeHints::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_hints_follow_resizable_and_min_size() {
        assert!(size_hints((800, 600), None, true).is_none());

        let min = size_hints((800, 600), Some((480, 360)), true).expect("min hint");
        assert_eq!(min.flags, P_MIN_SIZE);
        assert_eq!((min.min_width, min.min_height), (480, 360));
        assert_eq!((min.max_width, min.max_height), (0, 0));

        let fixed = size_hints((800, 600), Some((480, 360)), false).expect("fixed hint");
        assert_eq!(fixed.flags, P_MIN_SIZE | P_MAX_SIZE);
        assert_eq!((fixed.min_width, fixed.min_height), (800, 600));
        assert_eq!((fixed.max_width, fixed.max_height), (800, 600));
    }

    #[test]
    fn the_dpi_resource_becomes_a_scale() {
        assert_eq!(dpi_scale("Xcursor.size:\t24\nXft.dpi:\t144\n"), 1.5);
        assert_eq!(dpi_scale("Xft.dpi:\tnone\n"), 1.0);
        assert_eq!(dpi_scale(""), 1.0);
    }
}
