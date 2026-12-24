//! Full-screen terminal interfaces with an API in the style of ratatui: each frame draws widgets
//! into a grid of cells, and only the cells that changed reach the terminal. It needs no window or
//! display server, so it runs on a bare Linux console. See `docs/tui/`.
//!
//! ```no_run
//! use g1_tui::{KeyCode, Event, Paragraph, Terminal, Block};
//!
//! fn main() -> Result<(), g1_tui::Error> {
//! let mut terminal = Terminal::open()?;
//! loop {
//!     terminal.draw(|frame| {
//!         let area = frame.area();
//!         frame.render_widget(Paragraph::new("q quits").block(Block::bordered()), area);
//!     })?;
//!     if let Event::Key(key) = terminal.read_event()?
//!         && key.code == KeyCode::Char('q')
//!     {
//!         return Ok(());
//!     }
//! }
//! }
//! ```

mod buffer;
mod event;
mod geometry;
mod layout;
mod raw;
mod style;
mod sys;
mod terminal;
mod text;
mod widgets;

pub use buffer::{Buffer, Cell};
pub use event::{Event, KeyCode, KeyEvent, Modifiers};
pub use geometry::{Position, Rect, Size};
pub use layout::{Constraint, Direction, Layout};
pub use raw::RawTerminal;
pub use style::{Color, Modifier, Style, Stylize};
pub use terminal::{Frame, Terminal};
pub use text::{Alignment, Line, Span, Text, char_width};
pub use widgets::block::{Block, BorderType, Borders, Padding};
pub use widgets::clear::Clear;
pub use widgets::input::{Input, InputState};
pub use widgets::list::{List, ListState};
pub use widgets::paragraph::Paragraph;
pub use widgets::{StatefulWidget, Widget};

g1_core::error! {
    /// What can go wrong while using the terminal.
    pub enum Error {
        /// There is no controlling terminal, or reading or writing it failed.
        Io { source: std::io::Error } => "terminal i/o failed: {source}",
        /// A [`Terminal`] is already open in this process.
        InUse => "a terminal is already open",
        /// The terminal hung up.
        Closed => "the terminal was closed",
    }
}
