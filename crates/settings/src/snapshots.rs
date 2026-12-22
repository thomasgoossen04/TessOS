//! The Snapshots settings page, which shares its list with `tess-store`.

use std::sync::mpsc::{Receiver, TryRecvError};

use g1::ui::{Element, column};
use g1::uic::{Tone, banner};
use tess_store::snapshots::{self, Action, Listing};
use tess_store::snapshots_ui::SnapshotsView;

use crate::admin::{Admin, Outcome};
use crate::work::{Job, Work};

#[derive(Default)]
pub(crate) struct SnapshotsPage {
    view: SnapshotsView,
    listing: Option<Result<Listing, String>>,
    reading: Option<Receiver<Result<Listing, String>>>,
    applying: Option<(Action, Receiver<Outcome>)>,
    failed: Option<String>,
}

impl SnapshotsPage {
    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.listing
                .get_or_insert_with(|| Ok(snapshots::simulated()));
        } else {
            self.reading = Some(work.spawn(snapshots::read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(listing) = self.reading.poll() {
            self.listing = Some(listing);
        }
        let Some((action, answer)) = &self.applying else {
            return;
        };
        match answer.try_recv() {
            Ok(outcome) => {
                self.failed = outcome.err();
                if let (true, Some(Ok(listing))) = (work.simulated(), &mut self.listing) {
                    action.simulate(listing);
                }
                self.applying = None;
                self.refresh(work);
            }
            // The dialog was cancelled.
            Err(TryRecvError::Disconnected) => self.applying = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    pub(crate) fn render(&mut self, work: &Work, admin: &mut Admin) -> Element {
        let busy = self
            .applying
            .as_ref()
            .filter(|_| !admin.asking())
            .map(|(action, _)| action.busy_label());
        let (list, asked) = self
            .view
            .render(self.listing.as_ref(), busy, work.simulated());
        if let Some(action) = asked {
            self.failed = None;
            let (job, done) = (action.command(), action.done());
            let answer = admin.ask(action.description(), move |sudo| {
                let args: Vec<&str> = job.1.iter().map(String::as_str).collect();
                sudo.run(job.0, &args)?;
                Ok(done.into())
            });
            self.applying = Some((action, answer));
        }
        let mut page = column().gap(12.0);
        if let Some(failed) = &self.failed {
            page = page.child(banner(failed, Tone::Danger, None));
        }
        page.child(list)
    }
}
