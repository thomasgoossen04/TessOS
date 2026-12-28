//! The Tailscale page, there while the plugin `tailscale` is installed. It runs the `tailscale`
//! command as the owner, whom logging in makes Tailscale's operator, so only that and sharing a
//! network ask for the password. It reads the state again every three seconds while it is shown.

use g1::uic::tr;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::llm::JsonValue;
use g1::ui::{Cx, Element, FileDialog, FileDialogHandle, FileDialogKind, TextField, column, row};
use g1::uic::{
    Size, Tone, Variant, badge, btn, callout, muted, select_scrolling, settings_row,
    settings_section, text_field,
};

use crate::admin::{Admin, Outcome, Sudo};
use crate::json::{flag, members, strings, text};
use crate::view::{MENU_ROWS, switch};
use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(3);
/// Lets the computer pass on traffic, which sharing a network takes.
const FORWARDING: &str = "/etc/sysctl.d/90-tess-tailscale.conf";
const DEVICES: &str = "https://login.tailscale.com/admin/machines";

#[derive(Debug, Clone, Default, PartialEq)]
struct State {
    /// What `tailscale status --json` says.
    status: JsonValue,
    /// Its settings.
    prefs: JsonValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Device {
    /// The name in Tailscale's DNS, without the network's.
    name: String,
    address: String,
    os: String,
    online: bool,
    last_seen: String,
    /// Whether it is the owner's own, which can take files.
    own: bool,
    exit_node: bool,
    /// The place of one of Tailscale's own exit nodes.
    place: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Trouble {
    /// The service isn't running.
    Stopped,
    Said(String),
}

fn tailscale(arguments: &[&str]) -> Result<String, String> {
    let out = Command::new("tailscale")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run tailscale: {e}", e = e))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(if said.is_empty() {
        "tailscale failed.".into()
    } else {
        said
    })
}

fn read() -> Result<State, Trouble> {
    let ask = |arguments: &[&str]| {
        let answer = tailscale(arguments).map_err(|error| {
            if error.contains("failed to connect to local") {
                Trouble::Stopped
            } else {
                Trouble::Said(error)
            }
        })?;
        JsonValue::parse(&answer).map_err(|e| Trouble::Said(tr!("Tailscale's answer: {e}", e = e)))
    };
    Ok(State {
        status: ask(&["status", "--json"])?,
        prefs: ask(&["debug", "prefs"])?,
    })
}

impl State {
    fn backend(&self) -> &str {
        text(&self.status, "BackendState")
    }

    fn devices(&self) -> Vec<Device> {
        let own = self.status.get("Self").and_then(|own| own.get("UserID"));
        let mut devices: Vec<Device> = self
            .status
            .get("Peer")
            .map(members)
            .unwrap_or_default()
            .iter()
            .map(|(_, peer)| device(peer, own))
            .collect();
        devices.sort_by(|a, b| (!a.online, &a.name).cmp(&(!b.online, &b.name)));
        devices
    }

    /// The address of the exit node in use, empty without one.
    fn exit_node(&self) -> String {
        let peers = self.status.get("Peer").map(members).unwrap_or_default();
        let used = peers.iter().find(|(_, peer)| flag(peer, "ExitNode"));
        used.map(|(_, peer)| text(peer, "TailscaleIPs.0").to_owned())
            .unwrap_or_default()
    }

    /// The networks shared with the other devices, without the two that make an exit node.
    fn routes(&self) -> Vec<String> {
        let mut routes = strings(&self.prefs, "AdvertiseRoutes");
        routes.retain(|route| !EVERYTHING.contains(&route.as_str()));
        routes
    }

    fn offers_exit(&self) -> bool {
        let routes = strings(&self.prefs, "AdvertiseRoutes");
        EVERYTHING
            .iter()
            .all(|all| routes.iter().any(|route| route == all))
    }

    fn sample() -> State {
        let parse = |text: &str| JsonValue::parse(text).expect("the sample is JSON");
        State {
            status: parse(
                r#"{"BackendState":"Running","AuthURL":"","CurrentTailnet":{"Name":"alex@example.com","MagicDNSSuffix":"tail1234.ts.net"},
                "Self":{"HostName":"desk","DNSName":"desk.tail1234.ts.net.","UserID":1,"TailscaleIPs":["100.64.0.1"],"KeyExpiry":"2027-05-01T10:00:00Z"},
                "Peer":{
                "a":{"HostName":"laptop","DNSName":"laptop.tail1234.ts.net.","OS":"linux","UserID":1,"TailscaleIPs":["100.64.0.2"],"Online":true,"ExitNodeOption":true},
                "b":{"HostName":"phone","DNSName":"phone.tail1234.ts.net.","OS":"android","UserID":1,"TailscaleIPs":["100.64.0.3"],"Online":false,"LastSeen":"2026-12-20T08:00:00Z"}},
                "Health":[]}"#,
            ),
            prefs: parse(
                r#"{"ControlURL":"https://controlplane.tailscale.com","RouteAll":false,"CorpDNS":true,"RunSSH":false,"ShieldsUp":false,"WantRunning":true,"ExitNodeAllowLANAccess":false,"AdvertiseRoutes":null,"OperatorUser":"alex"}"#,
            ),
        }
    }
}

/// The routes an exit node offers.
const EVERYTHING: [&str; 2] = ["0.0.0.0/0", "::/0"];

fn device(peer: &JsonValue, own: Option<&JsonValue>) -> Device {
    let dns = text(peer, "DNSName").split('.').next().unwrap_or_default();
    let place = [text(peer, "Location.Country"), text(peer, "Location.City")];
    Device {
        name: if dns.is_empty() {
            text(peer, "HostName").into()
        } else {
            dns.into()
        },
        address: text(peer, "TailscaleIPs.0").into(),
        os: text(peer, "OS").into(),
        online: flag(peer, &tr!("Online")),
        last_seen: text(peer, "LastSeen").get(..10).unwrap_or_default().into(),
        own: peer.get("UserID") == own,
        exit_node: flag(peer, "ExitNodeOption"),
        place: (!place[0].is_empty()).then(|| place.join(", ")),
    }
}

/// `10.0.0.0/24, fd00::/64` as a list, or what is wrong with it.
fn networks(typed: &str) -> Result<Vec<String>, String> {
    let mut networks = Vec::new();
    for network in typed.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let valid = network.split_once('/').is_some_and(|(address, prefix)| {
            let most = match address.parse::<std::net::IpAddr>() {
                Ok(std::net::IpAddr::V4(_)) => 32,
                Ok(std::net::IpAddr::V6(_)) => 128,
                Err(_) => return false,
            };
            prefix
                .parse::<u8>()
                .is_ok_and(|prefix| (1..=most).contains(&prefix))
        });
        if !valid {
            return Err(tr!(
                "{network} is not a network such as 192.168.1.0/24.",
                network = network
            ));
        }
        networks.push(network.to_owned());
    }
    Ok(networks)
}

/// Offers this computer as an exit node and shares networks through it.
fn share(sudo: &Sudo, exit: bool, networks: &[String]) -> Outcome {
    if exit || !networks.is_empty() {
        let lines = "net.ipv4.ip_forward = 1\nnet.ipv6.conf.all.forwarding = 1\n";
        sudo.write_file(FORWARDING, lines)?;
        sudo.run("/usr/bin/sysctl", &["-q", "-p", FORWARDING])?;
    } else {
        // It counts from the next start, as something else may need it now.
        sudo.run("/usr/bin/rm", &["-f", "--", FORWARDING])?;
    }
    tailscale(&[
        "set",
        &format!("--advertise-exit-node={exit}"),
        &format!("--advertise-routes={}", networks.join(",")),
    ])?;
    Ok(if exit || !networks.is_empty() {
        tr!(
            "Allow it once on Tailscale's page of devices, under the route settings of this computer."
        )
    } else {
        tr!("Nothing is shared any more.")
    })
}

pub(crate) struct TailscalePage {
    state: Option<State>,
    trouble: Option<Trouble>,
    reading: Option<Receiver<Result<State, Trouble>>>,
    read_at: Option<Instant>,
    action: Option<Receiver<Outcome>>,
    doing: String,
    applying: Option<Receiver<Outcome>>,
    /// Whether the password dialog that is open belongs to logging in.
    to_log_in: bool,
    /// The login that runs until the owner finished it in the browser.
    login: Option<Receiver<Result<String, String>>>,
    /// The page to log in on that was opened.
    opened: String,
    server: TextField,
    networks: TextField,
    /// The networks as they were read, to follow them until the owner types.
    networks_read: Option<String>,
    exit_open: bool,
    /// The device a file is being chosen for.
    sending: Option<(String, FileDialogHandle)>,
    notice: Option<(Tone, String)>,
}

fn open_page(work: &Work, page: &str) {
    if !work.simulated() && (page.starts_with("https://") || page.starts_with("http://")) {
        let page = page.to_owned();
        drop(work.spawn(move || Command::new("xdg-open").arg(page).status()));
    }
}

impl TailscalePage {
    pub(crate) fn new() -> TailscalePage {
        TailscalePage {
            state: None,
            trouble: None,
            reading: None,
            read_at: None,
            action: None,
            doing: String::new(),
            applying: None,
            to_log_in: false,
            login: None,
            opened: String::new(),
            server: TextField::default(),
            networks: TextField::default().with_placeholder("192.168.1.0/24"),
            networks_read: None,
            exit_open: false,
            sending: None,
            notice: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.state.get_or_insert_with(State::sample);
        } else if self.reading.is_none() {
            self.read_at = Some(Instant::now());
            self.reading = Some(work.spawn(read));
        }
    }

    fn again(&mut self, work: &Work) {
        // What is being read may be from before the change.
        self.reading = None;
        self.refresh(work);
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(read) = self.reading.poll() {
            match read {
                Ok(state) => {
                    let page = text(&state.status, "AuthURL");
                    if self.login.is_some() && !page.is_empty() && page != self.opened {
                        self.opened = page.to_owned();
                        open_page(work, page);
                    }
                    self.state = Some(state);
                    self.trouble = None;
                }
                Err(trouble) => self.trouble = Some(trouble),
            }
        }
        if let Some(outcome) = self.login.poll() {
            self.opened.clear();
            self.notice = outcome.err().map(|error| (Tone::Danger, error));
            self.again(work);
        }
        if let Some(outcome) = self.action.poll() {
            self.doing.clear();
            self.tell(outcome);
            self.again(work);
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Ok(outcome)) => {
                self.applying = None;
                match outcome {
                    Ok(_) if self.to_log_in => self.start_login(work),
                    outcome => self.tell(outcome),
                }
                self.networks_read = None;
                self.again(work);
            }
        }
    }

    fn tell(&mut self, outcome: Outcome) {
        self.notice = match outcome {
            Ok(said) if said.is_empty() => None,
            Ok(said) => Some((Tone::Success, said)),
            Err(error) => Some((Tone::Danger, error)),
        };
    }

    /// Runs `job` as the owner, saying `doing` meanwhile.
    fn run(&mut self, work: &Work, doing: &str, job: impl FnOnce() -> Outcome + Send + 'static) {
        if self.action.is_some() {
            return;
        }
        self.notice = None;
        if work.simulated() {
            self.notice = Some((Tone::Success, tr!("Simulated: {doing}", doing = doing)));
            return;
        }
        self.doing = doing.into();
        self.action = Some(work.spawn(job));
    }

    fn set(&mut self, work: &Work, doing: &str, setting: String) {
        self.run(work, doing, move || {
            tailscale(&["set", &setting]).map(|_| String::new())
        });
    }

    fn start_login(&mut self, work: &Work) {
        let mut arguments = vec!["up".to_owned(), "--timeout=15m".into()];
        let server = self.server.text.trim();
        if !server.is_empty() {
            arguments.push(format!("--login-server={server}"));
        }
        self.opened.clear();
        self.login = Some(work.spawn(move || {
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            tailscale(&arguments)
        }));
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        let every = if self.login.is_some() {
            Duration::from_secs(1)
        } else {
            EVERY
        };
        if self.read_at.is_none_or(|at| at.elapsed() >= every) {
            self.refresh(work);
        }
        cx.request_redraw_after(every);
        self.poll_file(work);
        let mut page = column().gap(24.0);
        if self.action.is_some() {
            page = page.child(muted(&self.doing));
        } else if let Some((tone, said)) = &self.notice {
            let title = if *tone == Tone::Danger {
                tr!("That didn't work")
            } else {
                tr!("Done")
            };
            page = page.child(callout(&title, said, *tone));
        }
        match self.trouble.clone() {
            Some(Trouble::Said(said)) => {
                return page.child(callout(
                    &tr!("Tailscale can't be read"),
                    &said,
                    Tone::Danger,
                ));
            }
            Some(Trouble::Stopped) => return page.child(self.stopped(admin)),
            None => {}
        }
        let Some(state) = self.state.clone() else {
            return page.child(muted(&tr!("Reading Tailscale…")));
        };
        match state.backend() {
            "NeedsLogin" | "NoState" => return page.child(self.log_in(work, admin, &state)),
            "NeedsMachineAuth" => {
                return page.child(callout(
                    &tr!("This computer waits for approval"),
                    &tr!("Whoever manages the network has to allow it on Tailscale's page of devices."),
                    Tone::Warning,
                ));
            }
            _ => {}
        }
        for problem in strings(&state.status, &tr!("Health")) {
            if state.backend() == "Running" {
                page = page.child(callout(&tr!("Tailscale says"), &problem, Tone::Warning));
            }
        }
        page = page.child(self.connection(cx, work, &state));
        if state.backend() != "Running" {
            return page.child(self.account(work, &state));
        }
        page.child(self.devices(cx, work, &state))
            .child(self.exit(work, &state))
            .child(self.rules(work, &state))
            .child(self.sharing(work, admin, &state))
            .child(self.account(work, &state))
    }

    fn stopped(&mut self, admin: &mut Admin) -> Element {
        let start = btn(&tr!("Start Tailscale"), Variant::Primary, Size::Md).id("ts-start");
        if start.clicked() && self.applying.is_none() {
            self.to_log_in = false;
            self.applying = Some(admin.ask(
                tr!("Start Tailscale, now and with the computer."),
                |sudo| {
                    let arguments = ["enable", "--now", "tailscaled.service"];
                    sudo.run("/usr/bin/systemctl", &arguments)?;
                    Ok(String::new())
                },
            ));
        }
        column()
            .gap(16.0)
            .child(callout(
                &tr!("Tailscale isn't running"),
                &tr!("Its service has to run before this computer can connect."),
                Tone::Neutral,
            ))
            .child(row().child(start))
    }

    fn log_in(&mut self, work: &Work, admin: &mut Admin, state: &State) -> Element {
        if self.login.is_some() {
            let page = text(&state.status, "AuthURL").to_owned();
            let open = btn(&tr!("Open the page again"), Variant::Outline, Size::Md)
                .id("ts-open-login")
                .disabled(page.is_empty());
            if open.clicked() {
                open_page(work, &page);
            }
            return column()
                .gap(16.0)
                .child(callout(
                    &tr!("Log in in your browser"),
                    &if page.is_empty() {
                        tr!("The page opens in a moment…")
                    } else {
                        tr!("This page goes on by itself once you have.")
                    },
                    Tone::Accent,
                ))
                .child(row().child(open));
        }
        let log_in = btn(&tr!("Log in"), Variant::Primary, Size::Md).id("ts-login");
        if log_in.clicked() && self.applying.is_none() {
            self.notice = None;
            let user = std::env::var("USER").unwrap_or_default();
            if work.simulated() {
                self.notice = Some((Tone::Success, tr!("Simulated: logging in")));
            } else if text(&state.prefs, "OperatorUser") == user {
                self.start_login(work);
            } else {
                self.to_log_in = true;
                let what = tr!("Let you control Tailscale without a password from now on.");
                self.applying = Some(admin.ask(what, move |sudo| {
                    sudo.run(
                        "/usr/bin/tailscale",
                        &["set", &format!("--operator={user}")],
                    )?;
                    Ok(String::new())
                }));
            }
        }
        self.server.placeholder = tr!("Tailscale's own");
        column()
            .gap(24.0)
            .child(settings_section(
                &tr!("Set up Tailscale"),
                &tr!("Your devices reach each other from anywhere, as if they were on one network."),
                vec![
                    settings_row(
                        &tr!("1. Log in"),
                        &tr!("With an account you have, such as Google, Microsoft, GitHub or Apple. It opens your browser."),
                        log_in,
                    ),
                    settings_row(
                        &tr!("2. Do the same on your other devices"),
                        &tr!("Install Tailscale there and log in with the same account. They then show up here."),
                        muted(""),
                    ),
                ],
            ))
            .child(settings_section(
                &tr!("Another server"),
                &tr!("Only for a network that runs its own, such as with Headscale."),
                vec![settings_row(
                    &tr!("Address"),
                    &tr!("Before you log in."),
                    text_field(&mut self.server).width(240.0),
                )],
            ))
    }

    fn connection(&mut self, cx: &mut Cx, work: &Work, state: &State) -> Element {
        let was = flag(&state.prefs, "WantRunning");
        let mut on = was;
        let toggle = switch("ts-connect", &mut on);
        if on != was {
            let (verb, doing) = if on {
                ("up", tr!("Connecting…"))
            } else {
                ("down", tr!("Disconnecting…"))
            };
            self.run(work, &doing, move || {
                tailscale(&[verb]).map(|_| String::new())
            });
        }
        let (word, tone) = match state.backend() {
            "Running" => (tr!("Connected"), Tone::Success),
            "Starting" => (tr!("Connecting"), Tone::Accent),
            _ => (tr!("Off"), Tone::Neutral),
        };
        let own = state.status.get("Self").cloned().unwrap_or_default();
        let this = device(&own, None);
        let mut rows = vec![settings_row(
            &tr!("Tailscale"),
            text(&state.status, "CurrentTailnet.Name"),
            row()
                .gap(12.0)
                .align_center()
                .child(badge(&word, tone))
                .child(toggle),
        )];
        if !this.address.is_empty() {
            let copy = btn(&tr!("Copy address"), Variant::Outline, Size::Sm).id("ts-copy-own");
            if copy.clicked() {
                cx.set_clipboard(this.address.as_str());
            }
            let about = format!("{} · {}", this.name, this.address);
            rows.push(settings_row(&tr!("This computer"), &about, copy));
        }
        settings_section(&tr!("Connection"), "", rows)
    }

    fn devices(&mut self, cx: &mut Cx, work: &Work, state: &State) -> Element {
        let mut rows = Vec::new();
        for device in state.devices().iter().filter(|d| d.place.is_none()) {
            let hint = if device.online || device.last_seen.is_empty() {
                format!("{} · {}", device.address, device.os)
            } else {
                tr!(
                    "{address} · {os} · last seen {last_seen}",
                    address = device.address,
                    os = device.os,
                    last_seen = device.last_seen
                )
            };
            let copy = btn(&tr!("Copy address"), Variant::Ghost, Size::Sm).id(format!(
                "ts-copy {}",
                device.name
            )
            .as_str());
            if copy.clicked() {
                cx.set_clipboard(device.address.as_str());
            }
            let mut control = row().gap(8.0).align_center().child(copy);
            if device.own && device.online {
                let send = btn(&tr!("Send a file"), Variant::Outline, Size::Sm).id(format!(
                    "ts-send {}",
                    device.name
                )
                .as_str());
                if send.clicked() && self.sending.is_none() && !work.simulated() {
                    let dialog = cx.open_dialog(FileDialog {
                        kind: FileDialogKind::OpenFile,
                        title: tr!("Send a file to {name}", name = device.name),
                        accept_label: tr!("Send"),
                        ..Default::default()
                    });
                    self.sending = Some((device.address.clone(), dialog));
                }
                control = control.child(send);
            }
            let (word, tone) = if device.online {
                (tr!("Online"), Tone::Success)
            } else {
                (tr!("Offline"), Tone::Neutral)
            };
            rows.push(settings_row(
                &device.name,
                &hint,
                control.child(badge(&word, tone)),
            ));
        }
        if rows.is_empty() {
            rows.push(settings_row(
                &tr!("No other devices"),
                &tr!("Install Tailscale on them and log in with the same account."),
                muted(""),
            ));
        }
        let get = btn(&tr!("Get them"), Variant::Outline, Size::Sm).id("ts-get");
        if get.clicked() {
            self.run(work, "Getting the files…", || {
                let home = std::env::var("HOME").map_err(|_| "HOME is unset")?;
                let folder = format!("{home}/Downloads");
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                tailscale(&["file", "get", "--conflict=rename", &folder])?;
                Ok(tr!("What was sent to this computer is in Downloads."))
            });
        }
        let hint = tr!("Files wait here until you get them, into Downloads.");
        rows.push(settings_row(&tr!("Received files"), &hint, get));
        settings_section(
            &tr!("Devices"),
            &tr!("Reach them by name or address."),
            rows,
        )
    }

    fn poll_file(&mut self, work: &Work) {
        let Some((address, dialog)) = &mut self.sending else {
            return;
        };
        let Some(answer) = dialog.poll() else {
            return;
        };
        let address = address.clone();
        self.sending = None;
        if let Ok(Some(paths)) = answer
            && let Some(path) = paths.into_iter().next()
        {
            self.run(work, "Sending the file…", move || {
                let file = path.to_string_lossy();
                tailscale(&["file", "cp", "--", &file, &format!("{address}:")])?;
                Ok(tr!("The file is sent."))
            });
        }
    }

    fn exit(&mut self, work: &Work, state: &State) -> Element {
        let nodes: Vec<Device> = state
            .devices()
            .into_iter()
            .filter(|d| d.exit_node)
            .collect();
        if nodes.is_empty() {
            return settings_section(
                &tr!("Exit node"),
                "",
                vec![settings_row(
                    &tr!("None of your devices is one"),
                    &tr!(
                        "An exit node takes all your internet traffic, for safe use of a strange network. Any computer of yours can offer to be it."
                    ),
                    muted(""),
                )],
            );
        }
        let used = state.exit_node();
        let mut names = vec![tr!("None")];
        names.extend(nodes.iter().map(|node| match &node.place {
            Some(place) => format!("{place} ({})", node.name),
            None => node.name.clone(),
        }));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let place = nodes.iter().position(|node| node.address == used);
        let mut index = place.map_or(0, |place| place + 1);
        let menu = select_scrolling(
            "ts-exit",
            &names,
            &mut index,
            &mut self.exit_open,
            MENU_ROWS,
        )
        .width(220.0);
        if menu.changed() {
            let node = index.checked_sub(1).and_then(|i| nodes.get(i));
            let address = node.map_or("", |node| node.address.as_str());
            self.set(
                work,
                &tr!("Changing the exit node…"),
                format!("--exit-node={address}"),
            );
        }
        let mut rows = vec![settings_row(
            &tr!("Send all traffic through"),
            &tr!("Websites then see that device's connection."),
            menu,
        )];
        if !used.is_empty() {
            rows.push(self.preference(
                work,
                state,
                "ExitNodeAllowLANAccess",
                "exit-node-allow-lan-access",
                &tr!("Still reach the local network"),
                &tr!("Such as printers near you."),
            ));
        }
        settings_section(&tr!("Exit node"), "", rows)
    }

    /// A switch for one of Tailscale's settings, by its name in the state and as an option.
    fn preference(
        &mut self,
        work: &Work,
        state: &State,
        key: &str,
        option: &str,
        title: &str,
        hint: &str,
    ) -> Element {
        let was = flag(&state.prefs, key);
        let mut on = was;
        let toggle = switch(&format!("ts-{option}"), &mut on);
        if on != was {
            self.set(work, &tr!("Saving…"), format!("--{option}={on}"));
        }
        settings_row(title, hint, toggle)
    }

    fn rules(&mut self, work: &Work, state: &State) -> Element {
        let rows = [
            (
                "CorpDNS",
                "accept-dns",
                tr!("Find devices by name"),
                tr!("Uses the DNS settings of your Tailscale network."),
            ),
            (
                "RouteAll",
                "accept-routes",
                tr!("Use shared networks"),
                tr!("Reaches the networks that other devices share."),
            ),
            (
                "ShieldsUp",
                "shields-up",
                tr!("Block incoming connections"),
                tr!("Other devices can't reach this computer. It still reaches them."),
            ),
            (
                "RunSSH",
                "ssh",
                tr!("Let your devices log in with SSH"),
                tr!("Tailscale checks who it is, so it needs no keys or password."),
            ),
        ]
        .into_iter()
        .map(|(key, option, title, hint)| self.preference(work, state, key, option, &title, &hint))
        .collect();
        settings_section(&tr!("This computer"), "", rows)
    }

    fn sharing(&mut self, work: &Work, admin: &mut Admin, state: &State) -> Element {
        let now = state.routes().join(", ");
        if self.networks_read.as_ref() != Some(&now) {
            self.networks.set_text(&now);
            self.networks_read = Some(now.clone());
        }
        let was = state.offers_exit();
        let mut exit = was;
        let toggle = switch("ts-offer-exit", &mut exit);
        let input = text_field(&mut self.networks).width(200.0);
        let typed = networks(&self.networks.text);
        let changed = typed.as_ref().is_ok_and(|typed| typed.join(", ") != now);
        let save = btn(&tr!("Save"), Variant::Outline, Size::Sm)
            .id("ts-share")
            .disabled(!changed);
        if (exit != was || (save.clicked() && changed)) && self.applying.is_none() {
            let shared = if exit == was {
                typed.clone().unwrap_or_default()
            } else {
                state.routes()
            };
            self.to_log_in = false;
            self.notice = None;
            let what = tr!("Change what this computer passes on for your other devices.");
            self.applying = Some(admin.ask(what, move |sudo| share(sudo, exit, &shared)));
        }
        let devices = btn(&tr!("Open"), Variant::Outline, Size::Sm).id("ts-admin");
        if devices.clicked() {
            open_page(work, DEVICES);
        }
        let hint = match &typed {
            Err(wrong) => wrong.as_str(),
            Ok(_) => &tr!("So that they reach what can't run Tailscale, such as a printer."),
        };
        settings_section(
            &tr!("For your other devices"),
            &tr!("Each has to be allowed once on Tailscale's page of devices."),
            vec![
                settings_row(
                    &tr!("Be an exit node"),
                    &tr!("Your other devices can send their internet traffic through this one."),
                    toggle,
                ),
                settings_row(
                    &tr!("Share networks"),
                    hint,
                    row().gap(8.0).align_center().child(input).child(save),
                ),
                settings_row(
                    &tr!("Tailscale's page of devices"),
                    &tr!("In your browser."),
                    devices,
                ),
            ],
        )
    }

    fn account(&mut self, work: &Work, state: &State) -> Element {
        let out = btn(&tr!("Log out"), Variant::Outline, Size::Sm).id("ts-logout");
        if out.clicked() {
            self.run(work, "Logging out…", || {
                tailscale(&["logout"]).map(|_| String::new())
            });
        }
        let expires = text(&state.status, "Self.KeyExpiry").get(..10);
        let hint = match expires {
            Some(day) => tr!("You have to log in again on {day}.", day = day),
            None => tr!("This computer stays logged in."),
        };
        settings_section(
            &tr!("Account"),
            "",
            vec![settings_row(&tr!("Log out"), &hint, out)],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_names_the_devices_and_what_is_shared() {
        let mut state = State::sample();
        let devices = state.devices();
        assert_eq!(devices[0].name, "laptop");
        assert!(devices[0].online && devices[0].exit_node && devices[0].own);
        assert_eq!(devices[1].last_seen, "2026-12-20");
        assert_eq!(state.exit_node(), "");
        assert!(!state.offers_exit());
        let routes = ["10.0.0.0/24", "0.0.0.0/0", "::/0"]
            .map(JsonValue::from)
            .to_vec();
        crate::json::put(&mut state.prefs, "AdvertiseRoutes", routes.into());
        assert!(state.offers_exit());
        assert_eq!(state.routes(), ["10.0.0.0/24"]);
    }

    #[test]
    fn a_computer_that_is_not_logged_in_has_no_devices() {
        let status = r#"{"BackendState":"NeedsLogin","AuthURL":"","TailscaleIPs":null,"Self":{"DNSName":"","TailscaleIPs":null},"Peer":null,"Health":["Tailscale is stopped."]}"#;
        let state = State {
            status: JsonValue::parse(status).expect("json"),
            prefs: JsonValue::parse(r#"{"AdvertiseRoutes":null}"#).expect("json"),
        };
        assert_eq!(state.backend(), "NeedsLogin");
        assert!(state.devices().is_empty() && state.routes().is_empty());
    }

    #[test]
    fn networks_are_checked() {
        assert_eq!(networks(" 10.0.0.0/24 , fd00::/64,").expect("two").len(), 2);
        assert_eq!(networks("").expect("none").len(), 0);
        for wrong in ["10.0.0.0", "10.0.0/24", "10.0.0.0/33", "0.0.0.0/0", "--x/1"] {
            assert!(networks(wrong).is_err(), "{wrong}");
        }
    }
}
