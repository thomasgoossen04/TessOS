//! An update of the system, run or made up, and how far it is.

use std::time::Duration;

use g1::ui::{Element, column, label};
use g1::uic::{Tone, muted, progress_bar, tr};
use tess_ui::Packages;

use crate::pacman;

/// What a running update reports.
pub enum Event {
    /// pacman or, with `true`, yay starts.
    Started(bool),
    Line(String),
}

/// How far a running update is.
#[derive(Default)]
pub struct Progress {
    pub aur: bool,
    packages: Packages,
    finishing: bool,
    /// The last line that was printed.
    line: String,
}

impl Progress {
    pub fn read(&mut self, event: Event) {
        match event {
            Event::Started(aur) => {
                *self = Progress {
                    aur,
                    ..Progress::default()
                };
            }
            Event::Line(line) => {
                self.packages.read(&line);
                self.finishing |= line.starts_with(":: Running post-transaction hooks");
                let shown: String = line.chars().filter(|c| !c.is_control()).collect();
                if !shown.trim().is_empty() {
                    self.line = shown.trim().to_owned();
                }
            }
        }
    }

    /// `None` for the AUR, where building takes most of the time.
    fn percent(&self) -> Option<u8> {
        let packages = self.packages.percent(5, 95).unwrap_or(0);
        (!self.aur).then_some(if self.finishing { 95 } else { packages })
    }

    fn doing(&self) -> String {
        if self.aur {
            tr!("Building and installing AUR updates, which can take a while")
        } else if self.finishing {
            tr!("Finishing up")
        } else {
            let doing = self.packages.doing();
            doing.unwrap_or_else(|| tr!("Fetching the package lists"))
        }
    }

    pub fn draw(&self) -> Element {
        let title = match self.percent() {
            Some(percent) => tr!("Updating… {percent}%", percent = percent),
            None => tr!("Updating…"),
        };
        let mut body = column()
            .id("update-progress")
            .gap(6.0)
            .child(label(title).medium());
        if let Some(percent) = self.percent() {
            body = body.child(progress_bar(f32::from(percent) / 100.0, Tone::Accent));
        }
        body.child(muted(&self.doing()))
            .child(muted(&self.line).truncate())
    }
}

/// Updates the system and, with the owner's password as `aur`, the AUR packages. `sudo` runs a
/// program as root and passes on the lines it prints.
pub fn update(
    report: &dyn Fn(Event),
    aur: Option<&str>,
    sudo: impl FnOnce(&str, &[&str], &mut dyn FnMut(&str)) -> Result<(), String>,
) -> Result<String, String> {
    let mut line = |line: &str| report(Event::Line(line.to_owned()));
    report(Event::Started(false));
    // `Packages` reads English. Without stdbuf pacman holds back the lines of all downloads.
    let update = "LC_ALL=C /usr/bin/stdbuf -oL /usr/bin/pacman -Syu --noconfirm";
    let update: Vec<&str> = update.split(' ').collect();
    sudo("/usr/bin/env", &update, &mut line)?;
    if let Some(password) = aur {
        report(Event::Started(true));
        pacman::run_aur_updates(password, line)?;
        return Ok(tr!("System and AUR packages updated."));
    }
    Ok(tr!("System packages updated."))
}

/// A made-up update that waits for `pace` after each line, so that it can be watched.
pub fn simulate(report: &dyn Fn(Event), include_aur: bool, pace: Duration) {
    let say = |line: &str| {
        report(Event::Line(line.to_owned()));
        std::thread::sleep(pace);
    };
    report(Event::Started(false));
    say(" core downloading...");
    say("Packages (3) linux  mesa  tess-bar");
    for package in ["linux", "mesa", "tess-bar"] {
        say(&format!(" {package} downloading..."));
    }
    for package in ["linux", "mesa", "tess-bar"] {
        say(&format!("upgrading {package}..."));
    }
    say(":: Running post-transaction hooks...");
    if include_aur {
        report(Event::Started(true));
        say("==> Making package: sample-app");
        say("==> Finished making: sample-app");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_progress_rises_through_an_update() {
        let state = RefCell::new((Progress::default(), Vec::new()));
        let read = |event| {
            let (progress, seen) = &mut *state.borrow_mut();
            progress.read(event);
            seen.push(progress.percent());
        };
        simulate(&read, true, Duration::ZERO);
        let (progress, seen) = state.into_inner();
        let system: Vec<u8> = seen.iter().copied().map_while(|percent| percent).collect();
        assert!(system.is_sorted());
        assert_eq!((system.first(), system.last()), (Some(&0), Some(&95)));
        assert_eq!(seen.last(), Some(&None), "the AUR has no percentage");
        assert_eq!(progress.line, "==> Finished making: sample-app");
    }

    #[test]
    fn a_failed_system_update_leaves_the_aur_alone() {
        let started = RefCell::new(Vec::new());
        let report = |event| {
            if let Event::Started(aur) = event {
                started.borrow_mut().push(aur);
            }
        };
        let result = update(&report, Some("x"), |_, _, _| Err("no".into()));
        assert_eq!(result, Err("no".into()));
        assert_eq!(*started.borrow(), [false]);
    }
}
