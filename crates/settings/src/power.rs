//! The Power page: the power profile (`tess_bar::profiles`) and how long the computer waits before
//! it locks, turns its displays off and sleeps (`tess_shell::idle`).

use std::path::Path;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, column};
use g1::uic::{Tone, callout, muted, segmented, select_scrolling, settings_row, settings_section};
use tess_bar::profiles::{self, Profiles};
use tess_shell::idle::{self, Times};

use crate::work::{Job, Work};

/// The waits offered, in seconds; 0 is never.
const WAITS: [u32; 10] = [60, 120, 180, 300, 600, 900, 1800, 3600, 7200, 0];

fn wait_name(seconds: u32) -> String {
    match seconds {
        0 => "Never".into(),
        60 => "1 minute".into(),
        3600 => "1 hour".into(),
        s if s % 3600 == 0 => format!("{} hours", s / 3600),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    }
}

/// The Hypridle config in use.
fn config(home: &Path) -> Result<String, String> {
    let own = idle::user_file(home);
    let path = if own.is_file() {
        own
    } else {
        idle::SYSTEM.into()
    };
    std::fs::read_to_string(&path).map_err(|e| format!("can't read {}: {e}", path.display()))
}

fn save(home: &Path, times: Times) -> Result<(), String> {
    let path = idle::user_file(home);
    g1::fs::write_atomic(&path, times.set_in(&config(home)?).as_bytes())
        .map_err(|e| format!("can't write {}: {e}", path.display()))?;
    // Hyprland starts it, so it outlives this window.
    crate::hypr::eval("hl.exec_cmd(\"tess-shell idle\")")
}

struct Snapshot {
    profiles: Result<Option<Profiles>, String>,
    times: Result<Times, String>,
}

pub(crate) struct PowerPage {
    snapshot: Option<Snapshot>,
    reading: Option<Receiver<Snapshot>>,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
    open: [bool; 3],
}

impl PowerPage {
    pub(crate) fn new() -> PowerPage {
        PowerPage {
            snapshot: None,
            reading: None,
            job: None,
            error: String::new(),
            open: [false; 3],
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.snapshot.get_or_insert_with(|| Snapshot {
                profiles: Ok(Some(Profiles::sample())),
                times: Ok(Times::default()),
            });
            return;
        };
        if self.reading.is_none() {
            self.reading = Some(work.spawn(move || Snapshot {
                profiles: profiles::read(),
                times: config(&home).map(|text| Times::parse(&text)),
            }));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(snapshot) = self.reading.poll() {
            self.snapshot = Some(snapshot);
        }
        if let Some(done) = self.job.poll() {
            if let Err(e) = done {
                self.error = e;
            }
            self.refresh(work);
        }
    }

    fn run(&mut self, work: &Work, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.error.clear();
        if !work.simulated() {
            self.job = Some(work.spawn(job));
        }
    }

    pub(crate) fn render(&mut self, work: &Work) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout("Power", &self.error, Tone::Danger));
        }
        let Some(snapshot) = &self.snapshot else {
            return page.child(muted("Reading the power settings…"));
        };
        let (profiles, times) = (snapshot.profiles.clone(), snapshot.times.clone());
        // One change at a time: the controls wait for the last one.
        let busy = self.job.is_some();
        page = page.child(match profiles {
            Ok(profiles) => self.profile(work, profiles, busy),
            Err(e) => callout("Power profile", &e, Tone::Warning),
        });
        page.child(match times {
            Ok(times) => self.idle(work, times, busy),
            Err(e) => callout("When you are away", &e, Tone::Warning),
        })
    }

    fn profile(&mut self, work: &Work, profiles: Option<Profiles>, busy: bool) -> Element {
        let Some(mut profiles) = profiles else {
            return settings_section(
                "Power profile",
                "",
                vec![settings_row(
                    "Not available",
                    "The package power-profiles-daemon provides the profiles.",
                    muted(""),
                )],
            );
        };
        let names: Vec<&str> = profiles
            .available
            .iter()
            .map(|p| profiles::label(p))
            .collect();
        let active = profiles
            .available
            .iter()
            .position(|p| *p == profiles.active)
            .unwrap_or(0);
        let choice = segmented("power-profile", &names, active).disabled(busy);
        if let Some(picked) = choice.selected()
            && picked != active
            && !busy
        {
            let profile = profiles.available[picked].clone();
            profiles.active.clone_from(&profile);
            if let Some(snapshot) = &mut self.snapshot {
                snapshot.profiles = Ok(Some(profiles.clone()));
            }
            self.run(work, move || profiles::set(&profile));
        }
        let hint = if profiles.degraded.is_empty() {
            "Trades speed for less power, heat and noise.".to_owned()
        } else {
            format!("Performance is held back: {}.", profiles.degraded)
        };
        settings_section(
            "Power profile",
            "",
            vec![settings_row("Profile", &hint, choice)],
        )
    }

    fn idle(&mut self, work: &Work, times: Times, busy: bool) -> Element {
        let mut new = times;
        let [lock, displays, suspend] = &mut self.open;
        let rows = vec![
            settings_row(
                "Lock the session",
                "Your password opens it again.",
                wait("idle-lock", &mut new.lock, lock, busy),
            ),
            settings_row(
                "Turn the displays off",
                "",
                wait("idle-displays", &mut new.displays, displays, busy),
            ),
            settings_row(
                "Suspend",
                "Locks the session first.",
                wait("idle-suspend", &mut new.suspend, suspend, busy),
            ),
        ];
        if new != times && !busy {
            if let Some(snapshot) = &mut self.snapshot {
                snapshot.times = Ok(new);
            }
            if let Some(home) = work.home.clone() {
                self.run(work, move || save(&home, new));
            }
        }
        settings_section(
            "When you are away",
            "Counted from the last key press or mouse movement. Playing video holds them off.",
            rows,
        )
    }
}

fn wait(id: &str, seconds: &mut u32, open: &mut bool, busy: bool) -> Element {
    let mut waits = WAITS.to_vec();
    if !waits.contains(seconds) {
        // Never is last.
        let at = waits
            .iter()
            .position(|w| *w == 0 || *w > *seconds)
            .unwrap_or(0);
        waits.insert(at, *seconds);
    }
    let names: Vec<String> = waits.iter().map(|w| wait_name(*w)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut chosen = waits.iter().position(|w| w == seconds).unwrap_or(0);
    let list = select_scrolling(id, &names, &mut chosen, open, crate::view::MENU_ROWS)
        .width(150.0)
        .disabled(busy);
    if list.changed() && !busy {
        *seconds = waits[chosen];
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_read_well() {
        let names: Vec<String> = WAITS.map(wait_name).to_vec();
        assert_eq!(names[0], "1 minute");
        assert_eq!(names[4], "10 minutes");
        assert_eq!(names[7..], ["1 hour", "2 hours", "Never"]);
        assert_eq!(wait_name(90), "90 seconds");
    }
}
