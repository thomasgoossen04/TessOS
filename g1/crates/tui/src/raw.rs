//! The terminal without a screen of its own on it.

use std::time::Duration;

use crate::sys::Console;
use crate::{Error, Size};

/// The controlling terminal in raw mode, for a program that passes on what is typed and shown, such
/// as one that connects it to a program elsewhere. Dropping it restores the terminal.
pub struct RawTerminal(Console);

impl RawTerminal {
    pub fn open() -> Result<RawTerminal, Error> {
        Ok(RawTerminal(Console::open()?))
    }

    pub fn size(&self) -> Size {
        self.0.size()
    }

    pub fn write_all(&self, bytes: &[u8]) -> Result<(), Error> {
        Ok(self.0.write_all(bytes)?)
    }

    /// Appends what was typed to `out`; `false` if nothing was within `timeout`.
    pub fn read(&self, timeout: Duration, out: &mut Vec<u8>) -> Result<bool, Error> {
        Ok(self.0.read(timeout, out)?)
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        self.0.restore();
    }
}
