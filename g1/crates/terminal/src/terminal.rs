//! `Terminal`: a program on a pseudoterminal, shown and driven by a `g1-ui` view. One thread feeds
//! what the program prints into the emulator and another writes to it, so it keeps running while
//! its view is hidden.

use std::io::{Read, Write};
use std::process::{Command, ExitStatus};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use g1_core::Mutex;
use g1_proc::{Pty, PtySize, spawn_pty};
use g1_ui::{
    Cx, DrawCommand, DropAction, Element, ElementId, Font, InputEvent, Key, Modifiers, MouseButton,
    Point, Rect, Waker, canvas,
};

use crate::Error;
use crate::draw::{Fonts, Look, Metrics, draw};
use crate::emulator::{Emulator, EmulatorOptions, MouseAction, MouseEvent, Selection};
use crate::input::types_text;
use crate::screen::{Colors, Screen};

/// Rows one wheel line scrolls.
const WHEEL_ROWS: f32 = 3.0;
const DOUBLE_CLICK: f64 = 0.4;
/// How long a program may hold back drawing while it updates.
const LONGEST_HOLD: f64 = 0.2;

#[derive(Clone, Debug)]
pub struct TerminalOptions {
    /// Used for every style; `None` picks a monospace family of the system.
    pub font: Option<Font>,
    /// Logical pixels.
    pub font_size: f32,
    pub colors: Colors,
    pub scrollback_bytes: usize,
    /// Whether the program may set the clipboard with `OSC 52`.
    pub clipboard_write: bool,
}

impl Default for TerminalOptions {
    fn default() -> TerminalOptions {
        let emulator = EmulatorOptions::default();
        TerminalOptions {
            font: None,
            font_size: 14.0,
            colors: emulator.colors,
            scrollback_bytes: emulator.scrollback_bytes,
            clipboard_write: true,
        }
    }
}

struct Shared {
    emulator: Emulator,
    waker: Waker,
    /// The program's output has ended.
    ended: bool,
}

#[derive(Clone, Copy, Default)]
struct Click {
    time: f64,
    cell: (u16, u16),
    count: u8,
}

/// What the widget remembers about the pointer and keyboard between frames.
#[derive(Default)]
struct Held {
    modifiers: Modifiers,
    mouse: Point,
    /// Where a selection being dragged started.
    anchor: Option<(u16, u32)>,
    /// The button a program that asked for the mouse saw go down.
    button: u8,
    click: Click,
    motion: (u16, u16),
    /// Wheel rows not yet a whole one.
    wheel: f32,
}

/// The program of a terminal that isn't a child of this process, such as one on another computer.
pub trait Remote: Send {
    fn resize(&mut self, columns: u16, rows: u16);
    /// How the program ended, once it has.
    fn exit_status(&mut self) -> Option<ExitStatus>;
}

enum Program {
    Child(Pty),
    Remote(Box<dyn Remote>),
}

pub struct Terminal {
    shared: Arc<Mutex<Shared>>,
    input: Sender<Vec<u8>>,
    program: Program,
    fonts: Fonts,
    options: TerminalOptions,
    screen: Screen,
    held: Held,
    /// Since when the program has asked not to be drawn.
    holding: Option<f64>,
    focused: bool,
    status: Option<ExitStatus>,
    bell: bool,
    /// The latest frame's commands, for as long as the screen and what they were drawn for stay.
    drawn: Option<(Drawn, Vec<DrawCommand>)>,
}

/// What besides the screen a frame's commands come from.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    look: Look,
    font_size: f32,
    scale: f32,
    size: (f32, f32),
}

/// Where a frame's terminal is.
struct Grid {
    area: Rect,
    cell: Metrics,
    scale: f32,
}

impl Grid {
    /// The visible cell at or nearest to `p`.
    fn cell_at(&self, p: Point, (columns, rows): (u16, u16)) -> (u16, u16) {
        let at = |offset: f32, size: f32, count: u16| {
            ((offset / size).max(0.0) as u16).min(count.saturating_sub(1))
        };
        (
            at(p.x - self.area.x, self.cell.width, columns),
            at(p.y - self.area.y, self.cell.height, rows),
        )
    }
}

fn read_output(
    mut output: impl Read,
    shared: &Mutex<Shared>,
    input: &Sender<Vec<u8>>,
    clipboard_write: bool,
) {
    let mut chunk = vec![0; 64 << 10];
    loop {
        let read = output.read(&mut chunk).unwrap_or(0);
        let waker = {
            let mut shared = shared.lock();
            if read == 0 {
                shared.ended = true;
            } else {
                shared.emulator.write(&chunk[..read]);
                if !clipboard_write {
                    shared.emulator.take_clipboard();
                }
                let replies = shared.emulator.take_replies();
                if !replies.is_empty() {
                    let _ = input.send(replies);
                }
            }
            shared.waker.clone()
        };
        waker.wake();
        if read == 0 {
            return;
        }
    }
}

fn emulator(options: &TerminalOptions) -> Result<Emulator, Error> {
    let size = PtySize::default();
    let colors = options.colors;
    let scrollback_bytes = options.scrollback_bytes;
    let options = EmulatorOptions {
        scrollback_bytes,
        colors,
    };
    Emulator::new(size.cols, size.rows, options)
}

impl Terminal {
    /// Runs `command` on a new terminal. `TERM`, `COLORTERM` and `TERM_PROGRAM` are set unless the
    /// command sets them.
    pub fn spawn(mut command: Command, options: TerminalOptions) -> Result<Terminal, Error> {
        for (name, value) in [
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("TERM_PROGRAM", "g1"),
        ] {
            if command.get_envs().all(|(set, _)| set != name) {
                command.env(name, value);
            }
        }
        let emulator = emulator(&options)?;
        let mut pty = spawn_pty(command, PtySize::default())?;
        let output = pty.take_reader().expect("a new pty has its reader");
        let sink = pty.take_writer().expect("a new pty has its writer");
        Terminal::start(emulator, output, sink, Program::Child(pty), options)
    }

    /// Shows a program that runs elsewhere: `output` is what it prints and `input` gets what is typed.
    /// `remote` is dropped with the terminal.
    pub fn attach(
        output: impl Read + Send + 'static,
        input: impl Write + Send + 'static,
        remote: impl Remote + 'static,
        options: TerminalOptions,
    ) -> Result<Terminal, Error> {
        let program = Program::Remote(Box::new(remote));
        Terminal::start(emulator(&options)?, output, input, program, options)
    }

    fn start(
        emulator: Emulator,
        output: impl Read + Send + 'static,
        mut sink: impl Write + Send + 'static,
        program: Program,
        options: TerminalOptions,
    ) -> Result<Terminal, Error> {
        let shared = Arc::new(Mutex::new(Shared {
            emulator,
            waker: Waker::default(),
            ended: false,
        }));
        let (input, queued) = channel::<Vec<u8>>();
        thread::Builder::new()
            .name("terminal input".into())
            .spawn(move || {
                for bytes in queued {
                    if sink.write_all(&bytes).and_then(|()| sink.flush()).is_err() {
                        return;
                    }
                }
            })?;
        let (read_shared, replies) = (shared.clone(), input.clone());
        let clipboard_write = options.clipboard_write;
        thread::Builder::new()
            .name("terminal output".into())
            .spawn(move || read_output(output, &read_shared, &replies, clipboard_write))?;
        Ok(Terminal {
            shared,
            input,
            program,
            fonts: Fonts::new(options.font, options.font_size),
            options,
            screen: Screen::default(),
            held: Held::default(),
            holding: None,
            focused: false,
            status: None,
            bell: false,
            drawn: None,
        })
    }

    /// The process id of the program, if it is a child of this process.
    pub fn id(&self) -> Option<u32> {
        match &self.program {
            Program::Child(pty) => Some(pty.id()),
            Program::Remote(_) => None,
        }
    }

    /// Writes `bytes` to the program as typed input.
    pub fn send(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            // The writing thread is gone only once the program is.
            let _ = self.input.send(bytes);
        }
    }

    /// Pastes `text`, as a paste from the clipboard does, and scrolls to the bottom.
    pub fn paste(&self, text: &str) {
        let mut shared = self.shared.lock();
        let bytes = shared.emulator.paste(text);
        shared.emulator.scroll_to_bottom();
        drop(shared);
        self.send(bytes);
    }

    /// The window title the program set.
    pub fn title(&self) -> String {
        self.shared.lock().emulator.title()
    }

    /// What the terminal shows now.
    pub fn screen(&self) -> Result<Screen, Error> {
        self.shared.lock().emulator.screen()
    }

    pub fn selection_text(&self) -> Option<String> {
        self.shared.lock().emulator.selection_text()
    }

    /// Whether the program rang the bell since the last call.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell)
    }

    /// How the program ended, once it has.
    pub fn exit_status(&mut self) -> Option<ExitStatus> {
        if self.status.is_none() {
            self.status = match &mut self.program {
                Program::Child(pty) => pty.try_wait().ok().flatten(),
                Program::Remote(remote) => remote.exit_status(),
            };
        }
        self.status
    }

    pub fn font_size(&self) -> f32 {
        self.fonts.size
    }

    pub fn set_font_size(&mut self, size: f32) {
        self.fonts.size = size.clamp(6.0, 72.0);
    }

    /// Replaces the colors, also of what the terminal already shows, and tells a program that asked
    /// for it whether they are dark or light. Colors the program set itself stay. The next frame
    /// shows them; setting the colors it has does nothing.
    pub fn set_colors(&mut self, colors: Colors) -> Result<(), Error> {
        if colors == self.options.colors {
            return Ok(());
        }
        let mut shared = self.shared.lock();
        shared.emulator.set_colors(&colors)?;
        let report = shared.emulator.color_scheme(&colors);
        drop(shared);
        self.options.colors = colors;
        self.send(report);
        Ok(())
    }

    /// The element showing the terminal, which takes the space its parent gives it. While it is
    /// focused it gets the keyboard; it takes the focus when nothing has it. Call it in every
    /// frame the terminal is visible, with the same `id`.
    ///
    /// Ctrl+Shift+C or Super+C copies the selection, Ctrl+Shift+V, Super+V or Shift+Insert pastes,
    /// and Shift with PageUp, PageDown, Home or End scrolls. Ctrl with the wheel does nothing here,
    /// so that the application can zoom with it.
    pub fn view(&mut self, cx: &mut Cx, id: &str) -> Element {
        let id = ElementId::new(id);
        let element = |commands| canvas(commands).id(id).capture_input().grow(1.0);
        self.shared.lock().waker = cx.waker();
        let Some(area) = cx.rect_of(id).filter(|r| r.width > 0.0 && r.height > 0.0) else {
            cx.request_redraw();
            return element(Vec::new());
        };
        let scale = cx.scale();
        let grid = Grid {
            area,
            cell: self.fonts.cell(scale),
            scale,
        };
        let _ = self.fit(&grid);
        if cx.focused().is_none() {
            cx.focus(id);
        }
        let shared = self.shared.clone();
        let mut shared = shared.lock();
        self.focus_changed(&shared.emulator, cx.focused() == id);
        self.handle_input(cx, id, &grid, &mut shared.emulator);
        self.bell |= shared.emulator.take_bell();
        if let Some(text) = shared.emulator.take_clipboard() {
            cx.set_clipboard(text);
        }
        self.refresh(cx, &mut shared.emulator);
        let ended = shared.ended;
        drop(shared);
        if self.exit_status().is_none() {
            // Output wakes the view; this notices a program that exits and leaves children.
            cx.request_redraw_after(Duration::from_millis(if ended { 20 } else { 500 }));
        }
        if self.screen.columns == 0 {
            return element(Vec::new());
        }
        let now = Drawn {
            look: Look {
                selection: self.options.colors.selection,
                focused: self.focused,
            },
            font_size: self.fonts.size,
            scale,
            size: (area.width, area.height),
        };
        let commands = match &self.drawn {
            Some((of, commands)) if *of == now => commands.clone(),
            _ => {
                let commands = draw(&self.screen, &self.fonts, &now.look, scale, now.size);
                self.drawn = Some((now, commands.clone()));
                commands
            }
        };
        element(commands)
    }

    /// Matches the terminal's size to the space it has.
    fn fit(&mut self, grid: &Grid) -> Result<(), Error> {
        let columns = ((grid.area.width / grid.cell.width) as u16).max(2);
        let rows = ((grid.area.height / grid.cell.height) as u16).max(1);
        let pixels = |v: f32| (v * grid.scale).round().max(1.0) as u32;
        let cell = (pixels(grid.cell.width), pixels(grid.cell.height));
        let mut shared = self.shared.lock();
        if shared.emulator.size() == (columns, rows) && shared.emulator.cell_pixels == cell {
            return Ok(());
        }
        shared.emulator.resize(columns, rows, cell)?;
        drop(shared);
        self.holding = None;
        let span =
            |cells: u16, size: u32| u16::try_from(u32::from(cells) * size).unwrap_or(u16::MAX);
        match &mut self.program {
            Program::Child(pty) => pty.resize(PtySize {
                cols: columns,
                rows,
                pixel_width: span(columns, cell.0),
                pixel_height: span(rows, cell.1),
            })?,
            Program::Remote(remote) => remote.resize(columns, rows),
        }
        Ok(())
    }

    fn refresh(&mut self, cx: &mut Cx, emulator: &mut Emulator) {
        if emulator.holds_drawing() && self.screen.columns != 0 {
            let since = *self.holding.get_or_insert(cx.time());
            if cx.time() - since < LONGEST_HOLD {
                cx.request_redraw_after(Duration::from_secs_f64(LONGEST_HOLD));
                return;
            }
        } else {
            self.holding = None;
        }
        if emulator.update(&mut self.screen).unwrap_or(true) {
            self.drawn = None;
        }
    }

    fn focus_changed(&mut self, emulator: &Emulator, focused: bool) {
        if focused != self.focused {
            self.focused = focused;
            self.send(emulator.focus(focused));
        }
    }

    fn handle_input(&mut self, cx: &mut Cx, id: ElementId, grid: &Grid, emulator: &mut Emulator) {
        let over = grid.area.contains(cx.mouse_position());
        if over && cx.files_over().is_some() {
            cx.accept_files(DropAction::Copy);
        }
        let mut events = cx.events().into_iter().peekable();
        while let Some(event) = events.next() {
            match event {
                InputEvent::KeyDown { key, repeat } => {
                    if self.modifier(key, true) || cx.focused() != id {
                        continue;
                    }
                    let text = match events.next_if(|e| matches!(e, InputEvent::Text(_))) {
                        Some(InputEvent::Text(text)) => Some(text),
                        _ => None,
                    };
                    self.key_down(cx, emulator, key, text.as_deref(), repeat);
                }
                InputEvent::KeyUp(key) => {
                    self.modifier(key, false);
                }
                // Text with no key press of its own, such as a composed character.
                InputEvent::Text(text) => {
                    let m = self.held.modifiers;
                    if cx.focused() == id && !(m.meta || m.ctrl && !m.alt) {
                        self.typed(emulator, text.into_bytes());
                    }
                }
                InputEvent::Paste(text) => {
                    if cx.focused() == id {
                        let bytes = emulator.paste(&text);
                        self.typed(emulator, bytes);
                    }
                }
                InputEvent::FilesDropped(files) => {
                    if over {
                        let bytes = emulator.paste(&dropped_names(&files.uri_list));
                        self.typed(emulator, bytes);
                        cx.focus(id);
                    }
                }
                InputEvent::FilesOver(_)
                | InputEvent::FilesLeft
                | InputEvent::DragOutStarted
                | InputEvent::DragOutEnded => {}
                InputEvent::Focused(false) => {
                    self.held.modifiers = Modifiers::default();
                    self.held.anchor = None;
                    self.held.button = 0;
                    self.send(emulator.focus(false));
                }
                InputEvent::Focused(true) => self.send(emulator.focus(true)),
                InputEvent::MouseMoved(p) => {
                    self.held.mouse = p;
                    self.mouse_moved(cx, id, grid, emulator);
                }
                InputEvent::MouseDown(button) => self.mouse_down(cx, id, grid, emulator, button),
                InputEvent::MouseUp(_) => {
                    self.held.anchor = None;
                    let button = std::mem::take(&mut self.held.button);
                    if button != 0 {
                        self.report(grid, emulator, MouseAction::Release, button);
                    }
                }
                InputEvent::Scroll { y, .. } => {
                    if cx.is_hovered(id) && !self.held.modifiers.ctrl {
                        self.wheel(grid, emulator, y);
                    }
                }
            }
        }
    }

    /// Records a modifier going down or up; false for other keys.
    fn modifier(&mut self, key: Key, down: bool) -> bool {
        let m = &mut self.held.modifiers;
        match key {
            Key::Ctrl => m.ctrl = down,
            Key::Shift => m.shift = down,
            Key::Alt => m.alt = down,
            Key::Meta => m.meta = down,
            _ => return false,
        }
        true
    }

    /// Input for the program: the view returns to the bottom and drops the selection.
    fn typed(&mut self, emulator: &mut Emulator, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            emulator.scroll_to_bottom();
            emulator.clear_selection();
            self.send(bytes);
        }
    }

    fn key_down(
        &mut self,
        cx: &mut Cx,
        emulator: &mut Emulator,
        key: Key,
        text: Option<&str>,
        repeat: bool,
    ) {
        let m = self.held.modifiers;
        let command = m.ctrl && m.shift || m.meta;
        match key {
            Key::C if command => {
                if let Some(selected) = emulator.selection_text() {
                    cx.set_clipboard(selected);
                }
                return;
            }
            Key::V if command => return cx.request_paste(),
            Key::Insert if m.shift => return cx.request_paste(),
            Key::PageUp | Key::PageDown | Key::Home | Key::End
                if m.shift && !emulator.on_alternate_screen() =>
            {
                let page = self.screen.rows.max(2) as isize - 1;
                match key {
                    Key::PageUp => emulator.scroll(-page),
                    Key::PageDown => emulator.scroll(page),
                    Key::Home => emulator.scroll(isize::MIN / 2),
                    _ => emulator.scroll_to_bottom(),
                }
                return;
            }
            _ => {}
        }
        // A key that types but typed nothing is part of a composed character.
        if types_text(key) && text.is_none() && !(m.ctrl || m.alt || m.meta) {
            return;
        }
        let bytes = emulator.key(Some(key), m, text, repeat);
        self.typed(emulator, bytes);
    }

    /// Whether the pointer's events go to the program; Shift keeps them for selecting.
    fn reports(&self, emulator: &Emulator) -> bool {
        emulator.wants_mouse() && !self.held.modifiers.shift
    }

    fn report(&self, grid: &Grid, emulator: &mut Emulator, action: MouseAction, button: u8) {
        let bytes = emulator.mouse(MouseEvent {
            action,
            button,
            x: (self.held.mouse.x - grid.area.x) * grid.scale,
            y: (self.held.mouse.y - grid.area.y) * grid.scale,
            modifiers: self.held.modifiers,
            pressed: self.held.button != 0,
        });
        self.send(bytes);
    }

    fn mouse_moved(&mut self, cx: &mut Cx, id: ElementId, grid: &Grid, emulator: &mut Emulator) {
        let size = emulator.size();
        let cell = grid.cell_at(self.held.mouse, size);
        if let Some(anchor) = self.held.anchor {
            if self.held.mouse.y < grid.area.y {
                emulator.scroll(-1);
            } else if self.held.mouse.y > grid.area.bottom() {
                emulator.scroll(1);
            }
            if emulator.screen_cell(cell.0, cell.1) != anchor {
                emulator.select(Selection::Range { anchor }, cell.0, cell.1);
            } else {
                emulator.clear_selection();
            }
        } else if cell != self.held.motion
            && self.reports(emulator)
            && (cx.is_hovered(id) || self.held.button != 0)
        {
            let button = self.held.button;
            self.report(grid, emulator, MouseAction::Motion, button);
        }
        self.held.motion = cell;
    }

    fn mouse_down(
        &mut self,
        cx: &mut Cx,
        id: ElementId,
        grid: &Grid,
        emulator: &mut Emulator,
        button: MouseButton,
    ) {
        if !grid.area.contains(self.held.mouse) || !(cx.is_hovered(id) || cx.just_pressed() == id) {
            return;
        }
        cx.focus(id);
        if self.reports(emulator) {
            self.held.button = match button {
                MouseButton::Left => 1,
                MouseButton::Right => 2,
                MouseButton::Middle => 3,
            };
            let button = self.held.button;
            self.report(grid, emulator, MouseAction::Press, button);
            return;
        }
        match button {
            MouseButton::Left => {}
            MouseButton::Middle => return cx.request_paste(),
            MouseButton::Right => return,
        }
        let cell = grid.cell_at(self.held.mouse, emulator.size());
        let last = self.held.click;
        let again = last.cell == cell && cx.time() - last.time < DOUBLE_CLICK;
        let count = if again { last.count % 3 + 1 } else { 1 };
        self.held.click = Click {
            time: cx.time(),
            cell,
            count,
        };
        match count {
            2 => emulator.select(Selection::Word, cell.0, cell.1),
            3 => emulator.select(Selection::Line, cell.0, cell.1),
            _ => {
                emulator.clear_selection();
                self.held.anchor = Some(emulator.screen_cell(cell.0, cell.1));
            }
        }
    }

    fn wheel(&mut self, grid: &Grid, emulator: &mut Emulator, lines: f32) {
        self.held.wheel -= lines * WHEEL_ROWS;
        let rows = self.held.wheel.trunc() as isize;
        self.held.wheel -= rows as f32;
        if rows == 0 {
            return;
        }
        if self.reports(emulator) {
            let button = if rows < 0 { 4 } else { 5 };
            // One report for each notch, as terminals send them.
            for _ in 0..lines.abs().ceil() as usize {
                self.report(grid, emulator, MouseAction::Press, button);
            }
            return;
        }
        let keys = emulator.wheel_keys(rows);
        if keys.is_empty() {
            emulator.scroll(rows);
        } else {
            self.send(keys);
        }
    }
}
/// Dropped files as a shell takes them: their paths, quoted where they have to be.
fn dropped_names(uri_list: &str) -> String {
    let mut out = String::new();
    for uri in uri_list.lines().map(str::trim) {
        if uri.is_empty() || uri.starts_with('#') {
            continue;
        }
        let path = uri.strip_prefix("file://").and_then(|rest| {
            // A host may stand before the path.
            Some(unescaped(&rest[rest.find('/')?..]))
        });
        let name = path.unwrap_or_else(|| uri.to_owned());
        let plain = |c: char| c.is_alphanumeric() || "/._-+,:@%".contains(c);
        if name.chars().all(plain) {
            out.push_str(&name);
        } else {
            out.push_str(&format!("'{}'", name.replace('\'', r"'\''")));
        }
        out.push(' ');
    }
    out
}

/// Text of a URI with its `%20`s and the like as what they stand for.
fn unescaped(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = after
            .get(..2)
            .filter(|_| first == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        bytes.push(hex.unwrap_or(first));
        rest = if hex.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_are_typed_as_paths_a_shell_takes() {
        let list = "file:///home/a/b.txt\r\n#no\r\nfile://host/it%27s%20here\r\nhttps://x.y/z\r\n";
        let names = r"/home/a/b.txt '/it'\''s here' https://x.y/z ";
        assert_eq!(dropped_names(list), names);
        assert_eq!(unescaped("100%"), "100%");
    }
}
