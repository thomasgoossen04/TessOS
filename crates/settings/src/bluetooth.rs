//! The Bluetooth page: the adapter, searching for devices, pairing, connecting and removing them,
//! through BlueZ (`tess_bar::bluetooth`). It reads them again every three seconds while it is
//! shown; a search runs for `SEARCH` on a thread of its own, since BlueZ ends a search when the
//! connection that asked for it closes.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, column, row};
use g1::uic::{
    Size, Tone, Variant, btn, callout, muted, settings_row, settings_section, switch_toggle,
};
use tess_bar::bluetooth::{self, Bluetooth, Device};

use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(3);
const SEARCH: Duration = Duration::from_secs(20);

pub(crate) struct BluetoothPage {
    snapshot: Option<Result<Option<Bluetooth>, String>>,
    read_job: Option<Receiver<Result<Option<Bluetooth>, String>>>,
    read_at: Option<Instant>,
    action: Option<Receiver<Result<(), String>>>,
    doing: String,
    search: Option<Receiver<Result<(), String>>>,
    notice: Option<(Tone, String)>,
}

/// What a device is, in words, from BlueZ's icon name.
fn kind(device: &Device) -> &'static str {
    match device.icon.as_str() {
        "audio-headphones" | "audio-headset" => "Headphones",
        "audio-card" => "Speaker",
        "input-keyboard" => "Keyboard",
        "input-mouse" => "Mouse",
        "input-gaming" => "Game controller",
        "input-tablet" => "Tablet",
        "phone" => "Phone",
        "computer" => "Computer",
        _ => "Device",
    }
}

fn row_button(text: &str, key: &str, variant: Variant) -> Element {
    btn(text, variant, Size::Sm).id(key)
}

impl BluetoothPage {
    pub(crate) fn new() -> BluetoothPage {
        BluetoothPage {
            snapshot: None,
            read_job: None,
            read_at: None,
            action: None,
            doing: String::new(),
            search: None,
            notice: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.snapshot = Some(Ok(Some(Bluetooth::sample())));
            return;
        }
        if self.read_job.is_none() {
            self.read_at = Some(Instant::now());
            self.read_job = Some(work.spawn(bluetooth::read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(snapshot) = self.read_job.poll() {
            self.snapshot = Some(snapshot);
        }
        if let Some(result) = self.action.poll() {
            self.doing.clear();
            self.notice = result.err().map(|e| (Tone::Danger, e));
            self.refresh(work);
        }
        if let Some(Err(e)) = self.search.poll() {
            self.notice = Some((Tone::Danger, e));
        }
    }

    fn run(
        &mut self,
        work: &Work,
        doing: String,
        job: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        if self.action.is_some() {
            return;
        }
        self.notice = None;
        if work.simulated() {
            self.notice = Some((Tone::Success, format!("Simulated: {doing}")));
            return;
        }
        self.doing = doing;
        self.action = Some(work.spawn(job));
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.refresh(work);
        }
        cx.request_redraw_after(EVERY);
        let mut page = column().gap(24.0);
        if self.action.is_some() {
            page = page.child(muted(&self.doing));
        } else if let Some((tone, text)) = &self.notice {
            let title = if *tone == Tone::Danger {
                "That didn't work"
            } else {
                "Done"
            };
            page = page.child(callout(title, text, *tone));
        }
        match self.snapshot.clone() {
            None => page.child(muted("Reading Bluetooth…")),
            Some(Err(e)) => page.child(callout("Bluetooth", &e, Tone::Warning)),
            Some(Ok(None)) => page.child(settings_section(
                "Bluetooth",
                "This computer has no Bluetooth adapter.",
                Vec::new(),
            )),
            Some(Ok(Some(bt))) => page.child(self.adapter(work, &bt)),
        }
    }

    fn adapter(&mut self, work: &Work, bt: &Bluetooth) -> Element {
        let mut on = bt.powered;
        let power = switch_toggle("", &mut on);
        if power.changed() {
            let adapter = bt.path.clone();
            let what = if on {
                "Turning Bluetooth on…"
            } else {
                "Turning Bluetooth off…"
            };
            self.run(work, what.into(), move || {
                bluetooth::set_powered(&adapter, on)
            });
        }
        let searching = bt.discovering || self.search.is_some();
        let search = btn(
            if searching { "Searching…" } else { "Search" },
            Variant::Ghost,
            Size::Sm,
        );
        if search.clicked() && bt.powered && !searching {
            self.notice = None;
            if work.simulated() {
                self.notice = Some((Tone::Success, "Simulated: Searching…".into()));
            } else {
                let adapter = bt.path.clone();
                self.search = Some(work.spawn(move || bluetooth::search(&adapter, SEARCH)));
            }
        }
        let state = if !bt.powered {
            "Off.".to_string()
        } else if searching {
            "Looking for devices nearby. Put the device in pairing mode.".to_string()
        } else {
            format!("Visible to your devices as {}.", bt.name)
        };
        let mut controls = row().gap(8.0).align_center().child(power);
        if bt.powered {
            controls = controls.child(search);
        }
        let mut rows = vec![settings_row("Bluetooth", &state, controls)];
        if bt.powered {
            if bt.devices.is_empty() {
                rows.push(settings_row(
                    "No devices",
                    "Search finds devices in pairing mode.",
                    muted(""),
                ));
            }
            for device in &bt.devices {
                rows.push(self.device(work, bt, device));
            }
        }
        settings_section("Bluetooth", "Devices paired with this computer.", rows)
    }

    fn device(&mut self, work: &Work, bt: &Bluetooth, device: &Device) -> Element {
        let mut hint = vec![kind(device)];
        hint.push(match (device.paired, device.connected) {
            (_, true) => "connected",
            (true, false) => "paired",
            (false, false) => "nearby",
        });
        let mut control = row().gap(8.0).align_center();
        let key = |what: &str| format!("bt-{what} {}", device.path);
        if !device.paired {
            let pair = row_button("Pair", &key("pair"), Variant::Primary);
            if pair.clicked() {
                let path = device.path.clone();
                self.run(
                    work,
                    format!("Pairing with {}…", device.name),
                    move || bluetooth::pair(&path),
                );
            }
            control = control.child(pair);
        } else {
            let (text, connect) = if device.connected {
                ("Disconnect", false)
            } else {
                ("Connect", true)
            };
            let toggle = row_button(text, &key("connect"), Variant::Secondary);
            if toggle.clicked() {
                let path = device.path.clone();
                let doing = if connect {
                    format!("Connecting {}…", device.name)
                } else {
                    format!("Disconnecting {}…", device.name)
                };
                self.run(work, doing, move || {
                    if connect {
                        bluetooth::connect(&path)
                    } else {
                        bluetooth::disconnect(&path)
                    }
                });
            }
            let remove = row_button("Remove", &key("remove"), Variant::Ghost);
            if remove.clicked() {
                let (adapter, path) = (bt.path.clone(), device.path.clone());
                self.run(work, format!("Removing {}…", device.name), move || {
                    bluetooth::remove(&adapter, &path)
                });
            }
            control = control.child(toggle).child(remove);
        }
        settings_row(&device.name, &hint.join(" · "), control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_named_by_their_kind() {
        let sample = Bluetooth::sample();
        let kinds: Vec<&str> = sample.devices.iter().map(kind).collect();
        assert_eq!(kinds, ["Headphones", "Mouse", "Speaker"]);
    }
}
