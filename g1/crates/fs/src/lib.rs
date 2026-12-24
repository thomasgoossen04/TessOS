//! File system work that `std` leaves out: watching for changes, replacing a file in one step,
//! walking a directory tree and locking files. See `docs/fs/index.md`.

mod atomic;
mod lock;
mod sys;
mod walk;
mod watch;

pub use atomic::write_atomic;
pub use lock::FileLock;
pub use walk::{Entry, EntryKind, Walk, WalkOptions, walk, walk_with};
pub use watch::{Change, Event, Watcher};

g1_core::error! {
    /// What can go wrong in `g1-fs`.
    pub enum Error {
        /// A file or directory can't be read, written, locked or watched.
        Io { path: std::path::PathBuf, cause: std::io::Error } => "can't access {path:?}: {cause}",
    }
}

impl Error {
    fn io(path: &std::path::Path, cause: std::io::Error) -> Error {
        Error::Io {
            path: path.to_owned(),
            cause,
        }
    }
}

#[cfg(test)]
mod temp;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/fs/index.md")]
struct DocsFs;
