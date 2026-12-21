//! Media keys run in the short-lived command process, outside the notification service.

use g1::dbus::Value;
use std::process::Command;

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
            let label = if mic { "Microphone" } else { "Volume" };
            if muted {
                Some(("mute", format!("{label} muted"), 0))
            } else {
                Some(("volume", format!("{label}  {level}%"), level))
            }
        }
        "brighter" | "dimmer" => {
            let step = if key == "brighter" { "+5%" } else { "5%-" };
            let level = brightness(&run(
                "brightnessctl",
                &["-m", "-c", "backlight", "set", step],
            )?)?;
            Some(("light", format!("Brightness  {level}%"), level))
        }
        "play-pause" | "pause" | "next" | "previous" | "stop" => {
            run("playerctl", &[key])?;
            let status = run("playerctl", &["status"]).unwrap_or_else(|| key.into());
            let title = run("playerctl", &["metadata", "title"]).unwrap_or_default();
            let text = if title.is_empty() {
                status
            } else {
                format!("{status} · {title}")
            };
            Some(("media", text, -1))
        }
        _ => None,
    }
}

pub(crate) fn display(key: &str) -> Result<(), String> {
    let (kind, text, level) = feedback(key).unwrap_or_else(|| {
        (
            "error",
            match key {
                "brighter" | "dimmer" => "Backlight unavailable",
                "mute" | "volume-up" | "volume-down" => "Audio output unavailable",
                "mic-mute" => "Microphone unavailable",
                _ => "No player available",
            }
            .into(),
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
}
