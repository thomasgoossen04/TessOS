//! The controlling terminal of each platform, behind one `Console`: `open`, `size`, `write_all`,
//! `read` with a timeout, and `restore`.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::Console;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::Console;
