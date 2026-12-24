//! `Fd`: an owned file descriptor (a handle on Windows) that can be attached to a message.

use std::fs::File;

use crate::error::Error;
use crate::sys;

/// An open file, socket, pipe or other OS object, owned and closed on drop.
///
/// Attach it to a message with `Call::send_with_fds`; the peer receives its own descriptor for the
/// same object. Convert from and to `File`, or from and to `OwnedFd` (Unix) and `OwnedHandle`
/// (Windows).
#[derive(Debug)]
pub struct Fd(pub(crate) sys::OwnedRaw);

impl Fd {
    pub fn try_clone(&self) -> Result<Fd, Error> {
        Ok(Fd(self.0.try_clone()?))
    }
}

impl From<File> for Fd {
    fn from(file: File) -> Fd {
        Fd(file.into())
    }
}

impl From<Fd> for File {
    fn from(fd: Fd) -> File {
        File::from(fd.0)
    }
}
