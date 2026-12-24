//! `/dev/tty` in raw mode, on Linux and macOS.

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::time::Duration;

use crate::Size;

/// Room for `struct termios`, which is only passed back to the C library.
#[repr(C)]
#[derive(Clone, Copy)]
struct Termios([u64; 32]);

/// `fd_set`: 1024 bits, which on a little-endian machine lie the same in words of any size.
#[repr(C, align(8))]
struct FdSet([u32; 32]);

/// `struct timeval`; where microseconds are 32 bits wide, the upper half is padding.
#[repr(C)]
struct Timeval {
    seconds: i64,
    microseconds: i64,
}

#[repr(C)]
#[derive(Default)]
struct Winsize {
    rows: u16,
    columns: u16,
    width_pixels: u16,
    height_pixels: u16,
}

#[cfg(target_os = "linux")]
const TIOCGWINSZ: c_ulong = 0x5413;
#[cfg(not(target_os = "linux"))]
const TIOCGWINSZ: c_ulong = 0x4008_7468;
const TCSAFLUSH: c_int = 2;

unsafe extern "C" {
    fn tcgetattr(fd: c_int, termios: *mut Termios) -> c_int;
    fn tcsetattr(fd: c_int, actions: c_int, termios: *const Termios) -> c_int;
    fn cfmakeraw(termios: *mut Termios);
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn select(
        count: c_int,
        read: *mut FdSet,
        write: *mut FdSet,
        except: *mut FdSet,
        timeout: *mut Timeval,
    ) -> c_int;
}

pub(crate) struct Console {
    tty: File,
    saved: Termios,
}

impl Console {
    pub(crate) fn open() -> io::Result<Console> {
        let tty = File::options().read(true).write(true).open("/dev/tty")?;
        let fd: RawFd = tty.as_raw_fd();
        if fd >= 1024 {
            return Err(io::Error::other(
                "too many open files to wait on the terminal",
            ));
        }
        let mut saved = Termios([0; 32]);
        // SAFETY: `saved` is larger than `struct termios` on every supported platform.
        if unsafe { tcgetattr(fd, &mut saved) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut raw = saved;
        // SAFETY: `raw` is a termios that `tcgetattr` filled.
        unsafe { cfmakeraw(&mut raw) };
        // SAFETY: as above.
        if unsafe { tcsetattr(fd, TCSAFLUSH, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Console { tty, saved })
    }

    pub(crate) fn restore(&self) {
        // SAFETY: `saved` is what `tcgetattr` returned for this descriptor.
        unsafe { tcsetattr(self.tty.as_raw_fd(), TCSAFLUSH, &self.saved) };
    }

    /// 80 by 24 where the terminal doesn't say, as on serial lines.
    pub(crate) fn size(&self) -> Size {
        let mut size = Winsize::default();
        // SAFETY: TIOCGWINSZ writes one `struct winsize`.
        let done = unsafe { ioctl(self.tty.as_raw_fd(), TIOCGWINSZ, &raw mut size) };
        if done != 0 || size.rows == 0 || size.columns == 0 {
            return Size {
                width: 80,
                height: 24,
            };
        }
        Size {
            width: size.columns,
            height: size.rows,
        }
    }

    pub(crate) fn write_all(&self, bytes: &[u8]) -> io::Result<()> {
        (&self.tty).write_all(bytes)
    }

    /// Appends what has arrived to `out`; `false` if nothing did within `timeout`.
    pub(crate) fn read(&self, timeout: Duration, out: &mut Vec<u8>) -> io::Result<bool> {
        let fd = self.tty.as_raw_fd();
        let mut set = FdSet([0; 32]);
        set.0[fd as usize / 32] |= 1 << (fd % 32);
        let mut timeout = Timeval {
            seconds: i64::try_from(timeout.as_secs()).unwrap_or(i64::MAX),
            microseconds: i64::from(timeout.subsec_micros()),
        };
        // SAFETY: `fd` is below the size of `set`, and the other sets may be null.
        let ready = unsafe {
            select(
                fd + 1,
                &mut set,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut timeout,
            )
        };
        if ready < 0 {
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::Interrupted => Ok(false),
                _ => Err(error),
            };
        }
        if ready == 0 {
            return Ok(false);
        }
        let mut bytes = [0; 1024];
        let read = (&self.tty).read(&mut bytes)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        out.extend_from_slice(&bytes[..read]);
        Ok(true)
    }
}
