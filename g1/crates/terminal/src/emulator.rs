//! `Emulator`: a libghostty-vt terminal behind a safe interface. Bytes from a program go in,
//! screens and replies come out. Selections and scrolling act on the visible rows.

use std::ffi::c_void;

use crate::Error;
use crate::ffi::{self, Api, Handle};
use crate::screen::{Cell, Colors, Cursor, CursorShape, Rgb, Screen, Scrollbar, Width};

/// What an [`Emulator`] starts with.
#[derive(Clone, Copy, Debug)]
pub struct EmulatorOptions {
    /// Memory for rows that scrolled off the top.
    pub scrollback_bytes: usize,
    pub colors: Colors,
}

impl Default for EmulatorOptions {
    fn default() -> EmulatorOptions {
        EmulatorOptions {
            scrollback_bytes: 16 << 20,
            colors: Colors::default(),
        }
    }
}

/// What a selection covers, from the visible cell it starts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Every cell from `anchor` to the cell given, as `(column, screen row)`; see
    /// [`Emulator::screen_cell`].
    Range {
        anchor: (u16, u32),
    },
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

/// A pointer event for a program that asked for the mouse.
#[derive(Clone, Copy, Debug)]
pub struct MouseEvent {
    pub action: MouseAction,
    /// 1 left, 2 right, 3 middle, 4 wheel up, 5 wheel down; 0 none.
    pub button: u8,
    /// Pixels from the terminal's top left corner.
    pub x: f32,
    pub y: f32,
    pub modifiers: g1_ui::Modifiers,
    /// Whether any button is held.
    pub pressed: bool,
}

/// What callbacks collect while bytes are processed.
#[derive(Default)]
struct Effects {
    replies: Vec<u8>,
    bell: bool,
    clipboard: Option<String>,
}

pub struct Emulator {
    pub(crate) api: &'static Api,
    pub(crate) terminal: Handle,
    render: Handle,
    rows: Handle,
    cells: Handle,
    pub(crate) key_encoder: Handle,
    pub(crate) key_event: Handle,
    mouse_encoder: Handle,
    mouse_event: Handle,
    /// Boxed: the library keeps its address.
    effects: Box<Effects>,
    size: (u16, u16),
    pub(crate) cell_pixels: (u32, u32),
    /// The next `update` reads every row: something other than output changed what shows.
    stale: bool,
}

// SAFETY: the handles are owned by this value alone and libghostty-vt has no thread affinity;
// `&mut` or ownership is needed for every call that uses them.
unsafe impl Send for Emulator {}

/// Empties a cell, keeping the room its text had.
fn blank(cell: &mut Cell) {
    let mut text = std::mem::take(&mut cell.text);
    text.clear();
    *cell = Cell {
        text,
        ..Cell::default()
    };
}

pub(crate) fn check(code: i32) -> Result<(), Error> {
    if code == ffi::SUCCESS {
        return Ok(());
    }
    Err(Error::Emulator { code })
}

unsafe extern "C" fn write_pty(_: Handle, userdata: *mut c_void, data: *const u8, len: usize) {
    // SAFETY: `userdata` is the emulator's `Effects`, and `data` holds `len` bytes.
    unsafe {
        let effects = &mut *userdata.cast::<Effects>();
        effects
            .replies
            .extend_from_slice(std::slice::from_raw_parts(data, len));
    }
}

unsafe extern "C" fn bell(_: Handle, userdata: *mut c_void) {
    // SAFETY: `userdata` is the emulator's `Effects`.
    unsafe { (*userdata.cast::<Effects>()).bell = true };
}

/// The bytes of a borrowed string.
///
/// # Safety
/// `string` describes memory that is valid for the returned lifetime.
unsafe fn bytes<'a>(string: ffi::Str) -> &'a [u8] {
    if string.ptr.is_null() {
        return &[];
    }
    // SAFETY: the caller vouches for the pointer and length.
    unsafe { std::slice::from_raw_parts(string.ptr, string.len) }
}

unsafe extern "C" fn clipboard_write(
    _: Handle,
    userdata: *mut c_void,
    write: *const ffi::ClipboardWrite,
) {
    // SAFETY: `userdata` is the emulator's `Effects`, and `write` and what it points to live for
    // this call.
    unsafe {
        let effects = &mut *userdata.cast::<Effects>();
        let write = &*write;
        let mut result = 2;
        for i in 0..write.contents_len {
            let content = &*write.contents.add(i);
            if bytes(content.mime).starts_with(b"text/plain") {
                effects.clipboard = Some(String::from_utf8_lossy(bytes(content.data)).into_owned());
                result = 0;
            }
        }
        if let Some(reply) = write.reply {
            let answer = ffi::ClipboardWriteReply {
                size: size_of::<ffi::ClipboardWriteReply>(),
                result,
                remember: false,
            };
            reply(write, &answer);
        }
    }
}

fn rgb(c: ffi::ColorRgb) -> Rgb {
    Rgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

fn color(c: Rgb) -> ffi::ColorRgb {
    ffi::ColorRgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

impl Emulator {
    pub fn new(columns: u16, rows: u16, options: EmulatorOptions) -> Result<Emulator, Error> {
        let api = ffi::api()?;
        let size = (columns.max(1), rows.max(1));
        let null = std::ptr::null_mut();
        // Handles are filled in one by one; `Drop` frees whichever exist if a call fails.
        let mut this = Emulator {
            api,
            terminal: null,
            render: null,
            rows: null,
            cells: null,
            key_encoder: null,
            key_event: null,
            mouse_encoder: null,
            mouse_event: null,
            effects: Box::default(),
            size,
            cell_pixels: (8, 16),
            stale: true,
        };
        let allocator = std::ptr::null();
        // SAFETY: each call writes one new handle; a null allocator is the default one.
        unsafe {
            check((api.terminal_new)(
                allocator,
                &mut this.terminal,
                size.0,
                size.1,
            ))?;
            check((api.render_new)(allocator, &mut this.render))?;
            check((api.rows_new)(allocator, &mut this.rows))?;
            check((api.cells_new)(allocator, &mut this.cells))?;
            check((api.key_encoder_new)(allocator, &mut this.key_encoder))?;
            check((api.key_event_new)(allocator, &mut this.key_event))?;
            check((api.mouse_encoder_new)(allocator, &mut this.mouse_encoder))?;
            check((api.mouse_event_new)(allocator, &mut this.mouse_event))?;
        }
        let userdata: *mut Effects = &mut *this.effects;
        this.set(ffi::terminal_option::USERDATA, userdata.cast())?;
        this.set(ffi::terminal_option::WRITE_PTY, write_pty as *const c_void)?;
        this.set(ffi::terminal_option::BELL, bell as *const c_void)?;
        this.set(
            ffi::terminal_option::CLIPBOARD_WRITE,
            clipboard_write as *const c_void,
        )?;
        let limit = options.scrollback_bytes;
        this.set(
            ffi::terminal_option::SCROLLBACK_MAX_BYTES,
            (&limit as *const usize).cast(),
        )?;
        this.set_colors(&options.colors)?;
        this.resize(size.0, size.1, this.cell_pixels)?;
        Ok(this)
    }

    /// `value` is what the option documents: a pointer, or the function or userdata itself.
    fn set(&mut self, option: i32, value: *const c_void) -> Result<(), Error> {
        // SAFETY: the terminal is live, and every caller passes the type the option takes.
        check(unsafe { (self.api.terminal_set)(self.terminal, option, value) })
    }

    fn get<T>(&self, data: i32, out: &mut T) -> bool {
        // SAFETY: the terminal is live, and every caller passes the type the data documents.
        let code = unsafe { (self.api.terminal_get)(self.terminal, data, (out as *mut T).cast()) };
        code == ffi::SUCCESS
    }

    /// Replaces the colors programs start from, for what is on the screen too. Colors a program set
    /// itself stay.
    pub fn set_colors(&mut self, colors: &Colors) -> Result<(), Error> {
        let palette = colors.palette().map(color);
        self.set(ffi::terminal_option::COLOR_PALETTE, palette.as_ptr().cast())?;
        for (option, value) in [
            (ffi::terminal_option::COLOR_FOREGROUND, colors.foreground),
            (ffi::terminal_option::COLOR_BACKGROUND, colors.background),
            (ffi::terminal_option::COLOR_CURSOR, colors.cursor),
        ] {
            let value = color(value);
            self.set(option, (&value as *const ffi::ColorRgb).cast())?;
        }
        self.stale = true;
        Ok(())
    }

    /// Processes what the program printed.
    pub fn write(&mut self, data: &[u8]) {
        // SAFETY: the terminal is live and `data` is valid; callbacks only touch `effects`, to
        // which no reference is held here.
        unsafe { (self.api.terminal_vt_write)(self.terminal, data.as_ptr(), data.len()) };
    }

    /// The answers the terminal owes the program, such as to a cursor position query.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.effects.replies)
    }

    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.effects.bell)
    }

    /// Text the program asked to put on the clipboard.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.effects.clipboard.take()
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn resize(
        &mut self,
        columns: u16,
        rows: u16,
        cell_pixels: (u32, u32),
    ) -> Result<(), Error> {
        let (columns, rows) = (columns.max(1), rows.max(1));
        // SAFETY: the terminal is live.
        check(unsafe {
            (self.api.terminal_resize)(self.terminal, columns, rows, cell_pixels.0, cell_pixels.1)
        })?;
        self.size = (columns, rows);
        self.cell_pixels = cell_pixels;
        self.stale = true;
        Ok(())
    }

    /// The window title the program set.
    pub fn title(&self) -> String {
        let mut title = ffi::Str {
            ptr: std::ptr::null(),
            len: 0,
        };
        if !self.get(ffi::terminal_data::TITLE, &mut title) {
            return String::new();
        }
        // SAFETY: the string is borrowed until the terminal changes, which `&self` rules out.
        String::from_utf8_lossy(unsafe { bytes(title) }).into_owned()
    }

    pub(crate) fn mode(&self, number: u16) -> bool {
        let mut config = ffi::ModeConfig {
            mode: number,
            value: false,
        };
        self.get(ffi::terminal_data::MODE, &mut config) && config.value
    }

    /// Whether the program draws on the alternate screen, which has no scrollback.
    pub fn on_alternate_screen(&self) -> bool {
        let mut screen = 0i32;
        self.get(ffi::terminal_data::ACTIVE_SCREEN, &mut screen) && screen == 1
    }

    /// Whether the program asked to get mouse events.
    pub fn wants_mouse(&self) -> bool {
        let mut tracking = false;
        self.get(ffi::terminal_data::MOUSE_TRACKING, &mut tracking) && tracking
    }

    /// Whether the program is between updates and asks not to be drawn halfway.
    pub(crate) fn holds_drawing(&self) -> bool {
        self.mode(ffi::mode::SYNCHRONIZED_OUTPUT)
    }

    fn scrollbar(&self) -> Scrollbar {
        let mut bar = ffi::Scrollbar::default();
        self.get(ffi::terminal_data::SCROLLBAR, &mut bar);
        Scrollbar {
            total: bar.total,
            offset: bar.offset,
            visible: bar.len,
        }
    }

    fn scroll_viewport(&mut self, tag: i32, delta: isize) {
        let how = ffi::ScrollViewport {
            tag,
            delta,
            padding: 0,
        };
        // SAFETY: the terminal is live.
        unsafe { (self.api.terminal_scroll)(self.terminal, how) };
        self.stale = true;
    }

    /// Moves the view by `rows`, up when negative.
    pub fn scroll(&mut self, rows: isize) {
        self.scroll_viewport(ffi::SCROLL_DELTA, rows);
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll_viewport(ffi::SCROLL_BOTTOM, 0);
    }

    /// The visible cell `(column, row)` as `(column, screen row)`, which scrolling does not move.
    pub fn screen_cell(&self, column: u16, row: u16) -> (u16, u32) {
        let row = self.scrollbar().offset + u64::from(row);
        (column, u32::try_from(row).unwrap_or(u32::MAX))
    }

    fn grid_ref(&self, cell: (u16, u32)) -> Option<ffi::GridRef> {
        let point = ffi::Point {
            tag: ffi::POINT_SCREEN,
            coordinate: ffi::PointCoordinate {
                x: cell.0.min(self.size.0 - 1),
                y: cell.1,
            },
            padding: 0,
        };
        let mut found = ffi::GridRef::EMPTY;
        // SAFETY: the terminal is live and `found` is writable.
        let code = unsafe { (self.api.terminal_grid_ref)(self.terminal, point, &mut found) };
        (code == ffi::SUCCESS).then_some(found)
    }

    fn install(&mut self, selection: Option<ffi::Selection>) {
        let value = selection
            .as_ref()
            .map_or(std::ptr::null(), |s| (s as *const ffi::Selection).cast());
        let _ = self.set(ffi::terminal_option::SELECTION, value);
        self.stale = true;
    }

    /// Selects what `selection` covers from the visible cell `(column, row)`.
    pub fn select(&mut self, selection: Selection, column: u16, row: u16) {
        let Some(at) = self.grid_ref(self.screen_cell(column, row)) else {
            return;
        };
        let mut out = ffi::Selection {
            start: at,
            end: at,
            rectangle: false,
        };
        // SAFETY: the terminal is live, the references were just taken, and null lists with a
        // length of zero ask for the default boundaries.
        let found = unsafe {
            match selection {
                Selection::Range { anchor } => match self.grid_ref(anchor) {
                    Some(start) => {
                        out.start = start;
                        true
                    }
                    None => false,
                },
                Selection::Word => {
                    let options = ffi::SelectWord {
                        size: size_of::<ffi::SelectWord>(),
                        at,
                        boundaries: std::ptr::null(),
                        boundaries_len: 0,
                    };
                    (self.api.select_word)(self.terminal, &options, &mut out) == ffi::SUCCESS
                }
                Selection::Line => {
                    let options = ffi::SelectLine {
                        size: size_of::<ffi::SelectLine>(),
                        at,
                        whitespace: std::ptr::null(),
                        whitespace_len: 0,
                        semantic_prompt_boundary: false,
                    };
                    (self.api.select_line)(self.terminal, &options, &mut out) == ffi::SUCCESS
                }
            }
        };
        self.install(found.then_some(out));
    }

    /// Selects everything, scrollback included.
    pub fn select_all(&mut self) {
        let mut out = ffi::Selection {
            start: ffi::GridRef::EMPTY,
            end: ffi::GridRef::EMPTY,
            rectangle: false,
        };
        // SAFETY: the terminal is live and `out` is writable.
        let code = unsafe { (self.api.select_all)(self.terminal, &mut out) };
        self.install((code == ffi::SUCCESS).then_some(out));
    }

    pub fn clear_selection(&mut self) {
        self.install(None);
    }

    /// The selected text, with wrapped lines joined.
    pub fn selection_text(&self) -> Option<String> {
        let mut selection = ffi::Selection {
            start: ffi::GridRef::EMPTY,
            end: ffi::GridRef::EMPTY,
            rectangle: false,
        };
        if !self.get(ffi::terminal_data::SELECTION, &mut selection) {
            return None;
        }
        let api = self.api;
        let mut formatter = std::ptr::null_mut();
        // SAFETY: the terminal is live and unchanged while the formatter and the selection's
        // references are used; each option gets the type it takes, and the second format call
        // writes into a buffer of the size the first asked for.
        unsafe {
            if (api.formatter_new)(std::ptr::null(), &mut formatter, self.terminal) != ffi::SUCCESS
            {
                return None;
            }
            let yes = true;
            let yes = (&yes as *const bool).cast();
            (api.formatter_set)(formatter, ffi::formatter_option::UNWRAP, yes);
            (api.formatter_set)(formatter, ffi::formatter_option::TRIM, yes);
            (api.formatter_set)(
                formatter,
                ffi::formatter_option::SELECTION,
                (&selection as *const ffi::Selection).cast(),
            );
            let mut needed = 0;
            (api.formatter_format)(formatter, std::ptr::null_mut(), 0, &mut needed);
            let mut text = vec![0; needed];
            let mut written = 0;
            let code =
                (api.formatter_format)(formatter, text.as_mut_ptr(), text.len(), &mut written);
            (api.formatter_free)(formatter);
            if code != ffi::SUCCESS {
                return None;
            }
            text.truncate(written);
            Some(String::from_utf8_lossy(&text).into_owned())
        }
    }

    /// The bytes that paste `text`: line breaks become Enter, control characters that could run
    /// commands are blanked, and programs that ask for it get the text marked as a paste.
    pub fn paste(&self, text: &str) -> Vec<u8> {
        let bracketed = self.mode(ffi::mode::BRACKETED_PASTE);
        let mut out = Vec::with_capacity(text.len() + 12);
        if bracketed {
            out.extend_from_slice(b"\x1b[200~");
        }
        for byte in text.replace("\r\n", "\n").bytes() {
            out.push(match byte {
                b'\n' if !bracketed => b'\r',
                b'\n' | b'\t' => byte,
                0..=0x1f | 0x7f => b' ',
                _ => byte,
            });
        }
        if bracketed {
            out.extend_from_slice(b"\x1b[201~");
        }
        out
    }

    /// The bytes that tell the program the terminal gained or lost focus, if it asked.
    pub fn focus(&self, focused: bool) -> Vec<u8> {
        if !self.mode(ffi::mode::FOCUS_EVENT) {
            return Vec::new();
        }
        if focused {
            b"\x1b[I".to_vec()
        } else {
            b"\x1b[O".to_vec()
        }
    }

    /// The bytes that tell the program whether the colors are dark or light, if it asked to hear of
    /// changes.
    pub fn color_scheme(&self, colors: &Colors) -> Vec<u8> {
        if !self.mode(ffi::mode::COLOR_SCHEME_REPORT) {
            return Vec::new();
        }
        if colors.is_dark() {
            b"\x1b[?997;1n".to_vec()
        } else {
            b"\x1b[?997;2n".to_vec()
        }
    }

    /// The arrow keys a wheel turn stands for in a full screen program that asked for no mouse.
    pub(crate) fn wheel_keys(&self, rows: isize) -> Vec<u8> {
        if !self.on_alternate_screen() || !self.mode(ffi::mode::ALTERNATE_SCROLL) {
            return Vec::new();
        }
        let key: &[u8] = match (rows < 0, self.mode(ffi::mode::CURSOR_KEYS)) {
            (true, false) => b"\x1b[A",
            (true, true) => b"\x1bOA",
            (false, false) => b"\x1b[B",
            (false, true) => b"\x1bOB",
        };
        key.repeat(rows.unsigned_abs())
    }

    /// The bytes for a pointer event, empty when the program did not ask for this one.
    pub fn mouse(&mut self, event: MouseEvent) -> Vec<u8> {
        let api = self.api;
        let size = ffi::MouseSize {
            size: size_of::<ffi::MouseSize>(),
            screen_width: u32::from(self.size.0) * self.cell_pixels.0,
            screen_height: u32::from(self.size.1) * self.cell_pixels.1,
            cell_width: self.cell_pixels.0,
            cell_height: self.cell_pixels.1,
            padding: [0; 4],
        };
        let action: i32 = match event.action {
            MouseAction::Press => 0,
            MouseAction::Release => 1,
            MouseAction::Motion => 2,
        };
        let pressed = event.pressed;
        let mut out = [0u8; 64];
        let mut written = 0;
        // SAFETY: the handles are live, each option gets the type it takes, and `out` has the
        // length passed.
        let code = unsafe {
            (api.mouse_encoder_from_terminal)(self.mouse_encoder, self.terminal);
            (api.mouse_encoder_set)(
                self.mouse_encoder,
                3,
                (&size as *const ffi::MouseSize).cast(),
            );
            (api.mouse_encoder_set)(self.mouse_encoder, 4, (&pressed as *const bool).cast());
            (api.mouse_event_action)(self.mouse_event, action);
            if event.button == 0 {
                (api.mouse_event_clear_button)(self.mouse_event);
            } else {
                (api.mouse_event_button)(self.mouse_event, i32::from(event.button));
            }
            (api.mouse_event_mods)(self.mouse_event, crate::input::mods(event.modifiers));
            (api.mouse_event_position)(
                self.mouse_event,
                ffi::MousePosition {
                    x: event.x,
                    y: event.y,
                },
            );
            (api.mouse_encoder_encode)(
                self.mouse_encoder,
                self.mouse_event,
                out.as_mut_ptr(),
                out.len(),
                &mut written,
            )
        };
        if code != ffi::SUCCESS {
            return Vec::new();
        }
        out[..written].to_vec()
    }

    /// The visible rows as they are now.
    pub fn screen(&mut self) -> Result<Screen, Error> {
        let mut screen = Screen::default();
        self.read_screen(&mut screen, false)?;
        Ok(screen)
    }

    /// Brings `screen` up to date, reading only the rows that changed since the call before, whose
    /// `screen` this has to be (or a new one). Returns whether anything in it changed.
    pub fn update(&mut self, screen: &mut Screen) -> Result<bool, Error> {
        self.read_screen(screen, true)
    }

    /// Fills `screen`. With `since`, only from the rows the library marked since the last such
    /// call, whose marks it then clears; otherwise from every row, leaving the marks alone.
    fn read_screen(&mut self, screen: &mut Screen, since: bool) -> Result<bool, Error> {
        let api = self.api;
        let (columns, rows) = self.size;
        let mut colors = ffi::RenderColors {
            size: size_of::<ffi::RenderColors>(),
            background: ffi::ColorRgb::default(),
            foreground: ffi::ColorRgb::default(),
            cursor: ffi::ColorRgb::default(),
            cursor_has_value: false,
            palette: [ffi::ColorRgb::default(); 256],
        };
        let mut cursor = ffi::RenderCursor {
            size: size_of::<ffi::RenderCursor>(),
            in_viewport: false,
            x: 0,
            y: 0,
            wide_tail: false,
            visible: false,
            blinking: false,
            password_input: false,
            visual_style: 0,
        };
        let mut dirty = ffi::DIRTY_FULL;
        let count = usize::from(columns) * usize::from(rows);
        let kept = since
            && !self.stale
            && (screen.columns, screen.rows) == (columns, rows)
            && screen.cells.len() == count;
        // SAFETY: the handles are live and each data kind is read into the type it documents.
        unsafe {
            check((api.render_update)(self.render, self.terminal))?;
            check((api.render_get)(
                self.render,
                ffi::render_data::COLORS,
                (&mut colors as *mut ffi::RenderColors).cast(),
            ))?;
            check((api.render_get)(
                self.render,
                ffi::render_data::CURSOR,
                (&mut cursor as *mut ffi::RenderCursor).cast(),
            ))?;
            let mut marked = ffi::DIRTY_FULL;
            let code = (api.render_get)(
                self.render,
                ffi::render_data::DIRTY,
                (&mut marked as *mut i32).cast(),
            );
            if kept && code == ffi::SUCCESS {
                dirty = marked;
            }
        }
        let all = dirty != ffi::DIRTY_FALSE && dirty != ffi::DIRTY_PARTIAL;
        let mut changed = all;
        // Until this read is through, the marks don't say what `screen` lacks.
        self.stale |= since;
        if all {
            screen.columns = columns;
            screen.rows = rows;
            screen.cells.resize_with(count, Cell::default);
        }
        if all || since && dirty != ffi::DIRTY_FALSE {
            // SAFETY: as above.
            unsafe {
                check((api.render_get)(
                    self.render,
                    ffi::render_data::ROW_ITERATOR,
                    (&mut self.rows as *mut Handle).cast(),
                ))?;
            }
            let clean = false;
            let mut read = 0;
            for row in screen.cells.chunks_mut(usize::from(columns)) {
                // SAFETY: the iterator belongs to the state updated above.
                if !unsafe { (api.rows_next)(self.rows) } {
                    break;
                }
                read += row.len();
                let mut marked = true;
                // SAFETY: the iterator is on a row, whose mark is a `bool`.
                unsafe {
                    let code = (api.row_get)(
                        self.rows,
                        ffi::ROW_DATA_DIRTY,
                        (&mut marked as *mut bool).cast(),
                    );
                    marked |= code != ffi::SUCCESS;
                    if since {
                        (api.row_set)(
                            self.rows,
                            ffi::ROW_OPTION_DIRTY,
                            (&clean as *const bool).cast(),
                        );
                    }
                }
                if !all && !marked {
                    continue;
                }
                changed = true;
                // SAFETY: `row` is filled from the row the iterator is on.
                unsafe {
                    check((api.row_get)(
                        self.rows,
                        ffi::ROW_DATA_CELLS,
                        (&mut self.cells as *mut Handle).cast(),
                    ))?;
                }
                let mut cells = row.iter_mut();
                for cell in cells.by_ref() {
                    // SAFETY: the cells belong to the current row.
                    if !unsafe { (api.cells_next)(self.cells) } {
                        blank(cell);
                        break;
                    }
                    self.read_cell(cell);
                }
                cells.for_each(blank);
            }
            if all {
                screen.cells[read..].iter_mut().for_each(blank);
            }
        }
        if since {
            let clean = ffi::DIRTY_FALSE;
            // SAFETY: the option takes the dirty state, an `int`-sized enum.
            unsafe {
                (api.render_set)(
                    self.render,
                    ffi::RENDER_OPTION_DIRTY,
                    (&clean as *const i32).cast(),
                );
            }
            self.stale = false;
        }
        let shape = match cursor.visual_style {
            0 => CursorShape::Bar,
            2 => CursorShape::Underline,
            3 => CursorShape::HollowBlock,
            _ => CursorShape::Block,
        };
        let cursor = (cursor.visible && cursor.in_viewport).then(|| Cursor {
            column: cursor.x - u16::from(cursor.wide_tail && cursor.x > 0),
            row: cursor.y,
            shape,
            color: colors.cursor_has_value.then(|| rgb(colors.cursor)),
        });
        let around = (
            cursor,
            rgb(colors.foreground),
            rgb(colors.background),
            self.scrollbar(),
        );
        let before = (
            screen.cursor,
            screen.foreground,
            screen.background,
            screen.scrollbar,
        );
        changed |= around != before;
        (
            screen.cursor,
            screen.foreground,
            screen.background,
            screen.scrollbar,
        ) = around;
        Ok(changed)
    }

    fn read<T>(&self, data: i32, out: &mut T) -> bool {
        // SAFETY: the iterator is on a cell and every caller passes the type the data documents.
        let code = unsafe { (self.api.cells_get)(self.cells, data, (out as *mut T).cast()) };
        code == ffi::SUCCESS
    }

    fn read_cell(&self, cell: &mut Cell) {
        blank(cell);
        let mut raw = 0u64;
        let mut wide = 0i32;
        if self.read(ffi::cells_data::RAW, &mut raw) {
            // SAFETY: `raw` is a cell of the current row and the width is an `int`-sized enum.
            unsafe {
                (self.api.cell_get)(raw, ffi::CELL_DATA_WIDE, (&mut wide as *mut i32).cast())
            };
        }
        cell.width = match wide {
            1 => Width::Two,
            2 | 3 => Width::Covered,
            _ => Width::One,
        };
        let mut length = 0u32;
        if self.read(ffi::cells_data::GRAPHEMES_LEN, &mut length) && length > 0 {
            let mut points = [0u32; 16];
            let mut buffer = ffi::Codepoints {
                ptr: points.as_mut_ptr(),
                cap: points.len(),
                len: 0,
            };
            if self.read(ffi::cells_data::GRAPHEMES_BUF, &mut buffer) {
                let used = buffer.len.min(points.len());
                let text = points[..used].iter().filter_map(|&p| char::from_u32(p));
                cell.text.extend(text);
            }
        }
        let mut value = ffi::ColorRgb::default();
        cell.foreground = self
            .read(ffi::cells_data::FG_COLOR, &mut value)
            .then(|| rgb(value));
        cell.background = self
            .read(ffi::cells_data::BG_COLOR, &mut value)
            .then(|| rgb(value));
        // SAFETY: all-zero is a valid style, the default one.
        let mut style: ffi::Style = unsafe { std::mem::zeroed() };
        if self.read(ffi::cells_data::STYLE, &mut style) {
            let has = |flag: u16| style.flags & flag != 0;
            cell.bold = has(ffi::style_flag::BOLD);
            cell.italic = has(ffi::style_flag::ITALIC);
            cell.faint = has(ffi::style_flag::FAINT);
            cell.inverse = has(ffi::style_flag::INVERSE);
            cell.invisible = has(ffi::style_flag::INVISIBLE);
            cell.strikethrough = has(ffi::style_flag::STRIKETHROUGH);
            cell.underline = has(ffi::style_flag::UNDERLINE);
        }
        let mut selected = false;
        cell.selected = self.read(ffi::cells_data::SELECTED, &mut selected) && selected;
    }
}

impl Drop for Emulator {
    fn drop(&mut self) {
        let api = self.api;
        let handles: [(Handle, unsafe extern "C" fn(Handle)); 8] = [
            (self.mouse_event, api.mouse_event_free),
            (self.mouse_encoder, api.mouse_encoder_free),
            (self.key_event, api.key_event_free),
            (self.key_encoder, api.key_encoder_free),
            (self.cells, api.cells_free),
            (self.rows, api.rows_free),
            (self.render, api.render_free),
            (self.terminal, api.terminal_free),
        ];
        for (handle, free) in handles {
            if !handle.is_null() {
                // SAFETY: each handle was made by the matching constructor and is freed once.
                unsafe { free(handle) };
            }
        }
    }
}
