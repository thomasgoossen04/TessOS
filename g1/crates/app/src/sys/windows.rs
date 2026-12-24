//! Known folders from the environment, and console control events as signals.

use std::ffi::OsStr;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use crate::paths::{Env, absolute};
use crate::{Paths, Signal};

pub(crate) fn user_paths(name: &str, env: Env) -> Option<Paths> {
    let local = absolute(env, "LOCALAPPDATA")?.join(name);
    Some(Paths {
        config: absolute(env, "APPDATA")?.join(name),
        data: local.join("data"),
        state: local.join("state"),
        cache: local.join("cache"),
        runtime: local.join("run"),
    })
}

pub(crate) fn system_paths(name: &str, env: Env) -> Paths {
    let shared = absolute(env, "ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let base = shared.join(name);
    Paths {
        config: base.join("config"),
        data: base.join("data"),
        state: base.join("state"),
        cache: base.join("cache"),
        runtime: base.join("run"),
    }
}

/// Changes when the file is written or replaced.
pub(crate) type Stamp = (u64, u64, u64);

pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(path).ok()?;
    Some((
        file.last_write_time(),
        file.file_size(),
        file.creation_time(),
    ))
}

pub(crate) fn stderr_is_journal() -> bool {
    false
}

pub(crate) fn notify(_socket: &OsStr, _message: &[u8]) -> io::Result<()> {
    Ok(())
}

pub(crate) fn monotonic_micros() -> u64 {
    0
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
}

static SENDER: OnceLock<Sender<Signal>> = OnceLock::new();

/// Returning 0 leaves the event to the default handler, which ends the process.
unsafe extern "system" fn handle(event: u32) -> i32 {
    static INTERRUPTED: AtomicBool = AtomicBool::new(false);
    let signal = match event {
        0 | 1 => Signal::Interrupt,
        2 | 5 | 6 => Signal::Terminate,
        _ => return 0,
    };
    if signal == Signal::Interrupt && INTERRUPTED.swap(true, Ordering::SeqCst) {
        return 0;
    }
    let Some(sender) = SENDER.get() else { return 0 };
    if sender.send(signal).is_err() {
        return 0;
    }
    if signal == Signal::Terminate {
        // Windows ends the process when this returns, so give the program its time to stop.
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    1
}

pub(crate) fn listen(sender: Sender<Signal>) -> io::Result<()> {
    let _ = SENDER.set(sender);
    // SAFETY: `handle` has the signature of a handler routine and lives as long as the process.
    match unsafe { SetConsoleCtrlHandler(Some(handle), 1) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}
