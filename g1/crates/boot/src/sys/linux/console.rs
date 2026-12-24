//! The text console behind the greeter and the signals that end it. The console is told to draw
//! nothing and to read no keys while the greeter runs.

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::ffi::{ioctl_value, ioctl_with, open_device, signal, tcflush};

const GET_MODE: c_ulong = 0x4b3b;
const SET_MODE: c_ulong = 0x4b3a;
const GET_KEYBOARD: c_ulong = 0x4b44;
const SET_KEYBOARD: c_ulong = 0x4b45;
const TEXT: c_int = 0;
const GRAPHICS: c_ulong = 1;
const UNICODE: c_int = 3;
const OFF: c_int = 4;
const FLUSH_INPUT: c_int = 0;

fn current() -> Option<File> {
    open_device(Path::new("/dev/tty0")).ok()
}

/// The console in graphics mode; dropping it puts it back.
pub(super) struct Console {
    tty: Option<File>,
    mode: c_int,
    keyboard: c_int,
}

impl Console {
    /// A system without virtual consoles has nothing to switch.
    pub(super) fn take() -> Console {
        let tty = current();
        let (mut mode, mut keyboard) = (TEXT, UNICODE);
        if let Some(tty) = &tty {
            let _ = ioctl_with(tty, GET_MODE, &mut mode);
            let _ = ioctl_with(tty, GET_KEYBOARD, &mut keyboard);
            let _ = ioctl_value(tty, SET_MODE, GRAPHICS);
            let _ = ioctl_value(tty, SET_KEYBOARD, OFF as c_ulong);
        }
        Console {
            tty,
            mode,
            keyboard,
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        let Some(tty) = &self.tty else { return };
        // What was typed before a keyboard was held must not reach the text prompt.
        // SAFETY: `tty` is open.
        unsafe { tcflush(tty.as_raw_fd(), FLUSH_INPUT) };
        let _ = ioctl_value(tty, SET_MODE, self.mode as c_ulong);
        let _ = ioctl_value(tty, SET_KEYBOARD, self.keyboard as c_ulong);
    }
}

pub(crate) fn restore_console() {
    let Some(tty) = current() else { return };
    let (mut mode, mut keyboard) = (TEXT, UNICODE);
    if ioctl_with(&tty, GET_MODE, &mut mode).is_ok() && mode != TEXT {
        let _ = ioctl_value(&tty, SET_MODE, TEXT as c_ulong);
    }
    if ioctl_with(&tty, GET_KEYBOARD, &mut keyboard).is_ok() && keyboard == OFF {
        let _ = ioctl_value(&tty, SET_KEYBOARD, UNICODE as c_ulong);
    }
}

static SIGNALLED: AtomicBool = AtomicBool::new(false);
const SIGNALS: [c_int; 4] = [1, 2, 3, 15];

extern "C" fn signalled(_: c_int) {
    SIGNALLED.store(true, Ordering::Relaxed);
}

/// Turns the signals that would kill the process into a request to stop; dropping it puts the
/// previous handlers back.
pub(super) struct Signals([usize; 4]);

impl Signals {
    pub(super) fn catch() -> Signals {
        SIGNALLED.store(false, Ordering::Relaxed);
        let handler = signalled as extern "C" fn(c_int) as usize;
        // SAFETY: the handler only stores to an atomic, which is allowed in a signal handler.
        Signals(SIGNALS.map(|s| unsafe { signal(s, handler) }))
    }

    pub(super) fn received(&self) -> bool {
        SIGNALLED.load(Ordering::Relaxed)
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for (s, previous) in SIGNALS.into_iter().zip(self.0) {
            // SAFETY: `previous` is what `signal` returned for `s`.
            unsafe { signal(s, previous) };
        }
    }
}
