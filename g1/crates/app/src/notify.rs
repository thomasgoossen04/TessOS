//! Telling systemd how a service is doing, as `sd_notify` does.

use std::time::Duration;

use crate::{Error, sys};

/// A change of state to report.
#[derive(Clone, Copy, Debug)]
pub enum Notice<'a> {
    /// Startup, or a reload, is done.
    Ready,
    /// Settings are being read again; send `Ready` when they are.
    Reloading,
    Stopping,
    /// One line shown by `systemctl status`.
    Status(&'a str),
    /// The program is alive. See [`watchdog_interval`].
    Watchdog,
}

/// Sends the notice to the service manager. Does nothing, successfully, without one.
pub fn notify(notice: Notice) -> Result<(), Error> {
    let Some(socket) = std::env::var_os("NOTIFY_SOCKET") else {
        return Ok(());
    };
    let message = message(notice, sys::monotonic_micros());
    sys::notify(&socket, message.as_bytes()).map_err(|cause| Error::Notify { cause })
}

fn message(notice: Notice, now: u64) -> String {
    match notice {
        Notice::Ready => "READY=1".to_owned(),
        Notice::Reloading => format!("RELOADING=1\nMONOTONIC_USEC={now}"),
        Notice::Stopping => "STOPPING=1".to_owned(),
        Notice::Status(text) => format!("STATUS={}", text.replace('\n', " ")),
        Notice::Watchdog => "WATCHDOG=1".to_owned(),
    }
}

/// How long systemd waits for a `Watchdog` notice before it takes the service for hung, if the
/// unit sets `WatchdogSec=`. Send one at half this interval.
pub fn watchdog_interval() -> Option<Duration> {
    let number = |key| std::env::var(key).ok()?.parse::<u64>().ok();
    let for_us = number("WATCHDOG_PID").is_none_or(|pid| pid == u64::from(std::process::id()));
    let micros = number("WATCHDOG_USEC").filter(|_| for_us)?;
    Some(Duration::from_micros(micros))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_are_written_as_systemd_reads_them() {
        assert_eq!(message(Notice::Ready, 5), "READY=1");
        assert_eq!(
            message(Notice::Reloading, 5),
            "RELOADING=1\nMONOTONIC_USEC=5"
        );
        assert_eq!(message(Notice::Status("a\nb"), 5), "STATUS=a b");
    }
}
