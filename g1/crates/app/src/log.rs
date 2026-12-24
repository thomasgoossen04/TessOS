//! Log lines on stderr, with the priority systemd reads when stderr is the journal.

use std::fmt::{self, Arguments, Write as _};
use std::io::Write;
use std::str::FromStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::sys;

/// How much a message matters, most first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    const ALL: [Level; 4] = [Level::Error, Level::Warn, Level::Info, Level::Debug];

    fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }

    /// The syslog priority.
    fn priority(self) -> u8 {
        match self {
            Level::Error => 3,
            Level::Warn => 4,
            Level::Info => 6,
            Level::Debug => 7,
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Level {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Level, Self::Err> {
        Level::ALL
            .into_iter()
            .find(|level| level.name() == text)
            .ok_or("expected error, warn, info or debug")
    }
}

const UNSET: u8 = u8::MAX;
static LIMIT: AtomicU8 = AtomicU8::new(UNSET);

/// Logs `level` and everything that matters more. Without this call the `G1_LOG` variable decides,
/// and without that the limit is `Info`.
pub fn set_log_level(level: Level) {
    LIMIT.store(level as u8, Ordering::Relaxed);
}

/// Whether a message of this level is written.
pub fn log_enabled(level: Level) -> bool {
    let mut limit = LIMIT.load(Ordering::Relaxed);
    if limit == UNSET {
        let named = std::env::var("G1_LOG").ok().and_then(|v| v.parse().ok());
        limit = named.unwrap_or(Level::Info) as u8;
        let _ = LIMIT.compare_exchange(UNSET, limit, Ordering::Relaxed, Ordering::Relaxed);
    }
    level as u8 <= limit
}

/// What the `log_*!` macros call.
pub fn log(level: Level, message: Arguments) {
    if !log_enabled(level) {
        return;
    }
    static JOURNAL: OnceLock<bool> = OnceLock::new();
    let journal = *JOURNAL.get_or_init(sys::stderr_is_journal);
    let text = format(level, journal, message);
    let _ = std::io::stderr().lock().write_all(text.as_bytes());
}

/// Every line carries the level, as the journal reads stderr line by line.
fn format(level: Level, journal: bool, message: Arguments) -> String {
    let message = message.to_string();
    let mut out = String::new();
    for line in message.trim_end_matches('\n').split('\n') {
        let _ = match journal {
            true => writeln!(out, "<{}>{line}", level.priority()),
            false => writeln!(out, "{level}: {line}"),
        };
    }
    out
}

/// Logs at [`Level::Error`], with the arguments of `format!`.
#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::log($crate::Level::Error, ::core::format_args!($($arg)*)) };
}

/// Logs at [`Level::Warn`], with the arguments of `format!`.
#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::log($crate::Level::Warn, ::core::format_args!($($arg)*)) };
}

/// Logs at [`Level::Info`], with the arguments of `format!`.
#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::log($crate::Level::Info, ::core::format_args!($($arg)*)) };
}

/// Logs at [`Level::Debug`], with the arguments of `format!`.
#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => { $crate::log($crate::Level::Debug, ::core::format_args!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_carries_the_level() {
        let message = format_args!("a\nb\n");
        assert_eq!(format(Level::Warn, false, message), "warn: a\nwarn: b\n");
        assert_eq!(format(Level::Error, true, format_args!("x")), "<3>x\n");
    }

    #[test]
    fn levels_parse_by_name() {
        assert_eq!("debug".parse(), Ok(Level::Debug));
        assert!("loud".parse::<Level>().is_err());
    }
}
