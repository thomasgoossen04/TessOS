//! The snapshots page, shared by `tess-store` and `tess-settings`.

use g1::ui::{Element, ElementId, column, label, row};
use g1::uic::{
    Size, Tone, UiIcon, Variant, badge, banner, btn, current_theme, empty_state, muted,
    panel_frame, ui_icon_muted,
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
                let text = "Comparing the packages of each snapshot.";
                return (empty_state("Reading the snapshots", text, None), None);
            }
            Some(Err(error)) => {
                return (
                    empty_state("Could not read the snapshots", error, None),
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
                let now = btn("Restart now", Variant::Primary, Size::Sm)
                    .id(ElementId::new("snapshot-restart"));
                if now.clicked() && !simulate {
                    self.problem = restart().err();
                }
                page = page.child(banner(
                    "Rolled back. Restart now: what you change in the system before that is lost.",
                    Tone::Warning,
                    Some(now),
                ));
            }
            State::Booted(number) => {
                page = page.child(banner(
                    &format!(
                        "You started from snapshot {number}. Changes to the system are gone after \
                         a restart. Roll back to it to stay on it."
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
                    .child(badge("Working", Tone::Accent))
                    .child(muted(busy)),
            );
        }
        if listing.state == State::Normal {
            let create = btn("Take a snapshot", Variant::Outline, Size::Sm)
                .id(ElementId::new("snapshot-create"));
            if create.clicked() && ready {
                asked = Some(Action::Create);
            }
            page = page.child(row().child(create));
        }
        if listing.snapshots.is_empty() {
            let text = "One is taken each time packages change.";
            page = page.child(empty_state("No snapshots", text, None));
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
        let details = btn(
            if open { "Hide" } else { "What changed" },
            Variant::Ghost,
            Size::Sm,
        )
        .id(id("details"));
        if details.clicked() {
            self.open = (!open).then_some(snapshot.number);
        }
        let back = btn("Roll back", Variant::Outline, Size::Sm).id(id("back"));
        let clicked = back.clicked() && ready;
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
                        label(format!("{} · number {}", snapshot.date, snapshot.number))
                            .text_size(11.5)
                            .text_color(t.palette.muted),
                    ),
            );
        if running {
            head = head.child(badge("Running", Tone::Accent));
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
                body = body.child(list("Changed after it", &snapshot.then));
            }
            body = body.child(list("Rolling back would change", &snapshot.back));
        }
        (panel_frame(body), clicked)
    }
}

fn list(title: &str, changes: &[Change]) -> Element {
    let p = &current_theme().palette;
    let mut rows = column().gap(4.0).child(
        label(format!("{title} ({})", changes.len()))
            .text_size(12.0)
            .text_color(p.muted)
            .medium(),
    );
    if changes.is_empty() {
        rows = rows.child(muted("No packages."));
    }
    for change in changes.iter().take(PACKAGES) {
        let what = match (change.from.as_str(), change.to.as_str()) {
            ("", to) => format!("installed, {to}"),
            (_, "") => "removed".into(),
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
        rows = rows.child(muted(&format!("And {} more.", changes.len() - PACKAGES)));
    }
    rows
}
