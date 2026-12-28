//! `tess-clock`, the time and date on the wallpaper. `tess-shell` places it; its settings `time`
//! and `date` are formats of `date`, `style` is `card` or `plain`, and `size` its width and
//! height.

#![allow(clippy::print_stderr)]

use g1::ui::{Align, Cx, Element, Justify, Shadows, View, column, div, label};
use g1::uic::{card, ornate};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use tess_ui::Appearance;

const SIZE: (u32, u32) = (340, 150);

/// How the clock sits on the wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// On a card of the theme's material.
    Card,
    /// Text alone on the wallpaper.
    Plain,
}

impl Style {
    fn parse(value: &str) -> Option<Style> {
        match value.trim() {
            "card" => Some(Style::Card),
            "plain" => Some(Style::Plain),
            _ => None,
        }
    }
}

struct Clock {
    look: Appearance,
    theme_watch: tess_shell::ThemeWatch,
    style: Style,
    /// The formats of the two lines.
    formats: (String, String),
    lines: (String, String),
    /// When the text shown changes.
    next: Instant,
}

/// The two lines and the seconds of the minute, from the output of `date`.
fn read(output: &str) -> Option<(String, String, u64)> {
    let mut lines = output.lines();
    let (time, date) = (lines.next()?, lines.next()?);
    let seconds = lines.next()?.parse().ok()?;
    Some((time.into(), date.into(), seconds))
}

/// Whether a `date` format shows seconds, so the clock changes every second.
fn shows_seconds(format: &str) -> bool {
    ["%S", "%T", "%r", "%X", "%c", "%s"]
        .iter()
        .any(|code| format.contains(code))
}

/// Parses `width height`.
fn parse_size(value: &str) -> Option<(u32, u32)> {
    let mut parts = value.split_whitespace().map(str::parse::<u32>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(w)), Some(Ok(h)), None) if w >= 80 && h >= 40 => Some((w, h)),
        _ => None,
    }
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
        let wait = if shows_seconds(time) || shows_seconds(date) {
            1
        } else {
            60_u64.saturating_sub(seconds).max(1)
        };
        self.next = Instant::now() + Duration::from_secs(wait);
    }
}

impl View for Clock {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.theme_watch.refresh(cx, &mut self.look);
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        if Instant::now() >= self.next {
            self.tick();
        }
        cx.request_redraw_after(self.next.saturating_duration_since(Instant::now()));
        let colors = theme.colors();
        // The time fills the clock's height, whatever its size.
        let height = cx.viewport().height;
        let time_size = (height * 0.42).clamp(24.0, 160.0);
        let date_size = (time_size * 0.27).clamp(12.0, 32.0);
        let lines = column()
            .full_size()
            .align(Align::Center)
            .justify(Justify::Center)
            .gap(time_size * 0.06)
            .child(
                label(self.lines.0.clone())
                    .text_size(time_size)
                    .medium()
                    .text_color(colors.text)
                    .nowrap(),
            )
            .child(
                label(self.lines.1.clone())
                    .text_size(date_size)
                    .text_color(colors.muted)
                    .nowrap(),
            );
        ornate(|| match self.style {
            Style::Card => card()
                .full_size()
                .background(self.look.surface_fill())
                .shadows(Shadows::default())
                .child(lines),
            Style::Plain => div().full_size().child(lines),
        })
    }
}

fn main() -> ExitCode {
    tess_ui::i18n::init();
    let mut clock = Clock {
        look: Appearance::default(),
        theme_watch: Default::default(),
        style: tess_shell::option("style")
            .and_then(|s| Style::parse(&s))
            .unwrap_or(Style::Card),
        formats: (
            tess_shell::option("time").unwrap_or_else(|| "%H:%M".into()),
            tess_shell::option("date").unwrap_or_else(|| "%A %-d %B".into()),
        ),
        lines: Default::default(),
        next: Instant::now(),
    };
    let size = tess_shell::option("size")
        .and_then(|s| parse_size(&s))
        .unwrap_or(SIZE);
    // Transparent, so the wallpaper shows around the card's corners and behind plain text.
    match tess_shell::run_with(&mut clock, "tess-clock", size, |window| {
        window.transparent = true;
    }) {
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

    #[test]
    fn settings_parse() {
        assert_eq!(Style::parse("plain"), Some(Style::Plain));
        assert_eq!(Style::parse("glass"), None);
        assert_eq!(parse_size("400 160"), Some((400, 160)));
        assert_eq!(parse_size("10 10"), None);
        assert!(shows_seconds("%H:%M:%S"));
        assert!(!shows_seconds("%H:%M"));
    }

    #[test]
    fn both_styles_render() {
        use g1::ui::{Size, Theme, Ui};
        for style in [Style::Card, Style::Plain] {
            let mut clock = Clock {
                look: Appearance::default(),
                theme_watch: Default::default(),
                style,
                formats: ("%H:%M".into(), "%A".into()),
                lines: ("09:05".into(), "Monday".into()),
                next: Instant::now() + Duration::from_secs(60),
            };
            let mut ui = Ui::new(Theme::default());
            ui.frame(&mut clock, Size::new(340.0, 150.0), 1.0, 0.0);
            assert!(!ui.close_requested());
        }
    }
}
