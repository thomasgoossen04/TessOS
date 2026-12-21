//! The Updates settings page, sharing package update logic and UI with `tess-store`.

use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use g1::ui::{Element, column, row, spacer};
use g1::uic::{Size, Tone, Variant, badge, btn, muted};
use tess_store::pacman::{self, PkgSource, UpdateReport};
use tess_store::updates_ui::render_update_report;

use crate::admin::{Admin, Outcome};
use crate::work::{Job, Work};

pub(crate) struct UpdatesPage {
    report: UpdateReport,
    checking: Option<Receiver<UpdateReport>>,
    applying: Option<Receiver<Outcome>>,
    status: Option<(bool, String)>,
}

impl UpdatesPage {
    pub(crate) fn new() -> UpdatesPage {
        UpdatesPage {
            report: UpdateReport::default(),
            checking: None,
            applying: None,
            status: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if self.checking.is_some() {
            return;
        }
        let simulated = work.simulated();
        self.checking = Some(work.spawn(move || {
            if simulated {
                pacman::simulated_updates()
            } else {
                pacman::check_updates()
            }
        }));
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(report) = self.checking.poll() {
            self.report = report;
        }
        if let Some(outcome) = self.applying.poll() {
            match outcome {
                Ok(msg) => {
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
                        if *ok { "Updated" } else { "Failed" },
                        if *ok { Tone::Success } else { Tone::Danger },
                    ))
                    .child(muted(msg)),
            );
        }
        page.child(render_update_report(
            &self.report,
            checking,
            busy.then_some("Installing package updates..."),
        ))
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
