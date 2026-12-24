//! What a program needs to run well on a desktop or as a service: its directories, a settings
//! file, logging, signals and systemd notifications. See `docs/app/index.md`.

mod json;
mod log;
mod notify;
mod paths;
mod settings;
mod signals;
mod sys;

pub use g1_fs::write_atomic;
pub use log::{Level, log, log_enabled, set_log_level};
pub use nanoserde::{self, DeJson, SerJson};
pub use notify::{Notice, notify, watchdog_interval};
pub use paths::Paths;
pub use settings::Settings;
pub use signals::{Signal, Signals};

g1_core::error! {
    /// What can go wrong in `g1-app`.
    pub enum Error {
        /// The settings file can't be written.
        Fs { source: g1_fs::Error } => "{source}",
        /// A file can't be read.
        Io { path: std::path::PathBuf, cause: std::io::Error } => "can't read {path:?}: {cause}",
        /// The settings file is not JSON that fits the struct.
        Parse { path: std::path::PathBuf, reason: String } => "bad settings in {path:?}: {reason}",
        /// The environment names no home directory.
        NoHome => "no home directory",
        /// [`Signals::listen`] was already called by this process.
        AlreadyListening => "signals are already being listened for",
        Signals { cause: std::io::Error } => "can't listen for signals: {cause}",
        Notify { cause: std::io::Error } => "can't notify the service manager: {cause}",
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/app/index.md")]
struct DocsApp;
