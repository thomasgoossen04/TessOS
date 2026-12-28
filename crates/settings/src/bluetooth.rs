//! The Bluetooth page: the adapter, searching for devices, pairing, connecting and removing them,
//! through BlueZ (`tess_bar::bluetooth`). It reads them again every three seconds while it is
//! shown; a search runs for `SEARCH` on a thread of its own, since BlueZ ends a search when the
//! connection that asked for it closes. With more than one adapter, **Advanced** chooses the one to
//! use. A headset has a switch for its microphone (`headset`).

use crate::words::in_language;
use g1::uic::tr;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, column, row};
use g1::uic::{
    Size, Tone, Variant, accordion, btn, callout, muted, radio_group, settings_row,
    settings_section, switch_toggle,
};
use tess_bar::bluetooth::{self, Adapter, Bluetooth, Device};

use crate::headset;
use crate::view::switch;
use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(3);
const SEARCH: Duration = Duration::from_secs(20);

type Snapshot = Result<Option<Bluetooth>, String>;

pub(crate) struct BluetoothPage {
    snapshot: Option<Snapshot>,
    /// The addresses of the headsets whose microphone is off.
    pub(crate) microphones_off: Vec<String>,
    read_job: Option<Receiver<(Snapshot, Vec<String>)>>,
    read_at: Option<Instant>,
    action: Option<Receiver<Result<(), String>>>,
    doing: String,
    search: Option<Receiver<Result<(), String>>>,
    notice: Option<(Tone, String)>,
    /// **Advanced** is folded open.
    advanced: bool,
}

/// An adapter in a list: its name, and what tells it from the others.
fn adapter_name(adapter: &Adapter) -> String {
    if adapter.with_wifi {
        tr!("{product} (on the Wi-Fi card)", product = adapter.product)
    } else {
        adapter.product.clone()
    }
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
            microphones_off: Vec::new(),
            read_job: None,
            read_at: None,
            action: None,
            doing: String::new(),
            search: None,
            notice: None,
            advanced: false,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.snapshot = Some(Ok(Some(Bluetooth::sample())));
            return;
        };
        if self.read_job.is_none() {
            self.read_at = Some(Instant::now());
            self.read_job = Some(work.spawn(move || (bluetooth::read(), headset::read(&home))));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some((snapshot, off)) = self.read_job.poll() {
            self.snapshot = Some(snapshot);
            // A read from before the change that is running has the old choice.
            if self.action.is_none() {
                self.microphones_off = off;
            }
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
            self.notice = Some((Tone::Success, tr!("Simulated: {doing}", doing = doing)));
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
                tr!("That didn't work")
            } else {
                tr!("Done")
            };
            page = page.child(callout(&title, text, *tone));
        }
        match self.snapshot.clone() {
            None => page.child(muted(&tr!("Reading Bluetooth…"))),
            Some(Err(e)) => page.child(callout(&tr!("Bluetooth"), &e, Tone::Warning)),
            Some(Ok(None)) => page.child(settings_section(
                &tr!("Bluetooth"),
                &tr!("This computer has no Bluetooth adapter."),
                Vec::new(),
            )),
            Some(Ok(Some(bt))) => {
                page = page.child(self.adapter(work, &bt));
                if bt.adapters.len() > 1 {
                    page = page.child(self.adapters(work, &bt));
                }
                page
            }
        }
    }

    /// Which of several adapters is used.
    fn adapters(&mut self, work: &Work, bt: &Bluetooth) -> Element {
        let only = bt.only().map(|a| a.address.as_str());
        let mut names = vec![tr!("All adapters")];
        names.extend(
            bt.adapters
                .iter()
                .map(|a| tr!("Only {a}", a = adapter_name(a))),
        );
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut selected = bt
            .adapters
            .iter()
            .position(|a| Some(a.address.as_str()) == only)
            .map_or(0, |index| index + 1);
        let choice = radio_group("bt-adapter", &names, &mut selected);
        if choice.changed() {
            let address = selected
                .checked_sub(1)
                .and_then(|index| bt.adapters.get(index))
                .map(|a| a.address.clone());
            self.run(
                work,
                "Switching the Bluetooth adapter…".into(),
                move || bluetooth::use_only(address.as_deref()),
            );
        }
        let body = column()
            .gap(12.0)
            .child(muted(&tr!(
                "This computer has more than one Bluetooth adapter. One on the Wi-Fi card shares \
                 its antennas, which can slow the internet down. The adapters you don't use are \
                 switched off, also after a restart."
            )))
            .child(choice)
            .child(muted(&tr!(
                "Devices are paired with one adapter. After switching, pair them again."
            )));
        accordion("bt-advanced", &tr!("Advanced"), &mut self.advanced, body)
    }

    fn adapter(&mut self, work: &Work, bt: &Bluetooth) -> Element {
        let mut on = bt.powered;
        let power = switch_toggle("", &mut on);
        if power.changed() {
            let adapter = bt.path.clone();
            let what = if on {
                tr!("Turning Bluetooth on…")
            } else {
                tr!("Turning Bluetooth off…")
            };
            self.run(work, what, move || bluetooth::set_powered(&adapter, on));
        }
        let searching = bt.discovering || self.search.is_some();
        let search = btn(
            &if searching {
                tr!("Searching…")
            } else {
                tr!("Search")
            },
            Variant::Ghost,
            Size::Sm,
        );
        if search.clicked() && bt.powered && !searching {
            self.notice = None;
            if work.simulated() {
                self.notice = Some((Tone::Success, tr!("Simulated: Searching…")));
            } else {
                let adapter = bt.path.clone();
                self.search = Some(work.spawn(move || bluetooth::search(&adapter, SEARCH)));
            }
        }
        let state = if bt.blocked() {
            tr!(
                "Switched off, because another adapter was chosen under Advanced. Turn this one on to \
             use it instead."
            )
        } else if !bt.powered {
            tr!("Off.")
        } else if searching {
            tr!("Looking for devices nearby. Put the device in pairing mode.")
        } else {
            tr!("Visible to your devices as {name}.", name = bt.name)
        };
        let mut controls = row().gap(8.0).align_center().child(power);
        if bt.powered {
            controls = controls.child(search);
        }
        let mut rows = vec![settings_row(&tr!("Bluetooth"), &state, controls)];
        if bt.powered {
            if bt.devices.is_empty() {
                rows.push(settings_row(
                    &tr!("No devices"),
                    &tr!("Search finds devices in pairing mode."),
                    muted(""),
                ));
            }
            for device in &bt.devices {
                rows.push(self.device(work, bt, device));
                if device.paired && device.microphone {
                    rows.push(self.microphone(work, device));
                }
            }
        }
        settings_section(
            &tr!("Bluetooth"),
            &tr!("Devices paired with this computer."),
            rows,
        )
    }

    fn microphone(&mut self, work: &Work, device: &Device) -> Element {
        let was = !self.microphones_off.contains(&device.address);
        let mut on = was;
        let control = switch(&format!("bt-microphone {}", device.path), &mut on);
        if on != was && self.action.is_none() {
            self.microphones_off.retain(|a| *a != device.address);
            if !on {
                self.microphones_off.push(device.address.clone());
            }
            let doing = if on {
                tr!("Turning the microphone of {name} on…", name = device.name)
            } else {
                tr!("Turning the microphone of {name} off…", name = device.name)
            };
            let (home, device) = (work.home.clone(), device.clone());
            self.run(work, doing, move || match home {
                Some(home) => headset::set(&home, &device, on),
                None => Ok(()),
            });
        }
        settings_row(
            &tr!("Microphone of {name}", name = device.name),
            &tr!(
                "While a game or call uses it, the sound drops to low quality. Turn it off to always \
             keep the full quality. Switching stops all sound for a few seconds."
            ),
            control,
        )
    }

    fn device(&mut self, work: &Work, bt: &Bluetooth, device: &Device) -> Element {
        let mut hint = vec![in_language(kind(device))];
        hint.push(match (device.paired, device.connected) {
            (_, true) => tr!("connected"),
            (true, false) => tr!("paired"),
            (false, false) => tr!("nearby"),
        });
        let mut control = row().gap(8.0).align_center();
        let key = |what: &str| format!("bt-{what} {}", device.path);
        if !device.paired {
            let pair = row_button(&tr!("Pair"), &key("pair"), Variant::Primary);
            if pair.clicked() {
                let path = device.path.clone();
                self.run(
                    work,
                    tr!("Pairing with {name}…", name = device.name),
                    move || bluetooth::pair(&path),
                );
            }
            control = control.child(pair);
        } else {
            let (text, connect) = if device.connected {
                (tr!("Disconnect"), false)
            } else {
                (tr!("Connect"), true)
            };
            let toggle = row_button(&text, &key("connect"), Variant::Secondary);
            if toggle.clicked() {
                let path = device.path.clone();
                let doing = if connect {
                    tr!("Connecting {name}…", name = device.name)
                } else {
                    tr!("Disconnecting {name}…", name = device.name)
                };
                self.run(work, doing, move || {
                    if connect {
                        bluetooth::connect(&path)
                    } else {
                        bluetooth::disconnect(&path)
                    }
                });
            }
            let remove = row_button(&tr!("Remove"), &key("remove"), Variant::Ghost);
            if remove.clicked() {
                let (adapter, path) = (bt.path.clone(), device.path.clone());
                self.run(
                    work,
                    tr!("Removing {name}…", name = device.name),
                    move || bluetooth::remove(&adapter, &path),
                );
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
