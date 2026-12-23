//! The sound devices, their volume and mute, through `wpctl`. WirePlumber keeps these choices
//! itself, so they survive a restart.

use std::process::Command;
use std::sync::mpsc::{Receiver, Sender};

/// An output (sink) or input (source) from `wpctl status`.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub default: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Channel {
    pub devices: Vec<Device>,
    /// 0 to 1.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Audio {
    pub output: Channel,
    pub input: Channel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Output,
    Input,
}

impl Side {
    fn target(self) -> &'static str {
        match self {
            Side::Output => "@DEFAULT_AUDIO_SINK@",
            Side::Input => "@DEFAULT_AUDIO_SOURCE@",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// 0 to 1.
    Volume(Side, f32),
    Mute(Side, bool),
    /// The device with this id becomes the default.
    Default(u32),
}

/// The devices listed under `section` (`Sinks:` or `Sources:`) in the `Audio` part of
/// `wpctl status`.
fn parse_devices(status: &str, section: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    let (mut in_audio, mut in_section) = (false, false);
    for line in status.lines() {
        let clean: String = line
            .chars()
            .map(|c| if "│├└─".contains(c) { ' ' } else { c })
            .collect();
        let text = clean.trim();
        if !line.starts_with(' ') && !line.starts_with('│') && !text.is_empty() {
            in_audio = text == "Audio";
            in_section = false;
            continue;
        }
        if !in_audio {
            continue;
        }
        if text.ends_with(':') {
            in_section = text == section;
            continue;
        }
        if !in_section || text.is_empty() {
            continue;
        }
        let default = text.starts_with('*');
        let text = text.trim_start_matches('*').trim();
        let Some((id, rest)) = text.split_once('.') else {
            continue;
        };
        let Ok(id) = id.trim().parse() else {
            continue;
        };
        let name = rest
            .split(" [vol:")
            .next()
            .unwrap_or(rest)
            .trim()
            .to_owned();
        devices.push(Device { id, name, default });
    }
    devices
}

/// `wpctl get-volume` output, such as `Volume: 0.65 [MUTED]`.
fn parse_volume(output: &str) -> Option<(f32, bool)> {
    let rest = output.trim().strip_prefix("Volume:")?.trim();
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some((level, rest.contains("[MUTED]")))
}

fn wpctl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("wpctl")
        .args(args)
        .output()
        .map_err(|e| format!("can't run wpctl: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "wpctl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The devices and volumes. Blocks, as `worker` does, so apps call it off their UI thread.
pub fn read() -> Result<Audio, String> {
    let status = wpctl(&["status"])?;
    let channel = |side: Side, section: &str| {
        let (volume, muted) = wpctl(&["get-volume", side.target()])
            .ok()
            .and_then(|out| parse_volume(&out))
            .unwrap_or_default();
        Channel {
            devices: parse_devices(&status, section),
            volume,
            muted,
        }
    };
    Ok(Audio {
        output: channel(Side::Output, "Sinks:"),
        input: channel(Side::Input, "Sources:"),
    })
}

impl Audio {
    pub fn sample() -> Audio {
        let device = |id, name: &str, default| Device {
            id,
            name: name.into(),
            default,
        };
        Audio {
            output: Channel {
                devices: vec![
                    device(50, "Built-in Audio Analog Stereo", true),
                    device(61, "USB Headset", false),
                ],
                volume: 0.55,
                muted: false,
            },
            input: Channel {
                devices: vec![device(51, "Built-in Audio Analog Stereo", true)],
                volume: 0.8,
                muted: false,
            },
        }
    }
}

fn change(change: Change) -> Result<(), String> {
    match change {
        Change::Volume(side, volume) => wpctl(&[
            "set-volume",
            side.target(),
            &format!("{:.2}", volume.clamp(0.0, 1.0)),
        ]),
        Change::Mute(side, muted) => {
            wpctl(&["set-mute", side.target(), if muted { "1" } else { "0" }])
        }
        Change::Default(id) => wpctl(&["set-default", &id.to_string()]),
    }
    .map(drop)
}

/// Runs changes in order. Of the volume changes waiting together, only each side's last one runs,
/// so dragging a slider doesn't queue up. A change of device or mute reads the state again.
pub fn worker(
    changes: Receiver<Change>,
    results: Sender<Result<Audio, String>>,
    waker: g1::ui::Waker,
) {
    while let Ok(first) = changes.recv() {
        let mut batch = vec![first];
        batch.extend(changes.try_iter());
        let mut reread = false;
        let mut error = None;
        for (i, next) in batch.iter().enumerate() {
            let superseded = matches!(next, Change::Volume(side, _)
                if batch[i + 1..].iter().any(|later| matches!(later, Change::Volume(s, _) if s == side)));
            if superseded {
                continue;
            }
            reread |= !matches!(next, Change::Volume(..));
            if let Err(e) = change(*next) {
                error = Some(e);
            }
        }
        let result = match error {
            Some(e) => Err(e),
            None if reread => read(),
            None => continue,
        };
        if results.send(result).is_err() {
            return;
        }
        waker.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "PipeWire 'pipewire-0' [1.4.2, tess@tessos, cookie:1]
 └─ Clients:
        33. WirePlumber                         [1.4.2, tess@tessos, pid:812]

Audio
 ├─ Devices:
 │      42. Built-in Audio                      [alsa]
 │
 ├─ Sinks:
 │  *   50. Built-in Audio Analog Stereo        [vol: 0.40]
 │      61. USB Headset                         [vol: 1.00 MUTED]
 │
 ├─ Sources:
 │  *   51. Built-in Audio Analog Stereo        [vol: 1.00]
 │
 └─ Streams:

Video
 ├─ Sinks:
 │      70. Not audio
";

    #[test]
    fn outputs_and_inputs_come_from_the_audio_part() {
        let sinks = parse_devices(STATUS, "Sinks:");
        assert_eq!(sinks.len(), 2);
        assert_eq!(
            sinks[0],
            Device {
                id: 50,
                name: "Built-in Audio Analog Stereo".into(),
                default: true
            }
        );
        assert_eq!((sinks[1].id, sinks[1].default), (61, false));
        let sources = parse_devices(STATUS, "Sources:");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, 51);
    }

    #[test]
    fn volume_and_mute_are_read() {
        assert_eq!(parse_volume("Volume: 0.65\n"), Some((0.65, false)));
        assert_eq!(parse_volume("Volume: 0.30 [MUTED]"), Some((0.3, true)));
        assert_eq!(parse_volume("nonsense"), None);
    }
}
