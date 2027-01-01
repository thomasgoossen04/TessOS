//! What the window shows while an AI works.

use crate::{
    Action, Place, Writer,
    agents::PROVIDERS,
    button,
    progress::{Doing, Now, Part},
};
use g1::ui::{Cx, Element, Length, column, div, label, row, scroll_y};
use g1::uic::{Motion, Tone, current_theme, markdown, muted, skeleton, tone_border, tone_surface};
use std::time::Duration;

/// How much of the newest text fits in the bar.
const TAIL: usize = 90;

fn part(now: &Now) -> String {
    let who = PROVIDERS[now.provider];
    let part = match now.part {
        Part::Brief => "is preparing the scene",
        Part::Chapter => "is writing the chapter",
        Part::Page => "is writing the page",
        Part::Review => "is reviewing the page",
        Part::Check => "is checking the chapter for mistakes",
    };
    match now.step {
        (step, steps) if steps > 1 => format!("Step {step} of {steps}: {who} {part}"),
        _ => format!("{who} {part}"),
    }
}

fn doing(now: &Now) -> String {
    match &now.doing {
        Doing::Waiting => "Waiting for the first words".into(),
        Doing::Thinking => "Thinking".into(),
        Doing::Reading(page) if page.is_empty() => "Looking through your series".into(),
        Doing::Reading(page) => format!("Reading “{page}”"),
        Doing::Writing => match now.text.split_whitespace().count() {
            1 => "1 word".into(),
            words => format!("{words} words"),
        },
    }
}

/// The end of `text` on one line.
fn tail(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().rev().nth(TAIL) {
        Some((at, _)) => {
            let cut = &words[at..];
            format!("…{}", cut.split_once(' ').map_or(cut, |(_, rest)| rest))
        }
        None => words,
    }
}

/// Lines where text will come.
fn lines(count: usize) -> Element {
    let mut lines = column().gap(12.);
    for i in 0..count {
        let width = [0., 0., 260.][i % 3];
        lines = lines.child(skeleton(width, 12., 4.));
    }
    lines
}

/// A strip that moves for as long as it takes.
fn strip(cx: &mut Cx) -> Element {
    let theme = current_theme();
    let (start, end) = if theme.motion == Motion::Off {
        (0., 1.)
    } else {
        cx.request_redraw_after(Duration::from_millis(33));
        let head = (cx.time() * 0.5).fract() as f32 * 1.3;
        ((head - 0.3).max(0.), head.min(1.))
    };
    row()
        .full_width()
        .height(3.)
        .rounded(1.5)
        .clip()
        .background(theme.palette.line)
        .child(div().width(Length::Fraction(start)).shrink(0.))
        .child(
            div()
                .width(Length::Fraction(end - start))
                .shrink(0.)
                .full_height()
                .rounded(1.5)
                .background(theme.palette.accent),
        )
}

impl Writer {
    /// The height that the bar at the bottom takes from a page.
    pub(crate) fn notice_height(&self) -> f32 {
        if self.job.is_some() {
            88.
        } else if self.drawing().is_some() || !self.status.is_empty() {
            66.
        } else {
            0.
        }
    }

    /// Whether the open page shows the text as the AI writes it.
    pub(crate) fn live(&self) -> bool {
        self.job.is_some() && matches!(self.action, Action::Draft)
    }

    /// The bar at the bottom while an AI works.
    pub(crate) fn working(&mut self, cx: &mut Cx) -> Element {
        let theme = current_theme();
        let now = self.progress.now();
        let stop = button("Stop").id("stop-ai");
        if stop.clicked() {
            self.cancel.cancel();
        }
        cx.request_redraw_after(Duration::from_secs(1));
        let time = self.started.map_or(0, |at| at.elapsed().as_secs());
        let mut about = format!("{}:{:02} · {}", time / 60, time % 60, doing(&now));
        // The page and the feedback show the text themselves.
        let shown = self.place == Place::Page
            && self.reading.is_none()
            && !matches!(self.action, Action::Chapter | Action::Check);
        let newest = match now.doing {
            Doing::Thinking => tail(&now.thought),
            Doing::Writing if !shown => tail(&now.text),
            _ => String::new(),
        };
        if !newest.is_empty() {
            about = format!("{about} · {newest}");
        }
        let title = if self.cancel.is_cancelled() {
            "Stopping…".to_owned()
        } else {
            part(&now)
        };
        column()
            .id("working")
            .padding_xy(14., 9.)
            .gap(8.)
            .background(tone_surface(&theme, Tone::Accent))
            .border(
                theme.style.border_width.max(1.),
                tone_border(&theme, Tone::Accent),
            )
            .rounded(theme.style.radius)
            .child(
                row()
                    .gap(12.)
                    .align_center()
                    .child(
                        column()
                            .grow(1.)
                            .gap(2.)
                            .child(label(title).text_size(13.).medium().truncate())
                            .child(muted(&about).text_size(12.).truncate()),
                    )
                    .child(stop),
            )
            .child(strip(cx))
    }

    /// The page as the AI writes it. It stays at the newest line until the owner scrolls up.
    pub(crate) fn writing(&mut self, cx: &mut Cx, height: f32) -> Element {
        let now = self.progress.now();
        let page = scroll_y("live-text").height(height).padding(10.).gap(12.);
        if now.text.is_empty() {
            return if self.draft.text.trim().is_empty() {
                page.child(lines(6))
            } else {
                page.child(label(&self.draft.text).text_size(13.).opacity(0.5))
            };
        }
        let offset = cx.scroll_offset("live-text");
        if offset + 1. >= self.followed {
            self.followed = offset;
            cx.set_scroll_offset("live-text", 1_000_000.);
        }
        let page = if now.part == Part::Brief {
            page.child(muted("The plan for the scene. The chapter comes next.").text_size(12.))
        } else {
            page
        };
        page.child(label(&now.text).text_size(13.))
    }

    /// The feedback as it comes in.
    pub(crate) fn reviewing(&self) -> Element {
        let now = self.progress.now();
        if now.text.is_empty() {
            return lines(4);
        }
        markdown("feedback", &now.text.lines().collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_ends_with_the_newest_words() {
        assert_eq!(tail("It\n rained."), "It rained.");
        let long = "Één regen ".repeat(40);
        let end = tail(&long);
        assert!(end.starts_with('…') && end.ends_with("regen"));
        assert!(end.chars().count() <= TAIL + 1);
        let mut now = Now {
            step: (1, 2),
            provider: 3,
            ..Now::default()
        };
        now.part = Part::Brief;
        assert_eq!(
            part(&now),
            "Step 1 of 2: Claude Code is preparing the scene"
        );
        now.doing = Doing::Reading("ABC".into());
        assert_eq!(doing(&now), "Reading “ABC”");
    }
}
