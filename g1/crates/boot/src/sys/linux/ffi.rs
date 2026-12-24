//! The few C library calls std has no form of.

use std::ffi::{CStr, c_char, c_int, c_long, c_ulong, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

unsafe extern "C" {
    pub(super) fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    pub(super) fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    pub(super) fn munmap(addr: *mut c_void, len: usize) -> c_int;
    pub(super) fn signal(signal: c_int, handler: usize) -> usize;
    pub(super) fn tcflush(fd: c_int, queue: c_int) -> c_int;
    fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const O_NOCTTY: c_int = 0o400;
const O_NONBLOCK: c_int = 0o4000;
const POLLIN: i16 = 1;
const RTLD_NOW: c_int = 2;

/// The size of a C `long`, for kernel structures that hold one.
pub(super) const LONG_BYTES: usize = std::mem::size_of::<c_long>();

/// Opens a device for reading and writing without blocking or taking it as a controlling terminal.
pub(super) fn open_device(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY | O_NONBLOCK)
        .open(path)
}

/// An ioctl request number: `direction` 1 writes to the kernel, 2 reads from it.
pub(super) const fn request(direction: u32, kind: u8, number: u8, size: usize) -> c_ulong {
    ((direction << 30) | ((size as u32) << 16) | ((kind as u32) << 8) | number as u32) as c_ulong
}

/// Runs an ioctl whose argument is `value`, again while a signal interrupts it.
pub(super) fn ioctl_with<T>(file: &File, request: c_ulong, value: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: callers pass the structure the request number was built from, and any pointers in
        // it outlive the call.
        let result = unsafe { ioctl(file.as_raw_fd(), request, std::ptr::from_mut(value)) };
        if result >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Runs an ioctl whose argument is a plain number.
pub(super) fn ioctl_value(file: &File, request: c_ulong, value: c_ulong) -> io::Result<()> {
    // SAFETY: the requests used with this take their argument by value.
    let result = unsafe { ioctl(file.as_raw_fd(), request, value) };
    if result >= 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

/// Waits up to `milliseconds` for any of `files` to have input. A signal ends the wait early.
pub(super) fn wait(files: &[&File], milliseconds: u64) -> io::Result<()> {
    let mut fds: Vec<PollFd> = files
        .iter()
        .map(|f| PollFd {
            fd: f.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        })
        .collect();
    let timeout = c_int::try_from(milliseconds).unwrap_or(c_int::MAX);
    // SAFETY: the array's length is passed with it.
    let result = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, timeout) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

/// A shared library, loaded for the life of the process.
#[derive(Clone, Copy)]
pub(super) struct Library(*mut c_void);

impl Library {
    pub(super) fn open(name: &CStr) -> Option<Library> {
        // SAFETY: `name` is a C string.
        let handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        (!handle.is_null()).then_some(Library(handle))
    }

    /// # Safety
    /// `F` must be the function pointer type of the symbol `name`.
    pub(super) unsafe fn function<F: Copy>(self, name: &CStr) -> Option<F> {
        assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<*mut c_void>());
        // SAFETY: the handle is live and `name` is a C string.
        let symbol = unsafe { dlsym(self.0, name.as_ptr()) };
        // SAFETY: the caller names the symbol's type, and it has a pointer's size.
        (!symbol.is_null()).then(|| unsafe { std::mem::transmute_copy(&symbol) })
    }
}
