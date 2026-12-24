//! A terminal in a `g1-ui` view. [`Terminal`] runs a program on a pseudoterminal and draws it;
//! [`Emulator`] is the terminal itself, without a process or a window. The escape sequences, the
//! screen and the input encodings are libghostty-vt's, loaded at runtime.
//! See docs/terminal/index.md.

mod draw;
mod emulator;
mod ffi;
mod input;
mod screen;
mod sys;
mod terminal;

pub use emulator::{Emulator, EmulatorOptions, MouseAction, MouseEvent, Selection};
pub use screen::{Cell, Colors, Cursor, CursorShape, Rgb, Screen, Scrollbar, Width};
pub use terminal::{Remote, Terminal, TerminalOptions};

g1_core::error! {
    /// What can go wrong with a terminal.
    pub enum Error {
        /// libghostty-vt is not installed, or is too old.
        Library { message: String } => "libghostty-vt: {message}",
        /// A libghostty-vt call failed; `code` is its `GhosttyResult`.
        Emulator { code: i32 } => "terminal emulator failure {code}",
        Process { source: g1_proc::Error } => "can't run the program: {source}",
        Io { source: std::io::Error } => "terminal thread: {source}",
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/terminal/index.md")]
struct Docs;
