//! Where a program keeps its files.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::{Error, sys};

/// Looks up an environment variable.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// The directories of one program. Nothing is created until something is written there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// Settings a person edits.
    pub config: PathBuf,
    /// Files the program needs and cannot make again.
    pub data: PathBuf,
    /// What should survive a restart but is not worth backing up: history, window positions.
    pub state: PathBuf,
    /// What can be deleted at any time.
    pub cache: PathBuf,
    /// Sockets and lock files that live as long as the session or boot.
    pub runtime: PathBuf,
}

impl Paths {
    /// The directories for the current user. `name` is one path component.
    pub fn user(name: &str) -> Result<Paths, Error> {
        check(name);
        sys::user_paths(name, &|key| std::env::var_os(key)).ok_or(Error::NoHome)
    }

    /// The machine-wide directories, for a system service. Those that systemd hands a unit, as
    /// with `StateDirectory=`, are taken from it.
    pub fn system(name: &str) -> Paths {
        check(name);
        sys::system_paths(name, &|key| std::env::var_os(key))
    }
}

fn check(name: &str) {
    let plain = std::path::Path::new(name).file_name();
    assert!(
        plain.is_some_and(|plain| plain == name),
        "`{name}` is not one path component"
    );
}

/// The variable as a directory, if it is set to an absolute path.
pub(crate) fn absolute(env: Env, key: &str) -> Option<PathBuf> {
    env(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}
