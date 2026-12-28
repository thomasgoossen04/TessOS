//! The Sound page: the output and input device, their volume and mute, through `tess_bar::audio`.

use g1::uic::tr;
use std::sync::mpsc::{Receiver, Sender, channel};

use g1::ui::{Element, label, row};
use g1::uic::{
    Tone, callout, current_theme, select_scrolling, settings_row, settings_section, slider,
    switch_toggle,
};
use tess_bar::audio::{self, Audio, Change, Channel, Side};

use crate::work::{Job, Work};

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
            self.audio.get_or_insert_with(Audio::sample);
            return;
        }
        if self.reading.is_none() {
            self.reading = Some(work.spawn(audio::read));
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
            std::thread::spawn(move || audio::worker(changes, results, waker));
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
            page = page.child(callout(&tr!("Sound"), &self.error, Tone::Danger));
        }
        let Some(mut audio) = self.audio.clone() else {
            return page.child(g1::uic::muted(&tr!("Reading the sound devices…")));
        };
        let mut sent = Vec::new();
        page = page
            .child(channel_section(
                &tr!("Output"),
                &tr!("Speakers and headphones."),
                "output",
                &mut audio.output,
                &mut self.output_open,
                Side::Output,
                &mut sent,
            ))
            .child(channel_section(
                &tr!("Input"),
                &tr!("Microphones."),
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
                &tr!("No devices"),
                &tr!("PipeWire lists none of this kind."),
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
            settings_row(&tr!("Device"), "", device),
            settings_row(
                &tr!("Volume"),
                "",
                row().gap(10.0).child(bar).child(percent),
            ),
            settings_row(&tr!("Muted"), "", mute),
        ],
    )
}
