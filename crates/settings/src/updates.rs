//! The Updates settings page, sharing package update logic and UI with `tess-store`.

use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use g1::ui::{Element, column, row, spacer};
use g1::uic::{Size, Tone, Variant, badge, btn, muted, segmented, settings_row, settings_section};
use tess_store::pacman::{self, PkgSource, UpdateReport};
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
        if let Some(outcome) = self.applying.poll() {
            match outcome {
                Ok(msg) => {
                    if work.simulated() {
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
        page.child(self.channel_section(admin, checking || busy))
            .child(render_update_report(
                &self.report,
                checking,
                (busy && self.switching.is_none()).then_some("Installing package updates..."),
            ))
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
        if work.simulated() {
            if include_aur {
                self.report.updates.clear();
            } else {
                self.report.updates.retain(|u| u.source == PkgSource::Aur);
            }
            self.status = Some((true, "Simulated updates applied.".into()));
            return;
        }
        let what = if include_aur {
            "Update all system, TessOS and AUR packages."
        } else {
            "Update official and TessOS packages."
        };
        self.applying = Some(admin.ask(what, move |sudo| {
            sudo.run("/usr/bin/pacman", &["-Syu", "--noconfirm"])?;
            if include_aur {
                pacman::run_aur_updates()?;
                return Ok("System and AUR packages updated.".into());
            }
            Ok("System packages updated.".into())
        }));
    }
}
