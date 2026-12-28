//! Media keys run in the short-lived command process, outside the notification service.

use g1::dbus::Value;
use g1::uic::tr;
use std::process::Command;
use std::time::Duration;
use tess_music::{Config, Player, Status, players};

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn volume(text: &str) -> Option<(i32, bool)> {
    let value = text
        .strip_prefix("Volume: ")?
        .split_whitespace()
        .next()?
        .parse::<f32>()
        .ok()?;
    Some(((value * 100.0).round() as i32, text.contains("[MUTED]")))
}

fn brightness(text: &str) -> Option<i32> {
    text.split(',').nth(3)?.strip_suffix('%')?.parse().ok()
}

fn playing(player: &Player) -> String {
    let status = match player.status {
        Status::Playing => tr!("Playing"),
        Status::Paused => tr!("Paused"),
        Status::Stopped => tr!("Stopped"),
    };
    if player.track.title.is_empty() {
        status
    } else {
        format!("{status} · {}", player.track.title)
    }
}

fn feedback(key: &str) -> Option<(&'static str, String, i32)> {
    match key {
        "volume-up" | "volume-down" | "mute" | "mic-mute" => {
            let mic = key == "mic-mute";
            let device = if mic {
                "@DEFAULT_AUDIO_SOURCE@"
            } else {
                "@DEFAULT_AUDIO_SINK@"
            };
            match key {
                "volume-up" => run("wpctl", &["set-volume", "-l", "1.0", device, "5%+"]),
                "volume-down" => run("wpctl", &["set-volume", device, "5%-"]),
                _ => run("wpctl", &["set-mute", device, "toggle"]),
            }?;
            let (level, muted) = volume(&run("wpctl", &["get-volume", device])?)?;
            match (mic, muted) {
                (true, true) => Some(("mute", tr!("Microphone muted"), 0)),
                (false, true) => Some(("mute", tr!("Volume muted"), 0)),
                (true, false) => {
                    Some(("volume", tr!("Microphone  {level}%", level = level), level))
                }
                (false, false) => Some(("volume", tr!("Volume  {level}%", level = level), level)),
            }
        }
        "brighter" | "dimmer" => {
            let step = if key == "brighter" { "+5%" } else { "5%-" };
            let level = brightness(&run(
                "brightnessctl",
                &["-m", "-c", "backlight", "set", step],
            )?)?;
            Some(("light", tr!("Brightness  {level}%", level = level), level))
        }
        "play-pause" | "pause" | "next" | "previous" | "stop" => {
            let config = Config::load();
            let player = players::read(&config).ok()?.into_iter().next()?;
            let command = tess_music::Command::parse(key)?;
            players::send(&player, command).ok()?;
            let (bus, old) = (player.bus.clone(), player.track.title.clone());
            let mut now = player;
            for _ in 0..10 {
                // Players take a moment to go to another song.
                std::thread::sleep(Duration::from_millis(50));
                let read = players::read(&config).ok()?;
                now = read.into_iter().find(|player| player.bus == bus)?;
                let moves = matches!(key, "next" | "previous");
                if !moves || now.track.title != old {
                    break;
                }
            }
            Some(("media", playing(&now), -1))
        }
        _ => None,
    }
}

pub(crate) fn display(key: &str) -> Result<(), String> {
    let (kind, text, level) = feedback(key).unwrap_or_else(|| {
        (
            "error",
            match key {
                "brighter" | "dimmer" => tr!("Backlight unavailable"),
                "mute" | "volume-up" | "volume-down" => tr!("Audio output unavailable"),
                "mic-mute" => tr!("Microphone unavailable"),
                _ => tr!("No player available"),
            },
            -1,
        )
    });
    crate::bus::control(
        "Display",
        &[
            Value::String(kind.into()),
            Value::String(text),
            Value::I32(level),
        ],
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_device_levels() {
        assert_eq!(volume("Volume: 0.63 [MUTED]"), Some((63, true)));
        assert_eq!(volume("Volume: 0.75"), Some((75, false)));
        assert_eq!(brightness("intel_backlight,backlight,32,40%,80"), Some(40));
        assert_eq!(brightness("no device"), None);
    }

    #[test]
    fn a_media_key_says_what_plays() {
        let mut player = Player::sample().remove(0);
        assert_eq!(playing(&player), "Playing · Song title");
        player.track.title.clear();
        assert_eq!(playing(&player), "Playing");
    }
}
