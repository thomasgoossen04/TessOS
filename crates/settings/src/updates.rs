//! The Updates settings page, sharing package update logic and UI with `tess-store`.

use crate::words::in_language;
use g1::uic::tr;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use g1::ui::{Element, column, row, spacer};
use g1::uic::{
    Size, Tone, Variant, badge, btn, muted, segmented, settings_row, settings_section,
    switch_toggle,
};
use tess_shell::migrate;
use tess_store::pacman::{self, PendingUpdate, PkgSource, UpdateReport};
use tess_store::progress::{self, Event, Progress};
use tess_store::updates_ui::render_update_report;

use crate::admin::{Admin, Outcome};
use crate::channel::Channel;
use crate::work::{Job, Work};

pub(crate) struct UpdatesPage {
    report: UpdateReport,
    checking: Option<Receiver<UpdateReport>>,
    applying: Option<Receiver<Outcome>>,
    status: Option<(bool, String)>,
    channel: Option<Channel>,
    /// The channel being switched to, while `applying` is that.
    switching: Option<Channel>,
    events: Option<Receiver<Event>>,
    /// Whether old config files are brought up to date.
    migrates: bool,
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
            migrates: true,
            progress: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if self.checking.is_some() {
            return;
        }
        let simulated = work.simulated();
        if let Some(home) = &work.home {
            self.migrates = migrate::automatic(home);
        }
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

        let check_btn = btn(&tr!("Check for updates"), Variant::Outline, Size::Sm);
        if check_btn.clicked() && !checking && !busy {
            self.status = None;
            self.refresh(work);
        }

        let store_btn = btn(&tr!("Open App Store"), Variant::Ghost, Size::Sm);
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
            let sys_btn = btn(&tr!("Update system"), Variant::Outline, Size::Sm);
            if sys_btn.clicked() && !busy {
                self.start_update(work, admin, false);
            }
            let all_btn = btn(&tr!("Update all"), Variant::Primary, Size::Sm);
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
                        &if *ok { tr!("Done") } else { tr!("Failed") },
                        if *ok { Tone::Success } else { Tone::Danger },
                    ))
                    .child(muted(msg)),
            );
        }
        if let Some(progress) = &self.progress {
            page = page.child(progress.draw());
        }
        page.child(self.channel_section(admin, checking || busy))
            .child(self.config_section(work))
            .child(render_update_report(&self.report, checking, None))
    }

    fn channel_section(&mut self, admin: &mut Admin, busy: bool) -> Element {
        let active = Channel::ALL
            .iter()
            .position(|channel| Some(*channel) == self.channel)
            .unwrap_or(Channel::ALL.len());
        let control = segmented(
            "update-channel",
            &Channel::NAMES
                .map(in_language)
                .each_ref()
                .map(String::as_str),
            active,
        );
        if let Some(picked) = control.selected()
            && picked != active
            && !busy
        {
            let channel = Channel::ALL[picked];
            self.status = None;
            self.switching = Some(channel);
            self.applying = Some(admin.ask(
                tr!(
                    "Get TessOS updates from the {channel} channel.",
                    channel = channel.name()
                ),
                move |sudo| channel.switch(sudo),
            ));
        }
        let hint = match self.channel {
            Some(Channel::Release) => tr!("Tested versions, published now and then."),
            Some(Channel::Nightly) => {
                tr!(
                    "The latest changes, less tested. After going back to Release, newer packages stay \
                 until a release catches up."
                )
            }
            None => tr!("TessOS packages come from a server of your own."),
        };
        settings_section(
            &tr!("TessOS version"),
            "",
            vec![settings_row(&tr!("Channel"), &hint, control)],
        )
    }

    fn config_section(&mut self, work: &Work) -> Element {
        let mut on = self.migrates;
        let switch = switch_toggle(&tr!("Automatic"), &mut on);
        if switch.changed() {
            self.migrates = on;
            if let Some(home) = &work.home {
                let mut problems = Vec::new();
                match migrate::set_automatic(home, on) {
                    Ok(()) => problems = migrate::run(home).problems,
                    Err(e) => problems.push(e.to_string()),
                }
                if !problems.is_empty() {
                    self.status = Some((false, problems.join(" ")));
                }
            }
        }
        let hint = tr!(
            "Updates old settings in your config files, and keeps a copy of each file it changes. \
             Turn it off if you edit them yourself."
        );
        settings_section(
            &tr!("Config files"),
            "",
            vec![settings_row(&tr!("Keep them up to date"), &hint, switch)],
        )
    }

    fn start_update(&mut self, work: &Work, admin: &mut Admin, include_aur: bool) {
        self.status = None;
        let (events, receive) = channel();
        self.events = Some(receive);
        let waker = work.waker.clone();
        let report = move |event| {
            // The update goes on when the page is gone.
            drop(events.send(event));
            waker.wake();
        };
        if work.simulated() {
            self.applying = Some(work.spawn(move || {
                let pace = Duration::from_millis(if cfg!(test) { 1 } else { 400 });
                progress::simulate(&report, include_aur, pace);
                Ok(tr!("Simulated updates applied."))
            }));
            return;
        }
        let what = if include_aur {
            tr!("Update all system, TessOS and AUR packages.")
        } else {
            tr!("Update official and TessOS packages.")
        };
        self.applying = Some(admin.ask(what, move |sudo| {
            let aur = include_aur.then(|| sudo.password());
            progress::update(&report, aur, |program, args, on_line| {
                sudo.follow(program, args, on_line)
            })
        }));
    }
}
