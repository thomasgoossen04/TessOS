//! The open terminal: drawing frames into it and reading events from it.

use std::fmt::Write;
use std::io;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use crate::buffer::CONTINUATION;
use crate::event::Decoder;
use crate::style::sgr;
use crate::sys::Console;
use crate::{Buffer, Cell, Error, Event, Position, Rect, Size, StatefulWidget, Widget, char_width};

/// Alternate screen, UTF-8, bracketed paste, no autowrap, hidden cursor, blank.
const ENTER: &str = "\x1b[?1049h\x1b%G\x1b[?2004h\x1b[?7l\x1b[?25l\x1b[0m\x1b[2J";
/// The reverse. The screen is blanked for consoles that have no alternate one.
const LEAVE: &str = "\x1b[0m\x1b[2J\x1b[H\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l";

/// How long the rest of an escape sequence may take before Esc counts as the key.
const ESCAPE_WAIT: Duration = Duration::from_millis(50);
const PASTE_WAIT: Duration = Duration::from_secs(1);
/// How often a waiting read looks at the size of the screen.
const RESIZE_WAIT: Duration = Duration::from_millis(100);

/// The console of the open [`Terminal`] and the thread that opened it, here so that a panic can
/// restore it.
static OPEN: Mutex<Option<(Arc<Console>, ThreadId)>> = Mutex::new(None);

fn restore() {
    let console = OPEN.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some((console, _)) = console {
        let _ = console.write_all(LEAVE.as_bytes());
        console.restore();
    }
}

/// What one [`Terminal::draw`] fills.
pub struct Frame {
    buffer: Buffer,
}

impl Frame {
    /// The whole screen.
    pub fn area(&self) -> Rect {
        self.buffer.area()
    }

    pub fn buffer_mut(&mut self) -> &mut Buffer {
        &mut self.buffer
    }

    pub fn render_widget(&mut self, widget: impl Widget, area: Rect) {
        widget.render(area, &mut self.buffer);
    }

    pub fn render_stateful_widget<W: StatefulWidget>(
        &mut self,
        widget: W,
        area: Rect,
        state: &mut W::State,
    ) {
        widget.render(area, &mut self.buffer, state);
    }

    pub fn set_cursor_position(&mut self, position: Position) {
        self.buffer.cursor = Some(position);
    }
}

/// The controlling terminal in full-screen mode. Dropping it, or panicking on the thread
/// that opened it, puts the terminal back.
pub struct Terminal {
    console: Arc<Console>,
    decoder: Decoder,
    /// What the screen shows; `None` when unknown.
    shown: Option<Buffer>,
    /// The size last reported to the caller.
    size: Size,
}

impl Terminal {
    /// Takes over the controlling terminal, even when stdin or stdout are redirected.
    pub fn open() -> Result<Terminal, Error> {
        static HOOK: Once = Once::new();
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        if open.is_some() {
            return Err(Error::InUse);
        }
        let console = Arc::new(Console::open()?);
        *open = Some((console.clone(), thread::current().id()));
        drop(open);
        HOOK.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                // A panic on another thread may leave the program, and its screen, running.
                let open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
                let owner = open.as_ref().map(|(_, owner)| *owner);
                drop(open);
                if cfg!(panic = "abort") || owner == Some(thread::current().id()) {
                    restore();
                }
                previous(info);
            }));
        });
        let terminal = Terminal {
            size: console.size(),
            console,
            decoder: Decoder::default(),
            shown: None,
        };
        terminal.console.write_all(ENTER.as_bytes())?;
        Ok(terminal)
    }

    pub fn size(&self) -> Size {
        self.console.size()
    }

    /// Makes the next [`draw`](Terminal::draw) repaint every cell, after something else wrote on the
    /// screen, such as a kernel message on the console.
    pub fn clear(&mut self) {
        self.shown = None;
    }

    /// Builds a frame and sends the cells that differ from the last one.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> Result<(), Error> {
        let size = self.size();
        let mut frame = Frame {
            buffer: Buffer::empty(Rect::new(0, 0, size.width, size.height)),
        };
        render(&mut frame);
        let mut out = String::new();
        diff(&mut out, self.shown.as_ref(), &frame.buffer);
        if !out.is_empty() {
            self.console.write_all(out.as_bytes())?;
        }
        self.shown = Some(frame.buffer);
        Ok(())
    }

    /// Waits for the next event.
    pub fn read_event(&mut self) -> Result<Event, Error> {
        loop {
            if let Some(event) = self.poll_event(Duration::from_secs(3600))? {
                return Ok(event);
            }
        }
    }

    /// The next event, or `None` if there is none within `timeout`. A zero timeout doesn't wait,
    /// except briefly to finish a sequence that has started.
    pub fn poll_event(&mut self, timeout: Duration) -> Result<Option<Event>, Error> {
        let start = Instant::now();
        let mut looked = false;
        loop {
            let size = self.size();
            if size != self.size {
                self.size = size;
                self.shown = None;
                return Ok(Some(Event::Resize(size)));
            }
            if let Some(event) = self.decoder.next() {
                return Ok(Some(event));
            }
            let left = timeout.saturating_sub(start.elapsed());
            let started = !self.decoder.pending.is_empty();
            let wait = if self.decoder.is_pasting() {
                PASTE_WAIT
            } else if started {
                ESCAPE_WAIT
            } else if left.is_zero() && looked {
                return Ok(None);
            } else {
                left.min(RESIZE_WAIT)
            };
            looked = true;
            let read = match self.console.read(wait, &mut self.decoder.pending) {
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err(Error::Closed);
                }
                read => read?,
            };
            if !read
                && started
                && let Some(event) = self.decoder.flush()
            {
                return Ok(Some(event));
            }
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        restore();
    }
}

/// Writes what turns a screen showing `old` into one showing `new`.
fn diff(out: &mut String, old: Option<&Buffer>, new: &Buffer) {
    let area = new.area();
    let old = old.filter(|old| old.area() == area);
    let blank = Cell::default();
    if old.is_none() {
        out.push_str("\x1b[0m\x1b[2J");
    }
    let mut at = None;
    let mut style = None;
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let Some(&cell) = new.get(x, y) else { continue };
            let before = old.and_then(|old| old.get(x, y)).unwrap_or(&blank);
            if cell == *before || cell.symbol == CONTINUATION {
                continue;
            }
            if at != Some((x, y)) {
                let _ = write!(out, "\x1b[{};{}H", y + 1, x + 1);
            }
            let wanted = (cell.fg, cell.bg, cell.modifiers);
            if style != Some(wanted) {
                sgr(out, cell.fg, cell.bg, cell.modifiers);
                style = Some(wanted);
            }
            out.push(cell.symbol);
            // Terminals disagree on some widths, so the cursor is set again after a wide one.
            at = (char_width(cell.symbol) == 1).then(|| (x + 1, y));
        }
    }
    let moved = !out.is_empty();
    let cursor_before = old.and_then(|old| old.cursor);
    if moved || new.cursor != cursor_before {
        match new.cursor.filter(|&cursor| area.contains(cursor)) {
            Some(cursor) => {
                let _ = write!(out, "\x1b[{};{}H\x1b[?25h", cursor.y + 1, cursor.x + 1);
            }
            None => out.push_str("\x1b[?25l"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Line, Stylize};

    #[test]
    fn only_changed_cells_are_sent() {
        let mut old = Buffer::empty(Rect::new(0, 0, 10, 2));
        old.set_line(0, 0, &Line::raw("hello"), 10);
        let mut new = old.clone();
        let mut out = String::new();
        diff(&mut out, Some(&old), &new);
        assert_eq!(out, "");
        new.set_line(0, 1, &Line::from("日x".red()), 10);
        diff(&mut out, Some(&old), &new);
        assert_eq!(out, "\x1b[2;1H\x1b[0;31m日\x1b[2;3Hx\x1b[?25l");
    }
}
