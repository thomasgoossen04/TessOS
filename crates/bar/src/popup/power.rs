//! The popup of the battery and the power button: the battery with the time it lasts, the power
//! profile, and locking, restarting or turning off the computer.

use super::{Outcome, caption, glyph, launch_power, menu_row, note, power_action_label, title};
use crate::power;
use g1::ui::{Align, Element, Waker, column, div, label, row, spacer};
use g1::uic::{ThemeColors, Tone, UiIcon, progress_bar, segmented, tr};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tess_bar::battery::{self, Battery, Status};
use tess_bar::profiles::{self, Profiles};

enum Update {
    Battery(Battery),
    Profiles(Option<Profiles>),
    /// What became of choosing a profile.
    Chosen(Result<(), String>),
}

/// The mean rate since the battery began to charge or discharge. The momentary one jumps with
/// everything the computer does, and the time left with it.
#[derive(Default)]
struct Rate {
    status: Option<Status>,
    sum: f64,
    count: u32,
}

impl Rate {
    fn add(&mut self, battery: &Battery) {
        if self.status != Some(battery.status) {
            *self = Rate {
                status: Some(battery.status),
                ..Rate::default()
            };
        }
        self.sum += battery.rate;
        self.count += 1;
    }

    fn mean(&self) -> f64 {
        self.sum / f64::from(self.count.max(1))
    }
}

#[derive(Default)]
pub(super) struct PowerPanel {
    battery: Option<Battery>,
    rate: Rate,
    profiles: Option<Profiles>,
    updates: Option<(Sender<Update>, Receiver<Update>)>,
    waker: Option<Waker>,
    error: String,
    simulate: bool,
}

impl PowerPanel {
    pub(super) fn start(&mut self, waker: Waker, simulate: bool) {
        self.simulate = simulate;
        self.waker = Some(waker);
        if simulate {
            self.take(Update::Battery(Battery::sample()));
            self.take(Update::Profiles(Some(Profiles::sample())));
            return;
        }
        self.updates = Some(mpsc::channel());
        self.run(|send| send(Update::Profiles(profiles::read().ok().flatten())));
        self.run(|send| {
            while let Some(battery) = battery::read() {
                send(Update::Battery(battery));
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    /// Runs `job` on a thread, with what sends its updates.
    fn run(&self, job: impl FnOnce(&dyn Fn(Update)) + Send + 'static) {
        if let (Some((tx, _)), Some(waker)) = (&self.updates, &self.waker) {
            let (tx, waker) = (tx.clone(), waker.clone());
            std::thread::spawn(move || {
                job(&|update| {
                    let _ = tx.send(update);
                    waker.wake();
                });
            });
        }
    }

    fn take(&mut self, update: Update) {
        match update {
            Update::Battery(battery) => {
                self.rate.add(&battery);
                self.battery = Some(battery);
            }
            Update::Profiles(profiles) => self.profiles = profiles,
            Update::Chosen(result) => self.error = result.err().unwrap_or_default(),
        }
    }

    pub(super) fn render(&mut self, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        while let Some(update) = self.updates.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
            self.take(update);
        }
        let mut body = column().gap(12.0);
        body = match &self.battery {
            Some(battery) => body.child(self.battery(battery, colors)),
            None => body.child(title(&tr!("Power"), colors)),
        };
        if let Some(profiles) = &mut self.profiles {
            let (choice, picked) = profile_choice("power-profile", profiles, colors);
            body = body.child(choice);
            if !profiles.degraded.is_empty() {
                let text =
                    tr!("The computer holds performance back, for example because it is hot.");
                body = body.child(note(&text, colors));
            }
            if let Some(profile) = picked {
                self.run(move |send| {
                    send(Update::Chosen(profiles::set(&profile)));
                    send(Update::Profiles(profiles::read().ok().flatten()));
                });
            }
        }
        if !self.error.is_empty() {
            let error = label(self.error.clone()).text_size(12.5);
            body = body.child(error.text_color(colors.danger));
        }
        let mut rows = column().gap(1.0);
        for action in power::actions() {
            let item = menu_row(
                &format!("power-{}", action.label),
                Some(glyph(action.icon, 16.0, colors.text)),
                &power_action_label(action.label),
                colors.text,
                colors,
            );
            if item.clicked() {
                launch_power(&action.launcher(), self.simulate);
                outcome.close_now = true;
            }
            rows = rows.child(item);
        }
        body.child(div().height(1.0).background(colors.line))
            .child(rows)
    }

    fn battery(&self, battery: &Battery, colors: &ThemeColors) -> Element {
        let (icon, tone) = match battery.status {
            Status::Charging => (UiIcon::BatteryCharging, Tone::Success),
            _ if battery.percent < 15 => (UiIcon::BatteryWarning, Tone::Danger),
            _ => (UiIcon::BatteryFull, Tone::Accent),
        };
        let mut state = row()
            .child(caption(&says(battery, self.rate.mean()), colors))
            .child(spacer());
        if battery.rate >= 0.1 {
            let rate = format!("{:.1}", battery.rate);
            state = state.child(caption(&tr!("{rate} W", rate = rate), colors));
        }
        column()
            .id("power-battery")
            .gap(8.0)
            .child(
                row()
                    .align(Align::Center)
                    .gap(8.0)
                    .child(glyph(icon, 18.0, colors.text))
                    .child(title(&tr!("Battery"), colors))
                    .child(spacer())
                    .child(title(&format!("{}%", battery.percent), colors)),
            )
            .child(progress_bar(battery.percent as f32 / 100.0, tone))
            .child(state)
    }
}

/// What the battery does, and for how long at `rate` watts.
fn says(battery: &Battery, rate: f64) -> String {
    let time = battery.minutes(rate).map(|minutes| match minutes {
        0..60 => tr!("{minutes} min", minutes = minutes),
        _ => tr!(
            "{hours} h {minutes} min",
            hours = minutes / 60,
            minutes = minutes % 60
        ),
    });
    match (battery.status, time) {
        (Status::Charging, Some(time)) => tr!("Charging, full in about {time}", time = time),
        (Status::Charging, None) => tr!("Charging"),
        (Status::Discharging, Some(time)) => tr!("About {time} left", time = time),
        (Status::Discharging, None) => tr!("On battery"),
        (Status::Full, _) => tr!("Fully charged"),
        (Status::Idle, _) => tr!("Plugged in, not charging"),
    }
}

fn profile_label(profile: &str) -> String {
    match profile {
        "power-saver" => tr!("Power saver"),
        "balanced" => tr!("Balanced"),
        "performance" => tr!("Performance"),
        other => profiles::label(other).to_owned(),
    }
}

/// The control for the power profile, and the profile that was just chosen, which it then shows.
pub(super) fn profile_choice(
    id: &str,
    profiles: &mut Profiles,
    colors: &ThemeColors,
) -> (Element, Option<String>) {
    let labels: Vec<String> = profiles
        .available
        .iter()
        .map(|p| profile_label(p))
        .collect();
    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
    let active = profiles
        .available
        .iter()
        .position(|p| *p == profiles.active)
        .unwrap_or(0);
    let choice = segmented(id, &names, active);
    let picked = choice.selected().filter(|picked| *picked != active);
    let picked = picked.map(|picked| profiles.available[picked].clone());
    if let Some(profile) = &picked {
        profiles.active.clone_from(profile);
    }
    let control = column()
        .gap(6.0)
        .child(caption(&tr!("Power profile"), colors))
        .child(choice);
    (control, picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_the_battery_lasts() {
        let sample = Battery::sample();
        let with = |status| Battery { status, ..sample };
        assert_eq!(says(&sample, 9.6), "About 3 h 20 min left");
        assert_eq!(says(&sample, 0.0), "On battery");
        let charging = says(&with(Status::Charging), 36.0);
        assert_eq!(charging, "Charging, full in about 30 min");
        assert_eq!(says(&with(Status::Full), 9.6), "Fully charged");
    }

    #[test]
    fn the_rate_starts_over_when_the_plug_changes() {
        let mut rate = Rate::default();
        let mut battery = Battery::sample();
        for watts in [10.0, 20.0] {
            battery.rate = watts;
            rate.add(&battery);
        }
        assert_eq!(rate.mean(), 15.0);
        battery.status = Status::Charging;
        battery.rate = 40.0;
        rate.add(&battery);
        assert_eq!(rate.mean(), 40.0);
    }
}
