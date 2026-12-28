//! The Network page: Wi-Fi through iwd (`tess_bar::wifi`), with joining, leaving and forgetting
//! networks, and the wired ports (`tess_bar::wired`). It reads them again every three seconds
//! while it is shown. The owner may change Wi-Fi as a member of wheel, so nothing asks for the
//! password.

use g1::uic::tr;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, Key, TextField, column, row};
use g1::uic::{
    Size, Tone, Variant, badge, btn, callout, muted, settings_row, settings_section, switch_toggle,
    text_field,
};
use tess_bar::wifi::{self, Wifi};
use tess_bar::wired::{self, Port};

use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    wifi: Result<Option<Wifi>, String>,
    wired: Vec<Port>,
}

impl Snapshot {
    fn sample() -> Snapshot {
        Snapshot {
            wifi: Ok(Some(Wifi::sample())),
            wired: Port::sample(),
        }
    }
}

fn read() -> Snapshot {
    Snapshot {
        wifi: wifi::read(),
        wired: wired::read(),
    }
}

/// A button whose id follows `key`, so a list that reorders keeps clicks on the right row.
fn row_button(text: &str, key: &str, variant: Variant) -> Element {
    btn(text, variant, Size::Sm).id(key)
}

pub(crate) struct NetworkPage {
    snapshot: Option<Snapshot>,
    read_job: Option<Receiver<Snapshot>>,
    read_at: Option<Instant>,
    action: Option<Receiver<Result<(), String>>>,
    /// What the running action does, shown until it ends.
    doing: String,
    notice: Option<(Tone, String)>,
    /// The network whose passphrase is being typed, by its object.
    asking: Option<(String, String)>,
    passphrase: TextField,
    shown: bool,
    focus: bool,
}

impl NetworkPage {
    pub(crate) fn new() -> NetworkPage {
        NetworkPage {
            snapshot: None,
            read_job: None,
            read_at: None,
            action: None,
            doing: String::new(),
            notice: None,
            asking: None,
            passphrase: TextField::default().with_secret(),
            shown: false,
            focus: false,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.snapshot = Some(Snapshot::sample());
            return;
        }
        if self.read_job.is_none() {
            self.read_at = Some(Instant::now());
            self.read_job = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(snapshot) = self.read_job.poll() {
            self.snapshot = Some(snapshot);
        }
        if let Some(result) = self.action.poll() {
            self.doing.clear();
            match result {
                Ok(()) => {
                    self.notice = None;
                    self.asking = None;
                }
                Err(e) => self.notice = Some((Tone::Danger, e)),
            }
            self.refresh(work);
        }
    }

    /// Runs `job`, saying `doing` meanwhile. In simulation it says so and changes nothing.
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
            self.asking = None;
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
        let Some(snapshot) = self.snapshot.clone() else {
            return page.child(muted(&tr!("Reading the network…")));
        };
        page = match &snapshot.wifi {
            Ok(Some(wifi)) => page.child(self.wifi(cx, work, wifi)),
            Ok(None) => page.child(settings_section(
                &tr!("Wi-Fi"),
                &tr!("This computer has no Wi-Fi."),
                Vec::new(),
            )),
            Err(e) => page.child(callout(&tr!("Wi-Fi"), e, Tone::Warning)),
        };
        if let Ok(Some(wifi)) = &snapshot.wifi
            && !wifi.known.is_empty()
        {
            page = page.child(self.known(work, wifi));
        }
        page.child(wired_section(&snapshot.wired))
    }

    fn wifi(&mut self, cx: &mut Cx, work: &Work, wifi: &Wifi) -> Element {
        let mut on = wifi.powered;
        let power = switch_toggle("", &mut on);
        if power.changed() {
            let device = wifi.path.clone();
            let what = if on {
                tr!("Turning Wi-Fi on…")
            } else {
                tr!("Turning Wi-Fi off…")
            };
            self.run(work, what, move || wifi::set_powered(&device, on));
        }
        let scan = btn(
            &if wifi.scanning {
                tr!("Scanning…")
            } else {
                tr!("Scan")
            },
            Variant::Ghost,
            Size::Sm,
        );
        if scan.clicked() && wifi.powered && !wifi.scanning {
            let device = wifi.path.clone();
            self.run(work, "Looking for networks…".into(), move || {
                wifi::scan(&device)?;
                std::thread::sleep(Duration::from_secs(3));
                Ok(())
            });
        }
        let state = if !wifi.powered {
            tr!("Off.")
        } else if let Some(network) = wifi.connected() {
            tr!(
                "Connected to {name} ({device}).",
                name = network.name,
                device = wifi.device
            )
        } else if wifi.state == "connecting" {
            tr!("Joining…")
        } else {
            tr!("Not connected ({device}).", device = wifi.device)
        };
        let mut controls = row().gap(8.0).align_center().child(power);
        if wifi.powered {
            controls = controls.child(scan);
        }
        let mut rows = vec![settings_row(&tr!("Wi-Fi"), &state, controls)];
        if !wifi.powered {
            return settings_section(&tr!("Wi-Fi"), &tr!("Wireless networks, through iwd."), rows);
        }
        if wifi.networks.is_empty() {
            rows.push(settings_row(
                &tr!("No networks in range"),
                &tr!("Scan looks again."),
                muted(""),
            ));
        }
        for network in &wifi.networks {
            let strength = match network.signal {
                4 => tr!("Strong signal"),
                3 => tr!("Good signal"),
                2 => tr!("Fair signal"),
                _ => tr!("Weak signal"),
            };
            let mut hint = vec![strength];
            if network.connected {
                hint.insert(0, tr!("Connected"));
            }
            hint.push(if network.secured() {
                tr!("secured")
            } else {
                tr!("open, not encrypted")
            });
            if network.known {
                hint.push(tr!("known"));
            }
            let mut control = row().gap(8.0).align_center();
            if network.connected {
                let leave = row_button(
                    &tr!("Disconnect"),
                    &format!("wifi-leave {}", network.path),
                    Variant::Secondary,
                );
                if leave.clicked() {
                    let device = wifi.path.clone();
                    self.run(work, "Disconnecting…".into(), move || {
                        wifi::disconnect(&device)
                    });
                }
                control = control.child(leave);
            } else {
                let join = row_button(
                    &tr!("Join"),
                    &format!("wifi-join {}", network.path),
                    Variant::Primary,
                );
                if join.clicked() {
                    if network.secured() && !network.known {
                        self.asking = Some((network.path.clone(), network.name.clone()));
                        self.passphrase.set_text("");
                        self.shown = false;
                        self.focus = true;
                    } else {
                        let path = network.path.clone();
                        self.run(
                            work,
                            tr!("Joining {name}…", name = network.name),
                            move || wifi::connect(&path, None),
                        );
                    }
                }
                control = control.child(join);
            }
            rows.push(settings_row(&network.name, &hint.join(" · "), control));
            if self
                .asking
                .as_ref()
                .is_some_and(|(path, _)| *path == network.path)
            {
                rows.push(self.passphrase_row(cx, work));
            }
        }
        settings_section(&tr!("Wi-Fi"), &tr!("Wireless networks, through iwd."), rows)
    }

    fn passphrase_row(&mut self, cx: &mut Cx, work: &Work) -> Element {
        if self.focus {
            cx.focus(self.passphrase.id());
            self.focus = false;
        }
        let submit = cx.key_presses().iter().any(|press| press.key == Key::Enter);
        let toggle = btn(
            &if self.shown { tr!("Hide") } else { tr!("Show") },
            Variant::Ghost,
            Size::Sm,
        );
        if toggle.clicked() {
            self.shown = !self.shown;
        }
        let join = btn(&tr!("Join network"), Variant::Primary, Size::Sm);
        let cancel = btn(&tr!("Cancel"), Variant::Ghost, Size::Sm);
        if cancel.clicked() {
            self.asking = None;
            self.passphrase.set_text("");
        } else if (join.clicked() || submit)
            && !self.passphrase.text.is_empty()
            && let Some((path, name)) = self.asking.clone()
        {
            let passphrase = self.passphrase.text.clone();
            self.passphrase.set_text("");
            self.run(work, tr!("Joining {name}…", name = name), move || {
                wifi::connect(&path, Some(&passphrase))
            });
        }
        self.passphrase.secret = !self.shown;
        self.passphrase.placeholder = tr!("Passphrase");
        settings_row(
            &tr!("Passphrase"),
            &tr!("iwd keeps it, so the network joins by itself next time."),
            row()
                .gap(8.0)
                .align_center()
                .child(text_field(&mut self.passphrase).width(200.0))
                .child(toggle)
                .child(join)
                .child(cancel),
        )
    }

    fn known(&mut self, work: &Work, wifi: &Wifi) -> Element {
        let mut rows = Vec::new();
        for known in &wifi.known {
            let forget = row_button(
                &tr!("Forget"),
                &format!("wifi-forget {}", known.path),
                Variant::Ghost,
            );
            if forget.clicked() {
                let path = known.path.clone();
                self.run(
                    work,
                    tr!("Forgetting {name}…", name = known.name),
                    move || wifi::forget(&path),
                );
            }
            rows.push(settings_row(
                &known.name,
                &tr!("Joins by itself when in range."),
                forget,
            ));
        }
        settings_section(
            &tr!("Known networks"),
            &tr!("Forgetting one removes its passphrase."),
            rows,
        )
    }
}

fn wired_section(ports: &[Port]) -> Element {
    let rows = if ports.is_empty() {
        vec![settings_row(
            &tr!("No wired ports"),
            &tr!("This computer has no Ethernet port."),
            muted(""),
        )]
    } else {
        ports
            .iter()
            .map(|port| {
                let (text, tone, hint) = match (&port.address, port.cable) {
                    (Some(address), _) => (tr!("Connected"), Tone::Success, address.clone()),
                    (None, true) => (
                        tr!("Waiting"),
                        Tone::Warning,
                        tr!("A cable is in; no address yet."),
                    ),
                    (None, false) => (tr!("No cable"), Tone::Neutral, tr!("Plug in a cable.")),
                };
                settings_row(&port.name, &hint, badge(&text, tone))
            })
            .collect()
    };
    settings_section(
        &tr!("Wired"),
        &tr!("Ethernet configures itself with DHCP when a cable is in."),
        rows,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulation_changes_nothing_and_says_so() {
        let work = Work {
            home: None,
            waker: Default::default(),
        };
        let mut page = NetworkPage::new();
        page.refresh(&work);
        assert!(page.snapshot.is_some());
        page.run(&work, "Joining X…".into(), || panic!("never run"));
        assert!(page.action.is_none());
        assert_eq!(
            page.notice,
            Some((Tone::Success, "Simulated: Joining X…".into()))
        );
    }
}
