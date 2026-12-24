use std::ffi::{c_int, c_ulong};
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

/// Whether the console draws text again (`KDGETMODE` gives `KD_TEXT`).
pub fn console_is_text() -> Option<bool> {
    const KDGETMODE: c_ulong = 0x4b3b;
    let tty = OpenOptions::new().read(true).open("/dev/tty0").ok()?;
    let mut mode: c_int = -1;
    // SAFETY: `KDGETMODE` writes one int.
    let result = unsafe { ioctl(tty.as_raw_fd(), KDGETMODE, &raw mut mode) };
    (result == 0).then_some(mode == 0)
}
