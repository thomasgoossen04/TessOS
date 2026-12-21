//! The Sound page: the output and input device, their volume and mute, through `wpctl`.
//! WirePlumber keeps these choices itself, so they survive a reboot.

use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};

use g1::ui::{Element, label, row};
use g1::uic::{
    Tone, callout, current_theme, select_scrolling, settings_row, settings_section, slider,
    switch_toggle,
};

use crate::work::{Job, Work};

/// An output (sink) or input (source) from `wpctl status`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Device {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) default: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Channel {
    pub(crate) devices: Vec<Device>,
    /// 0 to 1.
    pub(crate) volume: f32,
    pub(crate) muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Audio {
    pub(crate) output: Channel,
    pub(crate) input: Channel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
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
enum Change {
    Volume(Side, f32),
    Mute(Side, bool),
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

fn read() -> Result<Audio, String> {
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

fn sample() -> Audio {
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
fn worker(changes: Receiver<Change>, results: Sender<Result<Audio, String>>, waker: g1::ui::Waker) {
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

pub(crate) struct SoundPage {
    audio: Option<Audio>,
    reading: Option<Receiver<Result<Audio, String>>>,
    changes: Option<Sender<Change>>,
    results: Option<Receiver<Result<Audio, String>>>,
    output_open: bool,
    input_open: bool,
    error: String,
}

impl SoundPage {
    pub(crate) fn new() -> SoundPage {
        SoundPage {
            audio: None,
            reading: None,
            changes: None,
            results: None,
            output_open: false,
            input_open: false,
            error: String::new(),
        }
    }

    /// Reads the devices and volumes again, as when the page is opened.
    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.audio.get_or_insert_with(sample);
            return;
        }
        if self.reading.is_none() {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        let mut arrived = self.reading.poll();
        while let Some(result) = self.results.as_ref().and_then(|r| r.try_recv().ok()) {
            arrived = Some(result);
        }
        match arrived {
            Some(Ok(audio)) => {
                self.audio = Some(audio);
                self.error.clear();
            }
            Some(Err(e)) => self.error = e,
            None => {}
        }
        if self.changes.is_none() && !work.simulated() {
            let (send, changes) = channel();
            let (results, receive) = channel();
            let waker = work.waker.clone();
            std::thread::spawn(move || worker(changes, results, waker));
            self.changes = Some(send);
            self.results = Some(receive);
        }
    }

    fn send(&mut self, change: Change) {
        if let Some(changes) = &self.changes {
            // A worker that stopped is reported by the next read of the page.
            let _ = changes.send(change);
        }
    }

    pub(crate) fn render(&mut self) -> Element {
        let mut page = g1::ui::column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout("Sound", &self.error, Tone::Danger));
        }
        let Some(mut audio) = self.audio.clone() else {
            return page.child(g1::uic::muted("Reading the sound devices…"));
        };
        let mut sent = Vec::new();
        page = page
            .child(channel_section(
                "Output",
                "Speakers and headphones.",
                "output",
                &mut audio.output,
                &mut self.output_open,
                Side::Output,
                &mut sent,
            ))
            .child(channel_section(
                "Input",
                "Microphones.",
                "input",
                &mut audio.input,
                &mut self.input_open,
                Side::Input,
                &mut sent,
            ));
        for change in sent {
            self.send(change);
        }
        self.audio = Some(audio);
        page
    }
}

fn channel_section(
    title: &str,
    description: &str,
    id: &str,
    channel: &mut Channel,
    open: &mut bool,
    side: Side,
    sent: &mut Vec<Change>,
) -> Element {
    if channel.devices.is_empty() {
        return settings_section(
            title,
            description,
            vec![settings_row(
                "No devices",
                "PipeWire lists none of this kind.",
                label(""),
            )],
        );
    }
    let names: Vec<&str> = channel.devices.iter().map(|d| d.name.as_str()).collect();
    let mut index = channel.devices.iter().position(|d| d.default).unwrap_or(0);
    let device = select_scrolling(
        &format!("{id}-device"),
        &names,
        &mut index,
        open,
        crate::view::MENU_ROWS,
    )
    .width(260.0);
    if device.changed() {
        for (i, d) in channel.devices.iter_mut().enumerate() {
            d.default = i == index;
        }
        sent.push(Change::Default(channel.devices[index].id));
    }
    let mut volume = channel.volume.min(1.0);
    let bar = slider(&format!("{id}-volume"), &mut volume, 0.0, 1.0).width(220.0);
    if bar.changed() {
        channel.volume = volume;
        sent.push(Change::Volume(side, volume));
    }
    let percent = label(format!("{:.0}%", channel.volume * 100.0))
        .text_size(13.0)
        .text_color(current_theme().palette.muted)
        .width(44.0);
    let mut muted = channel.muted;
    let mute = switch_toggle("", &mut muted);
    if muted != channel.muted {
        channel.muted = muted;
        sent.push(Change::Mute(side, muted));
    }
    settings_section(
        title,
        description,
        vec![
            settings_row("Device", "", device),
            settings_row("Volume", "", row().gap(10.0).child(bar).child(percent)),
            settings_row("Muted", "", mute),
        ],
    )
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
