//! The Updates settings page, sharing package update logic and UI with `tess-store`.

use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use g1::ui::{Element, Waker, column, label, row, spacer};
use g1::uic::{
    Size, Tone, Variant, badge, btn, muted, progress_bar, segmented, settings_row, settings_section,
};
use tess_store::pacman::{self, PendingUpdate, PkgSource, UpdateReport};
use tess_store::updates_ui::render_update_report;
use tess_ui::Packages;

use crate::admin::{Admin, Outcome};
use crate::channel::Channel;
use crate::work::{Job, Work};

/// What a running update reports.
enum Event {
    /// pacman or, with `true`, yay starts.
    Started(bool),
    Line(String),
}

/// How far a running update is.
#[derive(Default)]
struct Progress {
    aur: bool,
    packages: Packages,
    finishing: bool,
    /// The last line that was printed.
    line: String,
}

impl Progress {
    fn read(&mut self, event: Event) {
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
            "Building and installing AUR updates, which can take a while".into()
        } else if self.finishing {
            "Finishing up".into()
        } else {
            let doing = self.packages.doing();
            doing.unwrap_or_else(|| "Fetching the package lists".into())
        }
    }

    fn draw(&self) -> Element {
        let title = match self.percent() {
            Some(percent) => format!("Updating… {percent}%"),
            None => "Updating…".into(),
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

/// Sends the events of an update to the page and has it drawn.
struct Reporter {
    events: Sender<Event>,
    waker: Waker,
}

impl Reporter {
    fn send(&self, event: Event) {
        // The update goes on when the page is gone.
        drop(self.events.send(event));
        self.waker.wake();
    }
}

pub(crate) struct UpdatesPage {
    report: UpdateReport,
    checking: Option<Receiver<UpdateReport>>,
    applying: Option<Receiver<Outcome>>,
    status: Option<(bool, String)>,
    channel: Option<Channel>,
    /// The channel being switched to, while `applying` is that.
    switching: Option<Channel>,
    events: Option<Receiver<Event>>,
    /// There once the password was accepted.
    progress: Option<Progress>,
}

impl UpdatesPage {
    pub(crate) fn new() -> UpdatesPage {
        UpdatesPage {
            report: UpdateReport::default(),
            checking: None,
            applying: None,
            status: None,
            channel: None,
            switching: None,
            events: None,
            progress: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if self.checking.is_some() {
            return;
        }
        let simulated = work.simulated();
        self.channel = if simulated {
            self.channel.or(Some(Channel::Release))
        } else {
            Channel::current()
        };
        self.checking = Some(work.spawn(move || {
            if simulated {
                pacman::simulated_updates()
            } else {
                pacman::check_updates()
            }
        }));
    }

    #[cfg(test)]
    pub(crate) fn ready(&self) -> bool {
        self.checking.is_none() && self.channel.is_some()
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(report) = self.checking.poll() {
            self.report = report;
        }
        for event in self.events.iter().flat_map(Receiver::try_iter) {
            self.progress.get_or_insert_default().read(event);
        }
        if let Some(outcome) = self.applying.poll() {
            match outcome {
                Ok(msg) => {
                    if work.simulated() {
                        if self.switching.is_none() {
                            let aur = self.progress.as_ref().is_some_and(|p| p.aur);
                            let left = |u: &PendingUpdate| !aur && u.source == PkgSource::Aur;
                            self.report.updates.retain(left);
                        }
                        self.channel = self.switching.or(self.channel);
                    }
                    self.status = Some((true, msg));
                    if !work.simulated() {
                        self.refresh(work);
                    }
                }
                Err(err) => {
                    self.status = Some((false, err));
                }
            }
        }
        if self.applying.is_none() {
            self.switching = None;
            self.events = None;
            self.progress = None;
        }
    }

    pub(crate) fn render(&mut self, work: &Work, admin: &mut Admin) -> Element {
        let checking = self.checking.is_some();
        let busy = self.applying.is_some();

        let check_btn = btn("Check for updates", Variant::Outline, Size::Sm);
        if check_btn.clicked() && !checking && !busy {
            self.status = None;
            self.refresh(work);
        }

        let store_btn = btn("Open App Store", Variant::Ghost, Size::Sm);
        if store_btn.clicked() && !work.simulated() {
            drop(
                Command::new("tess-store")
                    .arg("--page")
                    .arg("updates")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn(),
            );
        }

        let mut actions = row().gap(8.0).align_center().child(check_btn);
        if self.report.count() > 0 {
            let sys_btn = btn("Update system", Variant::Outline, Size::Sm);
            if sys_btn.clicked() && !busy {
                self.start_update(work, admin, false);
            }
            let all_btn = btn("Update all", Variant::Primary, Size::Sm);
            if all_btn.clicked() && !busy {
                self.start_update(work, admin, true);
            }
            actions = actions.child(sys_btn).child(all_btn);
        }
        actions = actions.child(spacer()).child(store_btn);

        let mut page = column().gap(14.0).child(actions);
        if let Some((ok, msg)) = &self.status {
            page = page.child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(badge(
                        if *ok { "Done" } else { "Failed" },
                        if *ok { Tone::Success } else { Tone::Danger },
                    ))
                    .child(muted(msg)),
            );
        }
        if let Some(progress) = &self.progress {
            page = page.child(progress.draw());
        }
        page.child(self.channel_section(admin, checking || busy))
            .child(render_update_report(&self.report, checking, None))
    }

    fn channel_section(&mut self, admin: &mut Admin, busy: bool) -> Element {
        let active = Channel::ALL
            .iter()
            .position(|channel| Some(*channel) == self.channel)
            .unwrap_or(Channel::ALL.len());
        let control = segmented("update-channel", &Channel::NAMES, active);
        if let Some(picked) = control.selected()
            && picked != active
            && !busy
        {
            let channel = Channel::ALL[picked];
            self.status = None;
            self.switching = Some(channel);
            self.applying = Some(admin.ask(
                format!("Get TessOS updates from the {} channel.", channel.name()),
                move |sudo| channel.switch(sudo),
            ));
        }
        let hint = match self.channel {
            Some(Channel::Release) => "Tested versions, published now and then.",
            Some(Channel::Nightly) => {
                "The latest changes, less tested. After going back to Release, newer packages stay \
                 until a release catches up."
            }
            None => "TessOS packages come from a server of your own.",
        };
        settings_section(
            "TessOS version",
            "",
            vec![settings_row("Channel", hint, control)],
        )
    }

    fn start_update(&mut self, work: &Work, admin: &mut Admin, include_aur: bool) {
        self.status = None;
        let (events, receive) = channel();
        self.events = Some(receive);
        let report = Reporter {
            events,
            waker: work.waker.clone(),
        };
        if work.simulated() {
            self.applying = Some(work.spawn(move || {
                simulate(&report, include_aur);
                Ok("Simulated updates applied.".into())
            }));
            return;
        }
        let what = if include_aur {
            "Update all system, TessOS and AUR packages."
        } else {
            "Update official and TessOS packages."
        };
        self.applying = Some(admin.ask(what, move |sudo| {
            let line = |line: &str| report.send(Event::Line(line.to_owned()));
            report.send(Event::Started(false));
            // `Packages` reads English. Without stdbuf pacman holds back the lines of all downloads.
            let update = "LC_ALL=C /usr/bin/stdbuf -oL /usr/bin/pacman -Syu --noconfirm";
            let update: Vec<&str> = update.split(' ').collect();
            sudo.follow("/usr/bin/env", &update, line)?;
            if include_aur {
                report.send(Event::Started(true));
                pacman::run_aur_updates(line)?;
                return Ok("System and AUR packages updated.".into());
            }
            Ok("System packages updated.".into())
        }));
    }
}

/// A made-up update, at a pace that can be watched.
fn simulate(report: &Reporter, include_aur: bool) {
    let say = |line: &str| {
        report.send(Event::Line(line.to_owned()));
        std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 400 }));
    };
    report.send(Event::Started(false));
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
        report.send(Event::Started(true));
        say("==> Making package: sample-app");
        say("==> Finished making: sample-app");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_progress_rises_through_an_update() {
        let (events, receive) = channel();
        let waker = Waker::default();
        simulate(&Reporter { events, waker }, true);
        let mut progress = Progress::default();
        let mut seen = Vec::new();
        for event in receive.try_iter() {
            progress.read(event);
            seen.push(progress.percent());
        }
        let system: Vec<u8> = seen.iter().copied().map_while(|percent| percent).collect();
        assert!(system.is_sorted());
        assert_eq!((system.first(), system.last()), (Some(&0), Some(&95)));
        assert_eq!(seen.last(), Some(&None), "the AUR has no percentage");
        assert_eq!(progress.line, "==> Finished making: sample-app");
    }
}
