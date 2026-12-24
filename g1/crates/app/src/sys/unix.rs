//! Files, the journal and signals on Linux and macOS.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, IsTerminal, Read};
use std::os::fd::{AsFd, IntoRawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::Sender;

use crate::Signal;
use crate::paths::{Env, absolute};

pub(crate) fn home(env: Env) -> Option<PathBuf> {
    absolute(env, "HOME")
}

/// Changes when the file is written or replaced.
pub(crate) type Stamp = (i64, i64, u64, u64);

pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.mtime(), file.mtime_nsec(), file.len(), file.ino()))
}

/// systemd names the device and inode of the stream it gave the service in `JOURNAL_STREAM`.
pub(crate) fn stderr_is_journal() -> bool {
    let Ok(named) = std::env::var("JOURNAL_STREAM") else {
        return false;
    };
    let Ok(stderr) = io::stderr().as_fd().try_clone_to_owned() else {
        return false;
    };
    let Ok(file) = File::from(stderr).metadata() else {
        return false;
    };
    named == format!("{}:{}", file.dev(), file.ino())
}

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

unsafe extern "C" {
    fn signal(number: i32, handler: usize) -> usize;
    fn write(fd: i32, bytes: *const c_void, count: usize) -> isize;
}

/// The end of the socket pair that the handler writes to.
static PIPE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn handle(number: i32) {
    let byte = number as u8;
    // SAFETY: `write` and `signal` are async-signal-safe, the descriptor stays open for the life of
    // the process, and `byte` outlives the call. The socket does not block, and only fails when
    // thousands of signals are unread, so `errno` of the interrupted code is left alone.
    unsafe {
        write(PIPE.load(Ordering::Relaxed), (&raw const byte).cast(), 1);
        if number != SIGHUP {
            signal(number, SIG_DFL);
        }
    }
}

pub(crate) fn listen(sender: Sender<Signal>) -> io::Result<()> {
    let (mut read, write) = UnixStream::pair()?;
    write.set_nonblocking(true)?;
    PIPE.store(write.into_raw_fd(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("g1-signals".to_owned())
        .spawn(move || {
            let mut byte = [0];
            while read.read_exact(&mut byte).is_ok() {
                let signal = match i32::from(byte[0]) {
                    SIGINT => Signal::Interrupt,
                    SIGTERM => Signal::Terminate,
                    _ => Signal::Reload,
                };
                if sender.send(signal).is_err() {
                    break;
                }
            }
        })?;
    let hangup = (!io::stderr().is_terminal()).then_some(SIGHUP);
    for number in [SIGINT, SIGTERM].into_iter().chain(hangup) {
        let handler = handle as extern "C" fn(i32) as usize;
        // SAFETY: `handle` has the signature of a handler and only makes async-signal-safe calls.
        if unsafe { signal(number, handler) } == SIG_IGN {
            // SAFETY: restores the disposition the program was started with.
            unsafe { signal(number, SIG_IGN) };
        }
    }
    Ok(())
}
