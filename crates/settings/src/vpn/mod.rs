//! The VPN page: WireGuard through `wg-quick@ID.service` and OpenVPN through
//! `openvpn-client@ID.service`. A polkit rule (`files/tess-vpn.rules`) lets administrators start and
//! stop those without a password; adding, removing and connecting at startup ask for it. The
//! configurations hold keys and only root reads them, so what the page shows of each is in
//! `/etc/tessos/vpn`.

mod import;

use g1::uic::tr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{
    Cx, Element, FileDialog, FileDialogHandle, FileDialogKind, TextField, column, row, spacer,
};
use g1::uic::{
    Size, TextArea, Tone, Variant, badge, btn, callout, muted, settings_row, settings_section,
    text_area, text_field,
};

use crate::admin::{Admin, Outcome, Sudo};
use crate::syncthing::state::bytes;
use crate::view::switch;
use crate::work::{Job, Work};
use import::{Import, Kind, Reach};

const EVERY: Duration = Duration::from_secs(3);
const DIR: &str = "/etc/tessos/vpn";

#[derive(Debug, Clone, PartialEq)]
struct Vpn {
    id: String,
    name: String,
    kind: Kind,
    server: String,
    reach: Reach,
    state: State,
    at_startup: bool,
    /// The bytes that came in and went out, for WireGuard.
    traffic: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Off,
    Connecting,
    On,
    Failed,
}

impl Vpn {
    fn unit(&self) -> String {
        unit(self.kind, &self.id)
    }

    fn sample() -> Vec<Vpn> {
        let vpn = |id: &str, name: &str, kind, server: &str, reach| Vpn {
            id: id.into(),
            name: name.into(),
            kind,
            server: server.into(),
            reach,
            state: State::Off,
            at_startup: false,
            traffic: None,
        };
        let mut home = vpn(
            "home",
            &tr!("Home"),
            Kind::WireGuard,
            "home.example.com:51820",
            Reach::Networks("10.0.0.0/24".into()),
        );
        home.state = State::On;
        home.at_startup = true;
        home.traffic = Some((48_200_000.0, 3_100_000.0));
        let work = vpn(
            "work",
            &tr!("Work"),
            Kind::OpenVpn,
            "vpn.example.org",
            Reach::ServerDecides,
        );
        vec![home, work]
    }

    /// Reads what [`describe`] wrote.
    fn parse(id: &str, text: &str) -> Option<Vpn> {
        let value = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .find(|(name, _)| name.trim() == key)
                .map(|(_, value)| value.trim().to_owned())
        };
        Some(Vpn {
            id: id.into(),
            name: value("name")?,
            kind: match value("kind")?.as_str() {
                "wireguard" => Kind::WireGuard,
                "openvpn" => Kind::OpenVpn,
                _ => return None,
            },
            server: value("server").unwrap_or_default(),
            reach: match value("reach").as_deref() {
                Some("all") => Reach::All,
                None | Some("") => Reach::ServerDecides,
                Some(networks) => Reach::Networks(networks.into()),
            },
            state: State::Off,
            at_startup: false,
            traffic: None,
        })
    }
}

fn unit(kind: Kind, id: &str) -> String {
    match kind {
        Kind::WireGuard => format!("wg-quick@{id}.service"),
        Kind::OpenVpn => format!("openvpn-client@{id}.service"),
    }
}

fn config_file(kind: Kind, id: &str) -> String {
    match kind {
        Kind::WireGuard => format!("/etc/wireguard/{id}.conf"),
        Kind::OpenVpn => format!("/etc/openvpn/client/{id}.conf"),
    }
}

/// What everyone may know about a VPN.
fn describe(name: &str, import: &Import) -> String {
    let line = |text: &str| text.replace(['\n', '\r'], " ");
    let kind = match import.kind {
        Kind::WireGuard => "wireguard",
        Kind::OpenVpn => "openvpn",
    };
    let reach = match &import.reach {
        Reach::All => "all",
        Reach::Networks(networks) => networks,
        Reach::ServerDecides => "",
    };
    format!(
        "name = {}\nkind = {kind}\nserver = {}\nreach = {}\n",
        line(name),
        line(&import.server),
        line(reach)
    )
}

fn read() -> Vec<Vpn> {
    let mut vpns: Vec<Vpn> = std::fs::read_dir(DIR)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let id = path.file_name()?.to_str()?.strip_suffix(".conf")?;
            Vpn::parse(id, &std::fs::read_to_string(&path).ok()?)
        })
        .collect();
    vpns.sort_by_key(|vpn| vpn.name.to_lowercase());
    if vpns.is_empty() {
        return vpns;
    }
    let shown = Command::new("systemctl")
        .args(["show", "-p", "Id,ActiveState,UnitFileState"])
        .args(vpns.iter().map(Vpn::unit))
        .output();
    if let Ok(shown) = shown {
        states(&mut vpns, &String::from_utf8_lossy(&shown.stdout));
    }
    for vpn in &mut vpns {
        if vpn.kind == Kind::WireGuard && vpn.state == State::On {
            let count = |name: &str| {
                let file = format!("/sys/class/net/{}/statistics/{name}", vpn.id);
                std::fs::read_to_string(file).ok()?.trim().parse().ok()
            };
            vpn.traffic = count("rx_bytes").zip(count("tx_bytes"));
        }
    }
    vpns
}

/// Takes the states from `systemctl show`, which has a block of lines for each unit.
fn states(vpns: &mut [Vpn], shown: &str) {
    for block in shown.split("\n\n") {
        let value = |key: &str| {
            let mut lines = block.lines().filter_map(|line| line.split_once('='));
            lines
                .find(|(name, _)| *name == key)
                .map_or("", |(_, value)| value)
        };
        let Some(vpn) = vpns.iter_mut().find(|vpn| vpn.unit() == value("Id")) else {
            continue;
        };
        vpn.state = match value("ActiveState") {
            "active" => State::On,
            "activating" | "reloading" => State::Connecting,
            "failed" => State::Failed,
            _ => State::Off,
        };
        vpn.at_startup = value("UnitFileState") == "enabled";
    }
}

/// Starts or stops a unit, which the polkit rule allows without a password.
fn control(verb: &str, unit: &str) -> Result<(), String> {
    let out = Command::new("systemctl")
        .args(["--no-ask-password", verb, unit])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run systemctl: {e}", e = e))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    if said.contains("uthentication") || said.contains("ccess denied") {
        return Err(tr!("Only administrators can connect a VPN."));
    }
    let log = Command::new("journalctl")
        .args(["-u", unit, "-n", "12", "-o", "cat", "--no-pager"])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    Err(reason(&log).unwrap_or_else(|| said.trim().to_owned()))
}

/// Why a VPN didn't connect, from its log.
fn reason(log: &str) -> Option<String> {
    if log.contains("AUTH_FAILED") {
        return Some(tr!("The server refused the user name or password."));
    }
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| !line.starts_with("[#]") && !line.trim().is_empty())
        // What systemd itself says about the unit.
        .filter(|line| {
            !["Starting ", "Failed to start", "Stopped ", "Stopping "]
                .iter()
                .any(|start| line.starts_with(start))
                && !line.contains(".service: ")
        })
        .collect();
    let last = &lines[lines.len().saturating_sub(3)..];
    (!last.is_empty()).then(|| last.join("\n"))
}

/// Connects `vpn`, after disconnecting the ones that also want all traffic.
fn connect(vpn: &Vpn, others: &[Vpn]) -> Result<(), String> {
    if vpn.reach == Reach::All {
        for other in others {
            let on = matches!(other.state, State::On | State::Connecting);
            if other.id != vpn.id && on && other.reach == Reach::All {
                control("stop", &other.unit())?;
            }
        }
    }
    control("start", &vpn.unit())
}

fn add(
    sudo: &Sudo,
    id: &str,
    name: &str,
    mut import: Import,
    login: Option<(String, String)>,
) -> Outcome {
    let secret = |file: &str, content: &str| {
        let args = ["-D", "-m", "600", "/dev/stdin", file];
        sudo.feed("/usr/bin/install", &args, content)
    };
    if let Some((user, password)) = login {
        secret(
            &format!("/etc/openvpn/client/{id}.auth"),
            &format!("{user}\n{password}\n"),
        )?;
        import
            .config
            .push_str(&format!("auth-user-pass {id}.auth\n"));
    }
    secret(&config_file(import.kind, id), &import.config)?;
    sudo.write_file(&format!("{DIR}/{id}.conf"), &describe(name, &import))?;
    Ok(tr!("Added {name}.", name = name))
}

fn delete(sudo: &Sudo, vpn: &Vpn) -> Outcome {
    sudo.run("/usr/bin/systemctl", &["disable", "--now", &vpn.unit()])?;
    let config = config_file(vpn.kind, &vpn.id);
    let auth = format!("/etc/openvpn/client/{}.auth", vpn.id);
    let shown = format!("{DIR}/{}.conf", vpn.id);
    let mut files = vec!["-f", "--", &config, &shown];
    if vpn.kind == Kind::OpenVpn {
        files.push(&auth);
    }
    sudo.run("/usr/bin/rm", &files)?;
    Ok(tr!("Removed {name}.", name = vpn.name))
}

/// The VPN being added.
struct Adding {
    name: TextField,
    text: TextArea,
    /// Where the chosen file was, for the keys beside it.
    folder: Option<PathBuf>,
    /// The text that was last read, with what came of it.
    read: (String, Result<Import, String>),
    user: TextField,
    password: TextField,
    picking: Option<FileDialogHandle>,
}

impl Adding {
    fn new() -> Adding {
        Adding {
            name: TextField::default(),
            text: TextArea::default(),
            folder: None,
            read: (String::new(), Err(String::new())),
            user: TextField::default(),
            password: TextField::default().with_secret(),
            picking: None,
        }
    }

    fn take_file(&mut self, path: PathBuf) -> Result<(), String> {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| tr!("can't read {path}: {e}", path = path.display(), e = e))?;
        if self.name.text.is_empty()
            && let Some(name) = path.file_stem()
        {
            self.name.set_text(name.to_string_lossy().into_owned());
        }
        self.text.set_text(&text);
        self.folder = path.parent().map(PathBuf::from);
        self.read = (text, Err(String::new()));
        self.look();
        Ok(())
    }

    fn look(&mut self) {
        let text = self.text.text.clone();
        self.read = (text.clone(), import::read(&text, self.folder.as_deref()));
    }

    /// Why it can't be added.
    fn problem(&self) -> Option<String> {
        if self.name.text.trim().is_empty() {
            return Some(tr!("Give it a name."));
        }
        let import = match &self.read.1 {
            Ok(import) => import,
            // Said above the button already.
            Err(_) => return Some(String::new()),
        };
        (import.login && (self.user.text.is_empty() || self.password.text.is_empty()))
            .then(|| tr!("Enter the user name and password."))
    }
}

pub(crate) struct VpnPage {
    vpns: Option<Vec<Vpn>>,
    reading: Option<Receiver<Vec<Vpn>>>,
    read_at: Option<Instant>,
    action: Option<Receiver<Result<(), String>>>,
    doing: String,
    /// The unit that is being connected, to stop it on the owner's word.
    connecting: Option<String>,
    applying: Option<Receiver<Outcome>>,
    notice: Option<(Tone, String)>,
    adding: Option<Adding>,
}

impl VpnPage {
    pub(crate) fn new() -> VpnPage {
        VpnPage {
            vpns: None,
            reading: None,
            read_at: None,
            action: None,
            doing: String::new(),
            connecting: None,
            applying: None,
            notice: None,
            adding: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.vpns.get_or_insert_with(Vpn::sample);
        } else if self.reading.is_none() {
            self.read_at = Some(Instant::now());
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(vpns) = self.reading.poll() {
            self.vpns = Some(vpns);
        }
        if let Some(outcome) = self.action.poll() {
            // Stopping it makes the start fail, which is no news.
            let cancelled = self.connecting.take().is_none() && self.doing.is_empty();
            self.doing.clear();
            self.notice = match outcome {
                Err(error) if !cancelled => Some((Tone::Danger, error)),
                _ => None,
            };
            self.reading = None;
            self.refresh(work);
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Ok(outcome)) => {
                self.applying = None;
                self.notice = Some(match outcome {
                    Ok(said) => {
                        self.adding = None;
                        (Tone::Success, said)
                    }
                    Err(error) => (Tone::Danger, error),
                });
                self.reading = None;
                self.refresh(work);
            }
        }
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.refresh(work);
        }
        cx.request_redraw_after(EVERY);
        let mut page = column().gap(24.0);
        if self.action.is_some() {
            let mut bar = row().gap(12.0).align_center().child(muted(&self.doing));
            if let Some(unit) = self.connecting.clone() {
                let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Sm).id("vpn-stop");
                if cancel.clicked() {
                    self.connecting = None;
                    self.doing.clear();
                    drop(work.spawn(move || control("stop", &unit)));
                }
                bar = bar.child(cancel);
            }
            page = page.child(bar);
        } else if let Some((tone, said)) = &self.notice {
            let title = if *tone == Tone::Danger {
                tr!("That didn't work")
            } else {
                tr!("Done")
            };
            page = page.child(callout(&title, said, *tone));
        }
        if self.adding.is_some() {
            return page.child(self.add_form(cx, work, admin));
        }
        let Some(vpns) = self.vpns.clone() else {
            return page.child(muted(&tr!("Reading the VPNs…")));
        };
        let mut rows = Vec::new();
        for vpn in &vpns {
            rows.push(self.row(work, vpn, &vpns));
            rows.push(self.more(work, admin, vpn));
        }
        if rows.is_empty() {
            rows.push(settings_row(
                &tr!("No VPNs"),
                &tr!("Add the configuration that your work, school, provider or router gave you."),
                muted(""),
            ));
        }
        let add = btn(&tr!("Add a VPN"), Variant::Primary, Size::Sm).id("vpn-add");
        if add.clicked() {
            self.adding = Some(Adding::new());
            self.notice = None;
        }
        page.child(settings_section(&tr!("Your VPNs"), "", rows))
            .child(row().child(add))
            .child(muted(
                &tr!("To reach your own devices from anywhere without a server, add the Tailscale plugin."),
            ))
    }

    fn row(&mut self, work: &Work, vpn: &Vpn, all: &[Vpn]) -> Element {
        let (word, tone) = match (vpn.state, vpn.traffic) {
            // WireGuard has no connection of its own: only a lack of answers shows a problem.
            (State::On, Some((0.0, sent))) if sent > 0.0 => (tr!("No answer yet"), Tone::Warning),
            (State::On, _) => (tr!("Connected"), Tone::Success),
            (State::Connecting, _) => (tr!("Connecting"), Tone::Accent),
            (State::Failed, _) => (tr!("Failed"), Tone::Danger),
            (State::Off, _) => (tr!("Off"), Tone::Neutral),
        };
        let mut hint = format!("{} · {}", vpn.kind.name(), vpn.server);
        if let Some((received, sent)) = vpn.traffic {
            hint.push_str(&format!(" · {} down, {} up", bytes(received), bytes(sent)));
        }
        let was = matches!(vpn.state, State::On | State::Connecting);
        let mut on = was;
        let toggle = switch(&format!("vpn-switch {}", vpn.id), &mut on);
        if on != was && self.action.is_none() {
            self.notice = None;
            if work.simulated() {
                self.change(&vpn.id, |vpn| {
                    vpn.state = if on { State::On } else { State::Off };
                    vpn.traffic = None;
                });
            } else if on {
                let (vpn, all) = (vpn.clone(), all.to_vec());
                self.doing = tr!("Connecting {name}…", name = vpn.name);
                self.connecting = Some(vpn.unit());
                self.action = Some(work.spawn(move || connect(&vpn, &all)));
            } else {
                let unit = vpn.unit();
                self.doing = tr!("Disconnecting {name}…", name = vpn.name);
                self.action = Some(work.spawn(move || control("stop", &unit)));
            }
        }
        let control = row()
            .gap(12.0)
            .align_center()
            .child(badge(&word, tone))
            .child(toggle);
        settings_row(&vpn.name, &hint, control)
    }

    /// The second row of a VPN: what goes through it, connecting at startup, and removing it.
    fn more(&mut self, work: &Work, admin: &mut Admin, vpn: &Vpn) -> Element {
        let mut on = vpn.at_startup;
        let toggle = switch(&format!("vpn-startup {}", vpn.id), &mut on);
        let remove =
            btn(&tr!("Remove"), Variant::Ghost, Size::Sm)
                .id(format!("vpn-remove {}", vpn.id).as_str());
        let free = self.applying.is_none();
        if on != vpn.at_startup && free {
            let (verb, what) = if on {
                (
                    "enable",
                    tr!("Connect {name} when the computer starts.", name = vpn.name),
                )
            } else {
                (
                    "disable",
                    tr!("Stop connecting {name} at startup.", name = vpn.name),
                )
            };
            let unit = vpn.unit();
            self.applying = Some(admin.ask(what, move |sudo| {
                sudo.run("/usr/bin/systemctl", &[verb, &unit])?;
                Ok(tr!("Saved."))
            }));
            if work.simulated() {
                self.change(&vpn.id, |vpn| vpn.at_startup = on);
            }
        }
        if remove.clicked() && free {
            let what = tr!("Remove {name} with its keys.", name = vpn.name);
            let gone = vpn.clone();
            self.applying = Some(admin.ask(what, move |sudo| delete(sudo, &gone)));
        }
        let reach = match &vpn.reach {
            Reach::All => tr!("All traffic goes through it."),
            Reach::Networks(networks) => tr!("Only for {networks}.", networks = networks),
            Reach::ServerDecides => tr!("The server decides what goes through it."),
        };
        row()
            .padding_xy(16.0, 10.0)
            .gap(12.0)
            .align_center()
            .child(muted(&reach).shrink(1.0))
            .child(spacer())
            .child(muted(&tr!("At startup")))
            .child(toggle)
            .child(remove)
    }

    fn change(&mut self, id: &str, edit: impl FnOnce(&mut Vpn)) {
        let vpns = self.vpns.iter_mut().flatten();
        if let Some(vpn) = vpns.into_iter().find(|vpn| vpn.id == id) {
            edit(vpn);
        }
    }

    fn add_form(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        let Some(adding) = &mut self.adding else {
            return column();
        };
        if let Some(answer) = adding.picking.as_mut().and_then(FileDialogHandle::poll) {
            adding.picking = None;
            if let Ok(Some(paths)) = answer
                && let Some(path) = paths.into_iter().next()
                && let Err(error) = adding.take_file(path)
            {
                self.notice = Some((Tone::Danger, error));
            }
        }
        let choose = btn(&tr!("Choose a file"), Variant::Outline, Size::Sm).id("vpn-file");
        if choose.clicked() && adding.picking.is_none() && !work.simulated() {
            adding.picking = Some(cx.open_dialog(FileDialog {
                kind: FileDialogKind::OpenFile,
                title: tr!("Choose a VPN configuration"),
                accept_label: tr!("Choose"),
                ..Default::default()
            }));
        }
        adding.name.placeholder = tr!("Work");
        let name = text_field(&mut adding.name).width(220.0);
        let text = text_area(&mut adding.text, 200.0);
        if adding.text.text != adding.read.0 {
            adding.look();
        }
        let mut page = column()
            .gap(20.0)
            .child(settings_section(
                &tr!("Add a VPN"),
                &tr!("For WireGuard (.conf) and OpenVPN (.ovpn)."),
                vec![
                    settings_row(&tr!("Name"), &tr!("What you call it."), name),
                    settings_row(
                        &tr!("Configuration"),
                        &tr!("Choose the file, or paste its text below."),
                        choose,
                    ),
                ],
            ))
            .child(text);
        match &adding.read.1 {
            Err(_) if adding.text.text.trim().is_empty() => {}
            Err(error) => {
                page = page.child(callout(&tr!("It can't be used"), error, Tone::Warning))
            }
            Ok(import) => {
                let reach = match &import.reach {
                    Reach::All => tr!("all traffic goes through it"),
                    Reach::Networks(networks) => tr!("only for {networks}", networks = networks),
                    Reach::ServerDecides => tr!("the server decides what goes through it"),
                };
                let about = tr!(
                    "{kind} to {server}, {reach}.",
                    kind = import.kind.name(),
                    server = import.server,
                    reach = reach
                );
                page = page.child(callout(&tr!("Ready to add"), &about, Tone::Success));
                if !import.dropped.is_empty() {
                    let about = tr!(
                        "Only settings that are known to be safe are kept, as a VPN runs as the administrator:\n{lines}",
                        lines = import.dropped.join("\n")
                    );
                    page = page.child(callout(
                        &tr!("Some lines are left out"),
                        &about,
                        Tone::Warning,
                    ));
                }
                if import.login {
                    let rows = vec![
                        settings_row(
                            &tr!("User name"),
                            "",
                            text_field(&mut adding.user).width(220.0),
                        ),
                        settings_row(
                            &tr!("Password"),
                            "",
                            text_field(&mut adding.password).width(220.0),
                        ),
                    ];
                    let about = tr!("Kept in a file that only the administrator can read.");
                    page = page.child(settings_section(&tr!("Login"), &about, rows));
                }
            }
        }
        let problem = adding.problem();
        let save = btn(&tr!("Add"), Variant::Primary, Size::Md)
            .id("vpn-save")
            .disabled(problem.is_some());
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("vpn-cancel");
        if save.clicked()
            && problem.is_none()
            && self.applying.is_none()
            && let Ok(import) = &adding.read.1
        {
            let known = self.vpns.clone().unwrap_or_default();
            let name = adding.name.text.trim().to_owned();
            let id = import::id(&name, |id| {
                known.iter().any(|vpn| vpn.id == id)
                    || PathBuf::from(format!("/sys/class/net/{id}")).exists()
            });
            let login = import
                .login
                .then(|| (adding.user.text.clone(), adding.password.text.clone()));
            let import = import.clone();
            let what = tr!("Add the VPN {name}.", name = name);
            self.applying = Some(admin.ask(what, move |sudo| add(sudo, &id, &name, import, login)));
        }
        let cancelled = cancel.clicked();
        let mut foot = row().gap(8.0).align_center().child(save).child(cancel);
        if let Some(problem) = problem {
            foot = foot.child(muted(&problem).shrink(1.0));
        }
        if cancelled {
            self.adding = None;
            self.notice = None;
        }
        page.child(foot)
    }

    #[cfg(test)]
    pub(crate) fn connected(&self, id: &str) -> bool {
        let mut vpns = self.vpns.iter().flatten();
        vpns.any(|vpn| vpn.id == id && vpn.state == State::On)
    }

    #[cfg(test)]
    pub(crate) fn type_in(&mut self, name: &str, config: &str) {
        let adding = self.adding.as_mut().expect("the form is open");
        adding.name.set_text(name);
        adding.text.set_text(config);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_reads_back() {
        let import = import::read(
            "[Interface]\nPrivateKey=a\n[Peer]\nPublicKey=b\nEndpoint=h:1\nAllowedIPs=10.0.0.0/8",
            None,
        )
        .expect("valid");
        let vpn = Vpn::parse("my-work", &describe("My\nWork", &import)).expect("read");
        assert_eq!((vpn.name.as_str(), vpn.server.as_str()), ("My Work", "h:1"));
        assert_eq!(vpn.reach, Reach::Networks("10.0.0.0/8".into()));
        assert_eq!(vpn.unit(), "wg-quick@my-work.service");
        assert!(!describe("x", &import).contains("PrivateKey"));
    }

    #[test]
    fn states_come_from_systemctl() {
        let mut vpns = Vpn::sample();
        states(
            &mut vpns,
            "Id=wg-quick@home.service\nActiveState=failed\nUnitFileState=disabled\n\nId=openvpn-client@work.service\nActiveState=activating\nUnitFileState=enabled\n",
        );
        assert_eq!((vpns[0].state, vpns[0].at_startup), (State::Failed, false));
        assert_eq!(
            (vpns[1].state, vpns[1].at_startup),
            (State::Connecting, true)
        );
    }

    #[test]
    fn a_failure_is_told_without_the_noise() {
        assert!(
            reason("x\nAUTH: Received control message: AUTH_FAILED\n")
                .expect("said")
                .contains("password")
        );
        let log = "Starting WireGuard...\n[#] ip link add home\nName or service not known: `x:1'\n[#] ip link delete\nwg-quick@home.service: Failed\nFailed to start WireGuard.\n";
        assert_eq!(
            reason(log).as_deref(),
            Some("Name or service not known: `x:1'")
        );
        assert_eq!(reason(""), None);
    }

    #[test]
    fn the_polkit_rule_covers_the_units() {
        let rule = include_str!("../../files/tess-vpn.rules");
        for part in ["wg-quick", "openvpn-client", "manage-units", "wheel"] {
            assert!(rule.contains(part), "{part}");
        }
    }
}
