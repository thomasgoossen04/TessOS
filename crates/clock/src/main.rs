//! `tess-clock`, the time and date on the wallpaper. `tess-shell` places it; its settings `time`
//! and `date` are formats of `date`.

#![allow(clippy::print_stderr)]

use g1::ui::{Align, Cx, Element, Justify, View, column, label};
use g1::uic::{apply_theme, card, ornate};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use tess_ui::Appearance;

const SIZE: (u32, u32) = (320, 140);

struct Clock {
    look: Appearance,
    /// The formats of the two lines.
    formats: (String, String),
    lines: (String, String),
    /// When the minute shown is over.
    next: Instant,
}

/// The two lines and the seconds of the minute, from the output of `date`.
fn read(output: &str) -> Option<(String, String, u64)> {
    let mut lines = output.lines();
    let (time, date) = (lines.next()?, lines.next()?);
    let seconds = lines.next()?.parse().ok()?;
    Some((time.into(), date.into(), seconds))
}

impl Clock {
    fn tick(&mut self) {
        let (time, date) = &self.formats;
        let now = Command::new("date")
            .arg(format!("+{time}%n{date}%n%S"))
            .output()
            .ok()
            .and_then(|out| read(&String::from_utf8_lossy(&out.stdout)));
        let seconds = match now {
            Some((time, date, seconds)) => {
                self.lines = (time, date);
                seconds
            }
            None => 0,
        };
        self.next = Instant::now() + Duration::from_secs(60_u64.saturating_sub(seconds).max(1));
    }
}

impl View for Clock {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = self.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
        if Instant::now() >= self.next {
            self.tick();
        }
        cx.request_redraw_after(self.next.saturating_duration_since(Instant::now()));
        ornate(|| {
            card().full_size().child(
                column()
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .gap(4.0)
                    .child(label(self.lines.0.clone()).text_size(56.0).medium())
                    .child(label(self.lines.1.clone()).text_size(16.0)),
            )
        })
    }
}

fn main() -> ExitCode {
    let mut clock = Clock {
        look: Appearance::load(),
        formats: (
            tess_shell::option("time").unwrap_or_else(|| "%H:%M".into()),
            tess_shell::option("date").unwrap_or_else(|| "%A %-d %B".into()),
        ),
        lines: Default::default(),
        next: Instant::now(),
    };
    match tess_shell::run(&mut clock, "tess-clock", SIZE) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-clock: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_of_date_gives_both_lines() {
        assert_eq!(
            read("09:05\nSaturday 19 December\n07\n"),
            Some(("09:05".into(), "Saturday 19 December".into(), 7))
        );
        assert_eq!(read("09:05\n"), None);
    }
}
