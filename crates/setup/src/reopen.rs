//! Keeps setup on the screen at login until it is finished.

use std::process::Command;
use std::time::{Duration, Instant};

/// A run that fails sooner than this counts towards giving up.
const QUICK: Duration = Duration::from_secs(5);
/// Failures in a row after which setup is broken, or the session is gone.
const LIMIT: u32 = 3;

/// Runs `wizard` again each time it ends, until `done`.
pub(crate) fn until_done(
    wizard: &mut Command,
    done: impl Fn() -> Result<bool, String>,
) -> Result<(), String> {
    let mut failures = 0;
    loop {
        let started = Instant::now();
        let status = wizard.status().map_err(|e| e.to_string())?;
        if done()? {
            return Ok(());
        }
        if status.success() || started.elapsed() >= QUICK {
            failures = 0;
        } else {
            failures += 1;
            if failures == LIMIT {
                return Err(format!("Setup keeps failing ({status})."));
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_wizard_returns_and_a_broken_one_is_left() {
        let runs = std::cell::Cell::new(0);
        until_done(&mut Command::new("true"), || {
            runs.set(runs.get() + 1);
            Ok(runs.get() == 2)
        })
        .expect("finished");
        assert_eq!(runs.get(), 2);
        assert!(until_done(&mut Command::new("false"), || Ok(false)).is_err());
    }
}
