//! Platform code: the socket or pipe under a connection, its peer credentials and descriptor
//! passing. Every backend provides the same items:
//!
//! - `OwnedRaw`: the owned descriptor type inside `Fd`.
//! - `Socket`: `connect`, `from_fd`, `peer`, `read`, `write_frame`, `import_fds`, `release_fds`
//!   and `shutdown`.
//! - `Listener`: `bind` and `accept`.
//! - `pair()`: two connected descriptors.
//! - `RELEASES_FDS`: whether a receiver must send `RELEASE_FDS` after taking a frame's
//!   descriptors, so the sender can close its copies.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use unix::{Listener, OwnedRaw, RELEASES_FDS, Socket, pair};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(crate) use windows::{Listener, OwnedRaw, RELEASES_FDS, Socket, pair};
