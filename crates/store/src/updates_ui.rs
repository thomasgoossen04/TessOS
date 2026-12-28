//! Shared UI building blocks for displaying system, TessOS and AUR updates.
//!
//! Used by both `tess-store` (Updates page) and `tess-settings` (System -> Updates).

use g1::ui::{Color, Element, Justify, column, div, label, row, spacer};
use g1::uic::{Tone, badge, current_theme, empty_state, muted, panel_frame, tr, trn};

use crate::pacman::{PkgSource, UpdateReport};

/// Maps a package source to a consistent semantic tone.
pub fn source_tone(source: PkgSource) -> Tone {
    match source {
        PkgSource::TessOs => Tone::Accent,
        PkgSource::Official => Tone::Success,
        PkgSource::Aur => Tone::Warning,
    }
}

/// Renders the shared summary strip and list of pending updates.
pub fn render_update_report(report: &UpdateReport, checking: bool, busy: Option<&str>) -> Element {
    let updates = render_updates(report, checking, busy);
    if report.forks.is_empty() {
        return updates;
    }
    column()
        .gap(14.0)
        .child(updates)
        .child(render_forks(&report.forks))
}

/// The apps that updates leave alone.
fn render_forks(forks: &[(String, String)]) -> Element {
    let t = current_theme();
    let mut card = column()
        .full_width()
        .padding(14.0)
        .gap(8.0)
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(t.style.border_width.max(1.0), t.panel_border())
        .rounded(t.style.panel_radius)
        .child(
            label(tr!("Forked apps"))
                .text_size(13.5)
                .text_color(t.palette.text)
                .medium(),
        )
        .child(muted(&tr!(
            "Built from your copy of the source, so an update here keeps your build. Run `tess update` in a terminal to move your changes to the newest release."
        )));
    for (name, version) in forks {
        card = card.child(
            row()
                .gap(10.0)
                .align_center()
                .child(
                    label(name.clone())
                        .grow(1.0)
                        .text_size(12.5)
                        .text_color(t.palette.text),
                )
                .child(muted(version))
                .child(badge(&tr!("Forked"), Tone::Accent)),
        );
    }
    panel_frame(card)
}

fn render_updates(report: &UpdateReport, checking: bool, busy: Option<&str>) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);

    if checking && report.updates.is_empty() {
        return empty_state(
            &tr!("Checking for updates"),
            &tr!("Querying Arch repositories, TessOS packages and the AUR."),
            None,
        );
    }

    if report.updates.is_empty() {
        return match &report.note {
            Some(note) => empty_state(&tr!("Could not check for updates"), note, None),
            None => empty_state(
                &tr!("System is up to date"),
                &tr!("All TessOS, Arch and AUR packages are up to date."),
                None,
            ),
        };
    }

    let summary = row()
        .gap(12.0)
        .full_width()
        .child(stat_tile(
            &tr!("Total updates"),
            &report.count().to_string(),
            Tone::Accent,
        ))
        .child(stat_tile(
            "TessOS",
            &report.tess_count().to_string(),
            Tone::Accent,
        ))
        .child(stat_tile(
            &tr!("Official repos"),
            &report.official_count().to_string(),
            Tone::Success,
        ))
        .child(stat_tile(
            "AUR",
            &report.aur_count().to_string(),
            Tone::Warning,
        ));

    let header = row()
        .height(t.dense(32.0))
        .padding_xy(12.0, 0.0)
        .gap(10.0)
        .align_center()
        .background(p.field.with_alpha(0.65))
        .child(
            label(tr!("Package"))
                .grow(1.0)
                .text_size(11.5)
                .text_color(p.muted)
                .medium(),
        )
        .child(
            label(tr!("Source"))
                .width(84.0)
                .shrink(0.0)
                .text_size(11.5)
                .text_color(p.muted)
                .medium(),
        )
        .child(
            label(tr!("Installed"))
                .width(128.0)
                .shrink(0.0)
                .text_size(11.5)
                .text_color(p.muted)
                .medium(),
        )
        .child(
            label(tr!("Available"))
                .width(128.0)
                .shrink(0.0)
                .text_size(11.5)
                .text_color(p.muted)
                .medium(),
        );

    let mut rows = column();
    for (idx, upd) in report.updates.iter().take(120).enumerate() {
        let bg = if idx % 2 == 1 {
            p.field.with_alpha(0.32)
        } else {
            Color::TRANSPARENT
        };
        let r = row()
            .height(t.dense(34.0))
            .padding_xy(12.0, 0.0)
            .gap(10.0)
            .align_center()
            .shrink(0.0)
            .background(bg)
            .child(
                label(&upd.name)
                    .grow(1.0)
                    .text_size(12.5)
                    .text_color(p.text)
                    .medium()
                    .truncate(),
            )
            .child(row().width(84.0).shrink(0.0).child(badge(
                &upd.source.translated_label(),
                source_tone(upd.source),
            )))
            .child(
                label(&upd.current)
                    .width(128.0)
                    .shrink(0.0)
                    .text_size(12.0)
                    .text_color(p.muted)
                    .truncate(),
            )
            .child(
                label(&upd.available)
                    .width(128.0)
                    .shrink(0.0)
                    .text_size(12.0)
                    .text_color(p.text)
                    .medium()
                    .truncate(),
            );
        rows = rows.child(
            column()
                .shrink(0.0)
                .child(
                    div()
                        .full_width()
                        .height(bw)
                        .background(p.line.with_alpha(0.5)),
                )
                .child(r),
        );
    }

    if report.updates.len() > 120 {
        rows = rows.child(
            row()
                .padding(10.0)
                .justify(Justify::Center)
                .child(muted(&trn!(
                    (report.updates.len() - 120) as u64,
                    "And {n} more package...",
                    "And {n} more packages..."
                ))),
        );
    }

    let table = panel_frame(
        column()
            .full_width()
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .border(bw, t.panel_border())
            .rounded(t.style.panel_radius)
            .clip()
            .child(header)
            .child(div().full_width().height(bw).background(p.line))
            .child(rows),
    );

    let mut out = column().gap(14.0).child(summary);
    if let Some(msg) = busy {
        out = out.child(
            row()
                .gap(8.0)
                .align_center()
                .child(badge(&tr!("Working"), Tone::Accent))
                .child(muted(msg))
                .child(spacer()),
        );
    }
    if let Some(note) = &report.note {
        out = out.child(muted(note));
    }
    out.child(table)
}

fn stat_tile(title: &str, value: &str, tone: Tone) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    panel_frame(
        column()
            .grow(1.0)
            .padding_xy(14.0, 10.0)
            .gap(4.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .border(bw, t.panel_border())
            .rounded(t.style.panel_radius)
            .child(label(title).text_size(11.5).text_color(p.muted))
            .child(
                row()
                    .align_center()
                    .justify(Justify::SpaceBetween)
                    .child(label(value).text_size(20.0).text_color(p.text).medium())
                    .child(badge(title, tone)),
            ),
    )
    .grow(1.0)
}
