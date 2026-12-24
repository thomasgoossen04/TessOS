//! Children on a pseudoterminal: what an interactive program needs to run as it does in a
//! terminal window.

use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus};

use crate::{Error, sys};

/// The terminal's size, in character cells and pixels. A pixel size of zero is "unknown".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

impl Default for PtySize {
    fn default() -> PtySize {
        PtySize {
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

/// What the child and its descendants print. Reading returns `0` once the terminal is gone.
pub struct PtyReader(sys::PtyRead);

impl Read for PtyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

/// What the child reads as typed input.
pub struct PtyWriter(sys::PtyWrite);

impl Write for PtyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// A child that leads its own session on a pseudoterminal. Dropping it kills the child's tree.
pub struct Pty {
    inner: sys::Pty,
    reader: Option<PtyReader>,
    writer: Option<PtyWriter>,
}

/// Starts `command` on a new pseudoterminal; its standard streams are replaced by the terminal.
///
/// On Windows, `.cmd` and `.bat` programs run through `cmd.exe` and reject arguments it would
/// reinterpret, and `Command::env_clear` is not applied.
pub fn spawn_pty(command: Command, size: PtySize) -> Result<Pty, Error> {
    let (inner, reader, writer) = sys::spawn_pty(command, size)?;
    Ok(Pty {
        inner,
        reader: Some(PtyReader(reader)),
        writer: Some(PtyWriter(writer)),
    })
}

impl Pty {
    pub fn id(&self) -> u32 {
        self.inner.id()
    }

    /// Read on another thread: a child whose output is not drained blocks.
    pub fn take_reader(&mut self) -> Option<PtyReader> {
        self.reader.take()
    }

    pub fn take_writer(&mut self) -> Option<PtyWriter> {
        self.writer.take()
    }

    /// Tells the child about a new size.
    pub fn resize(&self, size: PtySize) -> Result<(), Error> {
        Ok(self.inner.resize(size)?)
    }

    /// The exit status, or `None` while the child runs.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, Error> {
        Ok(self.inner.try_wait()?)
    }

    pub fn wait(&mut self) -> Result<ExitStatus, Error> {
        Ok(self.inner.wait()?)
    }

    pub fn kill_tree(&mut self) -> Result<(), Error> {
        Ok(self.inner.kill_tree()?)
    }
}
