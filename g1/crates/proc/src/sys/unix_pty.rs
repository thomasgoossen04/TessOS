//! Pseudoterminals through `/dev/ptmx`; the child starts a session with the slave side as its
//! controlling terminal.

use std::ffi::{CStr, OsStr, c_char, c_ulong};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};

use crate::PtySize;

unsafe extern "C" {
    fn grantpt(fd: i32) -> i32;
    fn unlockpt(fd: i32) -> i32;
    fn ptsname_r(fd: i32, buf: *mut c_char, len: usize) -> i32;
    fn setsid() -> i32;
    fn ioctl(fd: i32, request: c_ulong, ...) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn signal(number: i32, handler: usize) -> usize;
}

#[cfg(target_os = "macos")]
mod constants {
    pub(super) const O_NOCTTY: i32 = 0x20000;
    pub(super) const TIOCSCTTY: std::ffi::c_ulong = 0x2000_7461;
    pub(super) const TIOCSWINSZ: std::ffi::c_ulong = 0x8008_7467;
}

#[cfg(not(target_os = "macos"))]
mod constants {
    pub(super) const O_NOCTTY: i32 = 0o400;
    pub(super) const TIOCSCTTY: std::ffi::c_ulong = 0x540E;
    pub(super) const TIOCSWINSZ: std::ffi::c_ulong = 0x5414;
}

use constants::{O_NOCTTY, TIOCSCTTY, TIOCSWINSZ};

const EIO: i32 = 5;
const ESRCH: i32 = 3;
const SIGKILL: i32 = 9;
/// `SIGHUP`, `SIGINT`, `SIGQUIT` and `SIGTERM`, which a parent started in the background or with
/// `nohup` ignores, as its children would.
const INHERITED_SIGNALS: [i32; 4] = [1, 2, 3, 15];
const SIG_DFL: usize = 0;

#[repr(C)]
struct WinSize {
    rows: u16,
    cols: u16,
    pixel_width: u16,
    pixel_height: u16,
}

pub(crate) struct PtyRead(File);

impl Read for PtyRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf) {
            // Linux reports a master whose slave side is closed everywhere as an error.
            Err(error) if error.raw_os_error() == Some(EIO) => Ok(0),
            other => other,
        }
    }
}

pub(crate) type PtyWrite = File;

pub(crate) struct Pty {
    master: File,
    child: Child,
    status: Option<ExitStatus>,
}

fn set_size(fd: RawFd, size: PtySize) -> io::Result<()> {
    let window = WinSize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: size.pixel_width,
        pixel_height: size.pixel_height,
    };
    // SAFETY: `TIOCSWINSZ` reads one `winsize` from the pointer.
    if unsafe { ioctl(fd, TIOCSWINSZ, &window as *const WinSize) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn open_terminal(path: &OsStr) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY)
        .open(path)
}

/// A new master and the slave that belongs to it; both close on exec.
fn open_pair() -> io::Result<(File, File)> {
    let master = open_terminal(OsStr::new("/dev/ptmx"))?;
    let fd = master.as_raw_fd();
    let mut name = [0u8; 128];
    // SAFETY: `fd` is an open master and `name` has the length passed.
    let failed = unsafe {
        grantpt(fd) != 0
            || unlockpt(fd) != 0
            || ptsname_r(fd, name.as_mut_ptr().cast(), name.len()) != 0
    };
    if failed {
        return Err(io::Error::last_os_error());
    }
    let name = CStr::from_bytes_until_nul(&name).map_err(|_| io::ErrorKind::InvalidData)?;
    let slave = open_terminal(OsStr::from_bytes(name.to_bytes()))?;
    Ok((master, slave))
}

pub(crate) fn spawn_pty(
    mut command: Command,
    size: PtySize,
) -> io::Result<(Pty, PtyRead, PtyWrite)> {
    let (master, slave) = open_pair()?;
    set_size(master.as_raw_fd(), size)?;
    command
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    // SAFETY: the child only makes allocation-free system calls before exec.
    unsafe {
        command.pre_exec(|| {
            for number in INHERITED_SIGNALS {
                signal(number, SIG_DFL);
            }
            if setsid() < 0 || ioctl(0, TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let reader = PtyRead(master.try_clone()?);
    let writer = master.try_clone()?;
    let child = command.spawn()?;
    let pty = Pty {
        master,
        child,
        status: None,
    };
    Ok((pty, reader, writer))
}

impl Pty {
    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    pub(crate) fn resize(&self, size: PtySize) -> io::Result<()> {
        set_size(self.master.as_raw_fd(), size)
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.status.is_none() {
            self.status = self.child.try_wait()?;
        }
        Ok(self.status)
    }

    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.status {
            return Ok(status);
        }
        let status = self.child.wait()?;
        self.status = Some(status);
        Ok(status)
    }

    pub(crate) fn kill_tree(&mut self) -> io::Result<()> {
        if self.status.is_some() {
            return Ok(());
        }
        // SAFETY: the unreaped session leader reserves its process group ID.
        if unsafe { kill(-(self.child.id() as i32), SIGKILL) } < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ESRCH) {
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if self.status.is_none() {
            if self.kill_tree().is_err() {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
        }
    }
}
