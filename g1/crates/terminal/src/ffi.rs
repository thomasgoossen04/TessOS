//! The part of libghostty-vt's C interface (`ghostty/vt.h`, major version 1) the crate uses:
//! plain data laid out as C has it, the constants, and the functions looked up once.

use std::ffi::c_void;
use std::sync::OnceLock;

use crate::Error;
use crate::sys::{self, Library};

pub(crate) type Handle = *mut c_void;

pub(crate) const SUCCESS: i32 = 0;

pub(crate) mod terminal_option {
    pub(crate) const USERDATA: i32 = 1;
    pub(crate) const WRITE_PTY: i32 = 2;
    pub(crate) const BELL: i32 = 3;
    pub(crate) const COLOR_FOREGROUND: i32 = 12;
    pub(crate) const COLOR_BACKGROUND: i32 = 13;
    pub(crate) const COLOR_CURSOR: i32 = 14;
    pub(crate) const COLOR_PALETTE: i32 = 15;
    pub(crate) const SELECTION: i32 = 22;
    pub(crate) const CLIPBOARD_WRITE: i32 = 27;
    pub(crate) const SCROLLBACK_MAX_BYTES: i32 = 28;
}

pub(crate) mod terminal_data {
    pub(crate) const ACTIVE_SCREEN: i32 = 6;
    pub(crate) const SCROLLBAR: i32 = 9;
    pub(crate) const MOUSE_TRACKING: i32 = 11;
    pub(crate) const TITLE: i32 = 12;
    pub(crate) const SELECTION: i32 = 31;
    pub(crate) const MODE: i32 = 37;
}

pub(crate) mod mode {
    pub(crate) const FOCUS_EVENT: u16 = 1004;
    pub(crate) const ALTERNATE_SCROLL: u16 = 1007;
    pub(crate) const CURSOR_KEYS: u16 = 1;
    pub(crate) const BRACKETED_PASTE: u16 = 2004;
    pub(crate) const SYNCHRONIZED_OUTPUT: u16 = 2026;
    pub(crate) const COLOR_SCHEME_REPORT: u16 = 2031;
}

pub(crate) mod render_data {
    pub(crate) const DIRTY: i32 = 3;
    pub(crate) const ROW_ITERATOR: i32 = 4;
    pub(crate) const COLORS: i32 = 19;
    pub(crate) const CURSOR: i32 = 18;
}

pub(crate) const RENDER_OPTION_DIRTY: i32 = 1;
pub(crate) const DIRTY_FALSE: i32 = 0;
pub(crate) const DIRTY_PARTIAL: i32 = 1;
pub(crate) const DIRTY_FULL: i32 = 2;

pub(crate) const ROW_DATA_DIRTY: i32 = 1;
pub(crate) const ROW_DATA_CELLS: i32 = 3;
pub(crate) const ROW_OPTION_DIRTY: i32 = 1;

pub(crate) mod cells_data {
    pub(crate) const RAW: i32 = 1;
    pub(crate) const STYLE: i32 = 2;
    pub(crate) const GRAPHEMES_LEN: i32 = 3;
    pub(crate) const GRAPHEMES_BUF: i32 = 4;
    pub(crate) const BG_COLOR: i32 = 5;
    pub(crate) const FG_COLOR: i32 = 6;
    pub(crate) const SELECTED: i32 = 7;
}

pub(crate) const CELL_DATA_WIDE: i32 = 3;

pub(crate) mod style_flag {
    pub(crate) const BOLD: u16 = 1 << 0;
    pub(crate) const ITALIC: u16 = 1 << 1;
    pub(crate) const FAINT: u16 = 1 << 2;
    pub(crate) const INVERSE: u16 = 1 << 4;
    pub(crate) const INVISIBLE: u16 = 1 << 5;
    pub(crate) const STRIKETHROUGH: u16 = 1 << 6;
    pub(crate) const UNDERLINE: u16 = 7 << 8;
}

pub(crate) const POINT_SCREEN: i32 = 2;
pub(crate) const SCROLL_BOTTOM: i32 = 1;
pub(crate) const SCROLL_DELTA: i32 = 2;

pub(crate) mod formatter_option {
    pub(crate) const UNWRAP: i32 = 2;
    pub(crate) const TRIM: i32 = 3;
    pub(crate) const SELECTION: i32 = 4;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct ColorRgb {
    pub(crate) r: u8,
    pub(crate) g: u8,
    pub(crate) b: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Str {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
}

#[repr(C)]
pub(crate) struct Style {
    colors: [u8; 12],
    pub(crate) flags: u16,
    reserved: u16,
}

#[repr(C)]
pub(crate) struct Codepoints {
    pub(crate) ptr: *mut u32,
    pub(crate) cap: usize,
    pub(crate) len: usize,
}

#[repr(C)]
pub(crate) struct RenderCursor {
    pub(crate) size: usize,
    pub(crate) in_viewport: bool,
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) wide_tail: bool,
    pub(crate) visible: bool,
    pub(crate) blinking: bool,
    pub(crate) password_input: bool,
    pub(crate) visual_style: i32,
}

#[repr(C)]
pub(crate) struct RenderColors {
    pub(crate) size: usize,
    pub(crate) background: ColorRgb,
    pub(crate) foreground: ColorRgb,
    pub(crate) cursor: ColorRgb,
    pub(crate) cursor_has_value: bool,
    pub(crate) palette: [ColorRgb; 256],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Scrollbar {
    pub(crate) total: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
}

#[repr(C)]
pub(crate) struct ScrollViewport {
    pub(crate) tag: i32,
    pub(crate) delta: isize,
    pub(crate) padding: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GridRef {
    node: *mut c_void,
    x: u16,
    y: u16,
}

impl GridRef {
    pub(crate) const EMPTY: GridRef = GridRef {
        node: std::ptr::null_mut(),
        x: 0,
        y: 0,
    };
}

/// The union member of `GhosttyPoint`, which C aligns to eight bytes.
#[repr(C, align(8))]
pub(crate) struct PointCoordinate {
    pub(crate) x: u16,
    pub(crate) y: u32,
}

#[repr(C)]
pub(crate) struct Point {
    pub(crate) tag: i32,
    pub(crate) coordinate: PointCoordinate,
    pub(crate) padding: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Selection {
    pub(crate) start: GridRef,
    pub(crate) end: GridRef,
    pub(crate) rectangle: bool,
}

#[repr(C)]
pub(crate) struct SelectWord {
    pub(crate) size: usize,
    pub(crate) at: GridRef,
    pub(crate) boundaries: *const u32,
    pub(crate) boundaries_len: usize,
}

#[repr(C)]
pub(crate) struct SelectLine {
    pub(crate) size: usize,
    pub(crate) at: GridRef,
    pub(crate) whitespace: *const u32,
    pub(crate) whitespace_len: usize,
    pub(crate) semantic_prompt_boundary: bool,
}

#[repr(C)]
pub(crate) struct ModeConfig {
    pub(crate) mode: u16,
    pub(crate) value: bool,
}

#[repr(C)]
pub(crate) struct MousePosition {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

#[repr(C)]
pub(crate) struct MouseSize {
    pub(crate) size: usize,
    pub(crate) screen_width: u32,
    pub(crate) screen_height: u32,
    pub(crate) cell_width: u32,
    pub(crate) cell_height: u32,
    pub(crate) padding: [u32; 4],
}

#[repr(C)]
pub(crate) struct ClipboardContent {
    pub(crate) mime: Str,
    pub(crate) data: Str,
}

#[repr(C)]
pub(crate) struct ClipboardWriteReply {
    pub(crate) size: usize,
    pub(crate) result: i32,
    pub(crate) remember: bool,
}

#[repr(C)]
pub(crate) struct ClipboardWrite {
    pub(crate) location: i32,
    pub(crate) contents: *const ClipboardContent,
    pub(crate) contents_len: usize,
    pub(crate) name: Str,
    pub(crate) granted: bool,
    pub(crate) can_remember: bool,
    pub(crate) context: *const c_void,
    pub(crate) reply:
        Option<unsafe extern "C" fn(*const ClipboardWrite, *const ClipboardWriteReply)>,
}

const _: () = {
    assert!(size_of::<Style>() == 16);
    #[cfg(target_pointer_width = "64")]
    {
        assert!(size_of::<GridRef>() == 16);
        assert!(size_of::<Point>() == 24);
        assert!(std::mem::offset_of!(Point, coordinate) == 8);
        assert!(std::mem::offset_of!(ScrollViewport, delta) == 8);
        assert!(std::mem::offset_of!(RenderColors, palette) == 18);
        assert!(size_of::<Selection>() == 40);
        assert!(size_of::<RenderCursor>() == 24);
        assert!(size_of::<RenderColors>() == 792);
        assert!(size_of::<ScrollViewport>() == 24);
        assert!(size_of::<MouseSize>() == 40);
        assert!(size_of::<ClipboardContent>() == 32);
        assert!(size_of::<ClipboardWriteReply>() == 16);
    }
};

macro_rules! api {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub(crate) struct Api {
            $(pub(crate) $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Api {
            fn from(library: Library) -> Result<Api, &'static str> {
                Ok(Api {
                    $($field: {
                        let name = $symbol;
                        let symbol = library.symbol(name);
                        if symbol.is_null() {
                            return Err(name.to_str().unwrap_or_default());
                        }
                        // SAFETY: the symbol is the function of this name, whose C signature
                        // the field's type mirrors.
                        unsafe {
                            std::mem::transmute::<
                                *const c_void,
                                unsafe extern "C" fn($($arg),*) $(-> $ret)?,
                            >(symbol)
                        }
                    },)*
                })
            }
        }
    };
}

api! {
    terminal_new = c"ghostty_terminal_new": fn(*const c_void, *mut Handle, u16, u16) -> i32;
    terminal_free = c"ghostty_terminal_free": fn(Handle);
    terminal_resize = c"ghostty_terminal_resize": fn(Handle, u16, u16, u32, u32) -> i32;
    terminal_set = c"ghostty_terminal_set": fn(Handle, i32, *const c_void) -> i32;
    terminal_get = c"ghostty_terminal_get": fn(Handle, i32, *mut c_void) -> i32;
    terminal_vt_write = c"ghostty_terminal_vt_write": fn(Handle, *const u8, usize);
    terminal_scroll = c"ghostty_terminal_scroll_viewport": fn(Handle, ScrollViewport) -> i32;
    terminal_grid_ref = c"ghostty_terminal_grid_ref": fn(Handle, Point, *mut GridRef) -> i32;
    select_word = c"ghostty_terminal_select_word":
        fn(Handle, *const SelectWord, *mut Selection) -> i32;
    select_line = c"ghostty_terminal_select_line":
        fn(Handle, *const SelectLine, *mut Selection) -> i32;
    select_all = c"ghostty_terminal_select_all": fn(Handle, *mut Selection) -> i32;
    render_new = c"ghostty_render_state_new": fn(*const c_void, *mut Handle) -> i32;
    render_free = c"ghostty_render_state_free": fn(Handle);
    render_update = c"ghostty_render_state_update": fn(Handle, Handle) -> i32;
    render_get = c"ghostty_render_state_get": fn(Handle, i32, *mut c_void) -> i32;
    render_set = c"ghostty_render_state_set": fn(Handle, i32, *const c_void) -> i32;
    rows_new = c"ghostty_render_state_row_iterator_new": fn(*const c_void, *mut Handle) -> i32;
    rows_free = c"ghostty_render_state_row_iterator_free": fn(Handle);
    rows_next = c"ghostty_render_state_row_iterator_next": fn(Handle) -> bool;
    row_get = c"ghostty_render_state_row_get": fn(Handle, i32, *mut c_void) -> i32;
    row_set = c"ghostty_render_state_row_set": fn(Handle, i32, *const c_void) -> i32;
    cells_new = c"ghostty_render_state_row_cells_new": fn(*const c_void, *mut Handle) -> i32;
    cells_free = c"ghostty_render_state_row_cells_free": fn(Handle);
    cells_next = c"ghostty_render_state_row_cells_next": fn(Handle) -> bool;
    cells_get = c"ghostty_render_state_row_cells_get": fn(Handle, i32, *mut c_void) -> i32;
    cell_get = c"ghostty_cell_get": fn(u64, i32, *mut c_void) -> i32;
    key_encoder_new = c"ghostty_key_encoder_new": fn(*const c_void, *mut Handle) -> i32;
    key_encoder_free = c"ghostty_key_encoder_free": fn(Handle);
    key_encoder_from_terminal = c"ghostty_key_encoder_set_from_terminal": fn(Handle, Handle) -> i32;
    key_encoder_encode = c"ghostty_key_encoder_encode":
        fn(Handle, Handle, *mut u8, usize, *mut usize) -> i32;
    key_event_new = c"ghostty_key_event_new": fn(*const c_void, *mut Handle) -> i32;
    key_event_free = c"ghostty_key_event_free": fn(Handle);
    key_event_action = c"ghostty_key_event_set_action": fn(Handle, i32) -> i32;
    key_event_key = c"ghostty_key_event_set_key": fn(Handle, i32) -> i32;
    key_event_mods = c"ghostty_key_event_set_mods": fn(Handle, u16) -> i32;
    key_event_consumed = c"ghostty_key_event_set_consumed_mods": fn(Handle, u16) -> i32;
    key_event_utf8 = c"ghostty_key_event_set_utf8": fn(Handle, Str) -> i32;
    key_event_unshifted = c"ghostty_key_event_set_unshifted_codepoint": fn(Handle, u32) -> i32;
    mouse_encoder_new = c"ghostty_mouse_encoder_new": fn(*const c_void, *mut Handle) -> i32;
    mouse_encoder_free = c"ghostty_mouse_encoder_free": fn(Handle);
    mouse_encoder_set = c"ghostty_mouse_encoder_set": fn(Handle, i32, *const c_void) -> i32;
    mouse_encoder_from_terminal =
        c"ghostty_mouse_encoder_set_from_terminal": fn(Handle, Handle) -> i32;
    mouse_encoder_encode = c"ghostty_mouse_encoder_encode":
        fn(Handle, Handle, *mut u8, usize, *mut usize) -> i32;
    mouse_event_new = c"ghostty_mouse_event_new": fn(*const c_void, *mut Handle) -> i32;
    mouse_event_free = c"ghostty_mouse_event_free": fn(Handle);
    mouse_event_action = c"ghostty_mouse_event_set_action": fn(Handle, i32) -> i32;
    mouse_event_button = c"ghostty_mouse_event_set_button": fn(Handle, i32) -> i32;
    mouse_event_clear_button = c"ghostty_mouse_event_clear_button": fn(Handle) -> i32;
    mouse_event_mods = c"ghostty_mouse_event_set_mods": fn(Handle, u16) -> i32;
    mouse_event_position = c"ghostty_mouse_event_set_position": fn(Handle, MousePosition) -> i32;
    formatter_new = c"ghostty_formatter_terminal_new":
        fn(*const c_void, *mut Handle, Handle) -> i32;
    formatter_set = c"ghostty_formatter_set": fn(Handle, i32, *const c_void) -> i32;
    formatter_format = c"ghostty_formatter_format_buf":
        fn(Handle, *mut u8, usize, *mut usize) -> i32;
    formatter_free = c"ghostty_formatter_free": fn(Handle);
}

/// The library, loaded on first use.
pub(crate) fn api() -> Result<&'static Api, Error> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    let loaded = API.get_or_init(|| {
        let library = sys::candidates()
            .iter()
            .find_map(|name| Library::open(name))
            .ok_or_else(|| {
                format!(
                    "not found; install it or set G1_GHOSTTY_VT to its path (looked for {})",
                    sys::NAMES.join(", ")
                )
            })?;
        Api::from(library).map_err(|name| format!("the library lacks {name}"))
    });
    match loaded {
        Ok(api) => Ok(api),
        Err(message) => Err(Error::Library {
            message: message.clone(),
        }),
    }
}
