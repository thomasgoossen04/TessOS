//! Process groups and pseudoterminals on Unix, Job Objects and pseudoconsoles on Windows.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;
#[cfg(unix)]
mod unix_pty;
#[cfg(unix)]
pub(crate) use unix_pty::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;
#[cfg(windows)]
mod windows_pty;
#[cfg(windows)]
pub(crate) use windows_pty::*;
