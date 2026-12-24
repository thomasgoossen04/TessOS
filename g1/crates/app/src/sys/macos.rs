//! The `Library` directories. There is no service manager to notify.

use std::ffi::OsStr;
use std::io;
use std::path::PathBuf;

pub(crate) use super::unix::{Stamp, listen, stamp, stderr_is_journal};
use crate::Paths;
use crate::paths::{Env, absolute};

pub(crate) fn user_paths(name: &str, env: Env) -> Option<Paths> {
    let library = super::unix::home(env)?.join("Library");
    let support = library.join("Application Support").join(name);
    let temporary = absolute(env, "TMPDIR").unwrap_or_else(|| PathBuf::from("/tmp"));
    Some(Paths {
        config: support.clone(),
        data: support.clone(),
        state: support.join("state"),
        cache: library.join("Caches").join(name),
        runtime: temporary.join(name),
    })
}

pub(crate) fn system_paths(name: &str, _env: Env) -> Paths {
    let support = PathBuf::from("/Library/Application Support").join(name);
    Paths {
        config: support.clone(),
        data: support.clone(),
        state: support.join("state"),
        cache: PathBuf::from("/Library/Caches").join(name),
        runtime: PathBuf::from("/var/run").join(name),
    }
}

pub(crate) fn notify(_socket: &OsStr, _message: &[u8]) -> io::Result<()> {
    Ok(())
}

pub(crate) fn monotonic_micros() -> u64 {
    0
}
