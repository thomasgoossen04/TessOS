//! The snapshots page, shared by `tess-store` and `tess-settings`.

use g1::ui::{Element, ElementId, column, label, row};
use g1::uic::{
    Size, Tone, UiIcon, Variant, badge, banner, btn, current_theme, empty_state, muted,
    panel_frame, tr, trn, ui_icon_muted,
};

use crate::snapshots::{Action, Change, Listing, Snapshot, State, restart};

/// The most packages a list shows.
const PACKAGES: usize = 40;

#[derive(Default)]
pub struct SnapshotsView {
    /// The snapshot whose changes are shown.
    open: Option<u32>,
    problem: Option<String>,
}

impl SnapshotsView {
    /// The page, and what the owner asked for. The caller asks for the password and runs it.
    /// `listing` is none until it is read.
    pub fn render(
        &mut self,
        listing: Option<&Result<Listing, String>>,
        busy: Option<&str>,
        simulate: bool,
    ) -> (Element, Option<Action>) {
        let listing = match listing {
            None => {
                let text = tr!("Comparing the packages of each snapshot.");
                return (
                    empty_state(&tr!("Reading the snapshots"), &text, None),
                    None,
                );
            }
            Some(Err(error)) => {
                return (
                    empty_state(&tr!("Could not read the snapshots"), error, None),
                    None,
                );
            }
            Some(Ok(listing)) => listing,
        };
        let mut asked = None;
        let mut page = column().gap(12.0);
        // A system that waits for its restart can't be rolled back again.
        let ready = busy.is_none() && listing.state != State::Restart;
        match listing.state {
            State::Normal => {}
            State::Restart => {
                let now = btn(&tr!("Restart now"), Variant::Primary, Size::Sm)
                    .id(ElementId::new("snapshot-restart"));
                if now.clicked() && !simulate {
                    self.problem = restart().err();
                }
                page = page.child(banner(
                    &tr!(
                        "Rolled back. Restart now: what you change in the system before that is lost."
                    ),
                    Tone::Warning,
                    Some(now),
                ));
            }
            State::Booted(number) => {
                page = page.child(banner(
                    &tr!(
                        "You started from snapshot {number}. Changes to the system are gone after a restart. Roll back to it to stay on it.",
                        number = number
                    ),
                    Tone::Accent,
                    None,
                ));
            }
        }
        if let Some(problem) = &self.problem {
            page = page.child(banner(problem, Tone::Danger, None));
        }
        if let Some(busy) = busy {
            page = page.child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(badge(&tr!("Working"), Tone::Accent))
                    .child(muted(busy)),
            );
        }
        if listing.state == State::Normal {
            let create = btn(&tr!("Take a snapshot"), Variant::Outline, Size::Sm)
                .id(ElementId::new("snapshot-create"))
                .disabled(!ready);
            if create.clicked() {
                asked = Some(Action::Create);
            }
            page = page.child(row().child(create));
        }
        if listing.snapshots.is_empty() {
            let text = tr!("One is taken each time packages change.");
            page = page.child(empty_state(&tr!("No snapshots"), &text, None));
        }
        for snapshot in &listing.snapshots {
            let running = listing.state == State::Booted(snapshot.number);
            let (card, back) = self.card(snapshot, running, ready);
            page = page.child(card);
            if back {
                asked = Some(Action::RollBack {
                    number: snapshot.number,
                    warning: snapshot.warning(),
                });
            }
        }
        (page, asked)
    }

    /// One snapshot, and whether to go back to it.
    fn card(&mut self, snapshot: &Snapshot, running: bool, ready: bool) -> (Element, bool) {
        let t = current_theme();
        let id = |part: &str| ElementId::new(&format!("snapshot-{part}-{}", snapshot.number));
        let open = self.open == Some(snapshot.number);
        let details_label = if open {
            tr!("Hide")
        } else {
            tr!("What changed")
        };
        let details = btn(&details_label, Variant::Ghost, Size::Sm).id(id("details"));
        if details.clicked() {
            self.open = (!open).then_some(snapshot.number);
        }
        let back = btn(&tr!("Roll back"), Variant::Outline, Size::Sm)
            .id(id("back"))
            .disabled(!ready);
        let clicked = back.clicked();
        let mut head = row()
            .gap(10.0)
            .align_center()
            .child(ui_icon_muted(UiIcon::History, 20.0))
            .child(
                column()
                    .gap(2.0)
                    .grow(1.0)
                    .child(
                        label(snapshot.title())
                            .text_size(13.5)
                            .text_color(t.palette.text)
                            .medium()
                            .truncate(),
                    )
                    .child(
                        label(tr!(
                            "{date} · number {number}",
                            date = snapshot.date,
                            number = snapshot.number
                        ))
                        .text_size(11.5)
                        .text_color(t.palette.muted),
                    ),
            );
        if running {
            head = head.child(badge(&tr!("Running"), Tone::Accent));
        }
        let mut body = column()
            .full_width()
            .padding(14.0)
            .gap(10.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .border(t.style.border_width.max(1.0), t.panel_border())
            .rounded(t.style.panel_radius)
            .child(head.child(details.shrink(0.0)).child(back.shrink(0.0)));
        if open {
            if !snapshot.then.is_empty() {
                body = body.child(list(
                    tr!("Changed after it ({count})", count = snapshot.then.len()),
                    &snapshot.then,
                ));
            }
            body = body.child(list(
                tr!(
                    "Rolling back would change ({count})",
                    count = snapshot.back.len()
                ),
                &snapshot.back,
            ));
        }
        (panel_frame(body), clicked)
    }
}

fn list(title: String, changes: &[Change]) -> Element {
    let p = &current_theme().palette;
    let mut rows = column()
        .gap(4.0)
        .child(label(title).text_size(12.0).text_color(p.muted).medium());
    if changes.is_empty() {
        rows = rows.child(muted(&tr!("No packages.")));
    }
    for change in changes.iter().take(PACKAGES) {
        let what = match (change.from.as_str(), change.to.as_str()) {
            ("", to) => tr!("installed, {version}", version = to),
            (_, "") => tr!("removed"),
            (from, to) => format!("{from} → {to}"),
        };
        rows = rows.child(
            row()
                .gap(10.0)
                .child(
                    label(change.name.clone())
                        .grow(1.0)
                        .text_size(12.0)
                        .text_color(p.text)
                        .truncate(),
                )
                .child(
                    label(what)
                        .shrink(0.0)
                        .text_size(12.0)
                        .text_color(p.muted)
                        .truncate(),
                ),
        );
    }
    if changes.len() > PACKAGES {
        rows = rows.child(muted(&trn!(
            (changes.len() - PACKAGES) as u64,
            "And {n} more.",
            "And {n} more."
        )));
    }
    rows
}
