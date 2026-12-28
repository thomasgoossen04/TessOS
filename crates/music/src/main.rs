//! `tess-music`, the program of the music plugin: the widget, the notifications, the text of the
//! lock screen, and commands for the current player.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod notify;
mod widget;

use std::path::Path;
use std::process::ExitCode;
use tess_music::{Command, Config, Player, players};

const USAGE: &str = "usage: tess-music [play-pause | play | pause | stop | next | previous | status | \
     watch | lock <song|previous|play|next> | widget <on|off> | --simulate]";

/// The most of a title that fits the lock screen.
const TITLE: usize = 60;

/// `text` as Pango markup, which Hyprlock takes it for.
fn escape(text: &str) -> String {
    let short: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(TITLE)
        .collect();
    let more = if text.chars().count() > TITLE {
        "…"
    } else {
        ""
    };
    let short = short
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("{}{more}", short.trim_end())
}

/// A text of the lock screen, empty without a player. The symbols are ones DejaVu Sans has.
fn lock_text(part: &str, player: Option<&Player>) -> Option<String> {
    let Some(player) = player else {
        return Some(String::new());
    };
    let there = |there: bool, symbol: &str| if there { symbol } else { "" }.to_owned();
    Some(match part {
        "song" if player.track.byline().is_empty() => escape(&player.track.title),
        "song" => format!(
            "{}  ·  {}",
            escape(&player.track.title),
            escape(player.track.byline())
        ),
        "previous" => there(player.can_previous, "◀◀"),
        "play" => there(true, if player.playing() { "▮▮" } else { "▶" }),
        "next" => there(player.can_next, "▶▶"),
        _ => return None,
    })
}

/// `shell.conf` with the widget on or off, keeping its place and every other line.
fn set_widget(text: &str, on: bool) -> String {
    let value = format!("enabled = {on}");
    let mut out: Vec<String> = Vec::new();
    let (mut inside, mut found) = (false, false);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[music]";
            out.push(line.into());
            if inside && !found {
                found = true;
                out.push(value.clone());
            }
            continue;
        }
        let old = trimmed.split_once('=').map(|(key, _)| key.trim()) == Some("enabled");
        if !(inside && old) {
            out.push(line.into());
        }
    }
    if !found && on {
        while out.last().is_some_and(|line| line.trim().is_empty()) {
            out.pop();
        }
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(format!(
            "[music]\nmonitor = any\nanchor = bottom-left\nmargin = 48 48\n{value}"
        ));
    }
    let mut text = out.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

fn widget(on: bool) -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let path = Path::new(&home).join(".config/tessos/shell.conf");
    let old = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("can't read {}: {e}", path.display()));
        }
        text => text.unwrap_or_default(),
    };
    let new = set_widget(&old, on);
    if new == old {
        return Ok(());
    }
    let write = || {
        std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
        g1::fs::write_atomic(&path, new.as_bytes()).map_err(std::io::Error::other)
    };
    write().map_err(|e| format!("can't write {}: {e}", path.display()))
}

fn show(simulate: bool) -> Result<(), String> {
    let mut size = widget::SIZE;
    if let Some(own) = tess_shell::option("size") {
        let numbers: Vec<u32> = own
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if let [width, height] = numbers[..]
            && width >= 240
            && height >= 100
        {
            size = (width, height);
        }
    }
    tess_shell::run_with(
        &mut widget::Widget::new(simulate),
        "tess-music",
        size,
        |window| {
            window.transparent = true;
        },
    )
}

fn current() -> Result<Player, String> {
    let players = players::read(&Config::load())?;
    players
        .into_iter()
        .next()
        .ok_or("Nothing is playing.".into())
}

fn status() -> Result<(), String> {
    for player in players::read(&Config::load())? {
        println!(
            "{} ({:?}): {} - {}",
            player.name, player.status, player.track.title, player.track.artist
        );
    }
    Ok(())
}

fn lock(part: &str) -> Result<(), String> {
    let config = Config::load();
    let player = if config.lock {
        players::read(&config)?.into_iter().next()
    } else {
        None
    };
    println!("{}", lock_text(part, player.as_ref()).ok_or(USAGE)?);
    Ok(())
}

fn main() -> ExitCode {
    tess_ui::i18n::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => show(false),
        ["--simulate"] => show(true),
        ["watch"] => notify::watch(),
        ["status"] => status(),
        ["lock", part] => lock(part),
        ["widget", "on"] => widget(true),
        ["widget", "off"] => widget(false),
        [name] => match Command::parse(name) {
            Some(command) => current().and_then(|player| players::send(&player, command)),
            None => Err(USAGE.into()),
        },
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-music: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_text_on_the_lock_screen() {
        let mut player = Player::sample().remove(0);
        player.track.title = "<b>A & B</b>\n".into();
        assert_eq!(
            lock_text("song", Some(&player)).as_deref(),
            Some("&lt;b&gt;A &amp; B&lt;/b&gt;  ·  Artist")
        );
        assert!(escape(&"x".repeat(80)).ends_with("x…"));
        assert_eq!(lock_text("play", Some(&player)).as_deref(), Some("▮▮"));
        assert_eq!(lock_text("next", None).as_deref(), Some(""));
        assert_eq!(lock_text("nonsense", Some(&player)), None);
    }

    #[test]
    fn the_widget_keeps_its_place() {
        assert_eq!(set_widget("[bar]\n", false), "[bar]\n");
        let on = set_widget("# mine\n[bar]\nmargin = 0 0\n", true);
        assert!(on.starts_with("# mine\n[bar]\nmargin = 0 0\n\n[music]\n"));
        assert!(on.ends_with("enabled = true\n"));
        let moved = "[music]\nanchor = top\nenabled = true\n\n[bar]\nenabled = true\n";
        let off = set_widget(moved, false);
        assert_eq!(
            off,
            "[music]\nenabled = false\nanchor = top\n\n[bar]\nenabled = true\n"
        );
        assert_eq!(set_widget(&off, false), off);
    }
}
