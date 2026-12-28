//! Warns when the battery runs low, and suspends the computer before it is empty.

use std::process::Command;
use std::time::{Duration, Instant};

use g1::dbus::Result;
use g1::uic::tr;
use tess_shell::battery::{self, Battery};

use crate::bus;

const EVERY: Duration = Duration::from_secs(20);
/// How long the last warning stands before the computer suspends.
const GRACE: Duration = Duration::from_secs(60);
/// Above this a warning is out of date, as after charging while the computer slept.
const ENOUGH: u32 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Low,
    VeryLow,
    Empty,
}

impl Level {
    fn of(percent: u32) -> Option<Level> {
        match percent {
            0..=5 => Some(Level::Empty),
            6..=10 => Some(Level::VeryLow),
            11..=20 => Some(Level::Low),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Act {
    Warn(Level),
    Suspend,
    /// The computer is charging or was charged, so the warning goes.
    Withdraw,
}

/// What the owner was told since the battery was last charged.
#[derive(Default)]
struct Watch {
    told: Option<Level>,
    suspend_at: Option<Instant>,
}

impl Watch {
    fn step(&mut self, battery: Option<Battery>, now: Instant) -> Option<Act> {
        let Some(battery) = battery.filter(|b| b.discharging && b.percent <= ENOUGH) else {
            self.suspend_at = None;
            return self.told.take().map(|_| Act::Withdraw);
        };
        // The percentage may go up a little while the battery empties.
        let level = Level::of(battery.percent).max(self.told);
        if self.suspend_at.is_some_and(|at| at <= now) {
            // Whoever wakes the computer without a charger is warned again.
            self.suspend_at = None;
            self.told = Some(Level::VeryLow);
            return Some(Act::Suspend);
        }
        if level == self.told {
            return None;
        }
        self.told = level;
        if level == Some(Level::Empty) {
            self.suspend_at = Some(now + GRACE);
        }
        level.map(Act::Warn)
    }
}

/// Shows a warning in place of the one before it, `last`.
fn warn(level: Level, percent: u32, last: &mut u32) -> Result<()> {
    let (summary, body) = match level {
        Level::Low => (
            tr!("Battery is low"),
            tr!("{percent}% left.", percent = percent),
        ),
        Level::VeryLow => (
            tr!("Battery is very low"),
            tr!("{percent}% left. Connect the charger.", percent = percent),
        ),
        Level::Empty => (
            tr!("Battery is almost empty"),
            tr!(
                "{percent}% left. The computer suspends in a minute unless you connect the charger.",
                percent = percent
            ),
        ),
    };
    *last = bus::battery(*last, &summary, &body, level != Level::Low)?;
    Ok(())
}

/// Follows the battery for as long as the session lasts.
pub(crate) fn watch() {
    let (mut watch, mut shown) = (Watch::default(), 0);
    loop {
        let battery = battery::read();
        let done = match watch.step(battery, Instant::now()) {
            None => Ok(()),
            Some(Act::Warn(level)) => {
                let percent = battery.map_or(0, |b| b.percent);
                warn(level, percent, &mut shown).map_err(|e| e.to_string())
            }
            Some(Act::Withdraw) => {
                // It is gone already if the owner closed it or it timed out.
                let _ = bus::withdraw(shown);
                shown = 0;
                Ok(())
            }
            Some(Act::Suspend) => match Command::new("tess-shell").arg("suspend").status() {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(format!("can't suspend: {status}")),
                Err(e) => Err(format!("can't start tess-shell: {e}")),
            },
        };
        if let Err(e) = done {
            eprintln!("tess-notifications: battery: {e}");
        }
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(percent: u32, discharging: bool) -> Option<Battery> {
        Some(Battery {
            percent,
            discharging,
        })
    }

    #[test]
    fn each_level_warns_once_until_the_charger_is_connected() {
        let now = Instant::now();
        let mut watch = Watch::default();
        assert_eq!(watch.step(None, now), None);
        assert_eq!(watch.step(at(4, false), now), None);
        assert_eq!(watch.step(at(21, true), now), None);
        assert_eq!(watch.step(at(20, true), now), Some(Act::Warn(Level::Low)));
        assert_eq!(watch.step(at(21, true), now), None);
        assert_eq!(watch.step(at(20, true), now), None);
        assert_eq!(
            watch.step(at(9, true), now),
            Some(Act::Warn(Level::VeryLow))
        );
        assert_eq!(watch.step(at(9, false), now), Some(Act::Withdraw));
        assert_eq!(watch.step(at(9, false), now), None);
        assert_eq!(
            watch.step(at(9, true), now),
            Some(Act::Warn(Level::VeryLow))
        );
    }

    #[test]
    fn an_almost_empty_battery_suspends_after_a_minute() {
        let now = Instant::now();
        let later = now + GRACE;
        let mut watch = Watch::default();
        let warned = Some(Act::Warn(Level::Empty));
        assert_eq!(watch.step(at(5, true), now), warned);
        assert_eq!(watch.step(at(6, true), now + GRACE / 2), None);
        assert_eq!(watch.step(at(5, true), later), Some(Act::Suspend));
        // Woken without a charger.
        assert_eq!(watch.step(at(4, true), later), warned);
        assert_eq!(watch.step(at(4, false), later + GRACE), Some(Act::Withdraw));
        assert_eq!(watch.step(at(4, true), later + GRACE), warned);
        // Charged while it slept.
        let slept = later + GRACE * 2;
        assert_eq!(watch.step(at(4, true), slept), Some(Act::Suspend));
        assert_eq!(watch.step(at(80, true), slept), Some(Act::Withdraw));
        assert_eq!(watch.step(at(80, true), slept), None);
    }
}
