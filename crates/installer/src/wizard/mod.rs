//! The setup wizard: the owner's choices page by page, then the installation. This file holds the
//! choices and how the pages follow each other; `pages.rs` draws them.

mod pages;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use g1::ui::{
    Action, AppOptions, Cx, Element, TextField, Theme, View, WindowOptions, run as run_window,
};
use g1::uic::{ornate, tr};

use crate::config::{
    Channel, Config, Encryption, Gpu, KEYBOARDS, Keyboard, Loader, PassphraseProblem, taken_user,
    valid_hostname, valid_user,
};
use crate::install::Progress;
use crate::machine::{Disk, Firmware, Machine, Security, Wifi, Windows};
use crate::plan::{PACKAGES_FROM, PACKAGES_TO};
use tess_ui::{Appearance, Packages};

const BACK: Action = Action::new(1);
const CLOSE_MENU: Action = Action::new(2);
/// Lines of the installation log that are kept.
pub(crate) const LOG: usize = 200;

pub(crate) const LOCALES: &[(&str, &str)] = &[
    ("English (United States)", "en_US.UTF-8"),
    ("English (United Kingdom)", "en_GB.UTF-8"),
    ("Dansk", "da_DK.UTF-8"),
    ("Deutsch (Deutschland)", "de_DE.UTF-8"),
    ("Deutsch (Schweiz)", "de_CH.UTF-8"),
    ("Español (España)", "es_ES.UTF-8"),
    ("Français (France)", "fr_FR.UTF-8"),
    ("Français (Belgique)", "fr_BE.UTF-8"),
    ("Italiano", "it_IT.UTF-8"),
    ("Nederlands (Nederland)", "nl_NL.UTF-8"),
    ("Nederlands (België)", "nl_BE.UTF-8"),
    ("Norsk", "nb_NO.UTF-8"),
    ("Polski", "pl_PL.UTF-8"),
    ("Português (Brasil)", "pt_BR.UTF-8"),
    ("Português (Portugal)", "pt_PT.UTF-8"),
    ("Suomi", "fi_FI.UTF-8"),
    ("Svenska", "sv_SE.UTF-8"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Appearance,
    Keyboard,
    Region,
    Network,
    Disk,
    Loader,
    Encryption,
    Account,
    Drivers,
    Updates,
    Review,
    Installing,
    Done,
    Failed,
}

/// The pages the owner walks through.
const STEPS: [Page; 11] = [
    Page::Keyboard,
    Page::Appearance,
    Page::Region,
    Page::Network,
    Page::Disk,
    Page::Loader,
    Page::Encryption,
    Page::Account,
    Page::Drivers,
    Page::Updates,
    Page::Review,
];

#[derive(Debug)]
enum NetworkEvent {
    Scanned(Result<Vec<Wifi>, String>),
    Joined(Result<(), String>),
}

#[derive(Debug, Default)]
struct Install {
    events: Option<Receiver<Progress>>,
    stage: &'static str,
    percent: u8,
    packages: Packages,
    log: VecDeque<String>,
    error: String,
}

pub(crate) struct Wizard {
    machine: Machine,
    page: Page,
    appearance: Appearance,
    palettes_open: bool,
    keyboard: usize,
    /// What `set_keyboard` was last given.
    applied: Option<usize>,
    keyboard_error: String,
    try_typing: TextField,
    locale: usize,
    timezones: Vec<Zone>,
    /// None until the owner picks one, so that nobody ends up with a clock they did not choose.
    timezone: Option<String>,
    timezone_search: TextField,
    online: bool,
    networks: Vec<Wifi>,
    scanned: bool,
    network: Option<String>,
    network_password: TextField,
    network_job: Option<Receiver<NetworkEvent>>,
    joining: bool,
    network_error: String,
    disks: Vec<Disk>,
    disk_error: String,
    disk: Option<String>,
    /// Erase what of Windows is on the chosen disk.
    erase_windows: bool,
    firmware: Firmware,
    loader: Loader,
    tpm: bool,
    encryption: Encryption,
    passphrase: TextField,
    passphrase_again: TextField,
    user: TextField,
    hostname: TextField,
    password: TextField,
    password_again: TextField,
    show_secrets: bool,
    one_password: bool,
    gpus: [bool; 5],
    channel: Channel,
    confirming: bool,
    menu_open: bool,
    /// What the last choice in the menu came to, shown on the page it was made on.
    notice: String,
    /// The height of the page area in the last frame, to centre a page in it.
    view_height: f32,
    install: Install,
}

/// Opens the wizard and returns when it is closed.
pub(crate) fn run(machine: Machine) -> Result<(), String> {
    tess_ui::i18n::init();
    let mut wizard = Wizard::new(machine);
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("TessOS Setup"),
            size: (1100, 760),
            ..WindowOptions::default()
        },
        theme: Theme::dark(),
        ..AppOptions::default()
    };
    run_window(&mut wizard, options).map_err(|e| format!("can't show the wizard: {e}"))
}

impl Wizard {
    pub(crate) fn new(machine: Machine) -> Wizard {
        let detected = machine.gpus();
        Wizard {
            page: Page::Keyboard,
            appearance: Appearance::default(),
            palettes_open: false,
            keyboard: machine.keyboard().unwrap_or_default(),
            applied: None,
            keyboard_error: String::new(),
            try_typing: TextField::default(),
            locale: 0,
            timezones: timezones(),
            timezone: None,
            timezone_search: TextField::default(),
            online: false,
            networks: Vec::new(),
            scanned: false,
            network: None,
            network_password: TextField::default().with_secret(),
            network_job: None,
            joining: false,
            network_error: String::new(),
            disks: Vec::new(),
            disk_error: String::new(),
            disk: None,
            erase_windows: false,
            firmware: machine.firmware(),
            loader: Loader::default(),
            tpm: false,
            encryption: Encryption::default(),
            passphrase: TextField::default().with_secret(),
            passphrase_again: TextField::default().with_secret(),
            user: TextField::default().with_placeholder("alex"),
            hostname: TextField::new("tessos"),
            password: TextField::default().with_secret(),
            password_again: TextField::default().with_secret(),
            show_secrets: false,
            one_password: false,
            gpus: Gpu::ALL.map(|gpu| detected.contains(&gpu)),
            channel: machine.channel(),
            confirming: false,
            menu_open: false,
            notice: String::new(),
            view_height: 0.0,
            install: Install::default(),
            machine,
        }
    }

    fn keyboard(&self) -> &'static Keyboard {
        KEYBOARDS.get(self.keyboard).unwrap_or(&KEYBOARDS[0])
    }

    fn reset_passphrase(&mut self) {
        self.passphrase.set_text("");
        self.passphrase_again.set_text("");
        self.one_password = false;
        self.show_secrets = false;
    }

    fn set_encryption(&mut self, mode: Encryption) {
        if self.encryption != mode {
            self.encryption = mode;
            self.reset_passphrase();
        }
    }

    /// Only GRUB can open the disk itself, which full encryption takes.
    fn set_loader(&mut self, loader: Loader) {
        if self.loader == loader {
            return;
        }
        self.loader = loader;
        if loader == Loader::Signed && self.encryption == Encryption::Full {
            self.set_encryption(Encryption::Partial);
        }
        self.tpm = loader == Loader::Signed && self.firmware.tpm;
    }

    fn set_disk(&mut self, path: &str) {
        if self.disk.as_deref() != Some(path) {
            self.disk = Some(path.into());
            self.erase_windows = false;
        }
    }

    fn typing_keyboard(&self) -> usize {
        if self.page == Page::Encryption && self.encryption == Encryption::Full {
            0
        } else {
            self.keyboard
        }
    }

    fn chosen_disk(&self) -> Option<&Disk> {
        let path = self.disk.as_deref()?;
        self.disks.iter().find(|d| d.path == path && d.usable())
    }

    /// Why the current page can't be left forwards, if it can't.
    fn problem(&self) -> Option<String> {
        let secret = |first: &TextField, again: &TextField| {
            if first.text.is_empty() {
                Some(tr!("Choose one and type it twice."))
            } else if first.text != again.text {
                Some(tr!("The two do not match."))
            } else {
                None
            }
        };
        match self.page {
            Page::Region if self.timezone.is_none() => Some(tr!("Choose a time zone.")),
            Page::Disk => match self.chosen_disk().map(|disk| &disk.windows) {
                None => Some(tr!("Choose a disk.")),
                Some(Windows::Installed) if !self.erase_windows => {
                    Some(tr!("Windows is on this disk. Tick the box to erase it."))
                }
                _ => None,
            },
            Page::Loader => match self.config().esp {
                Some(esp) if esp.free < self.loader.room() => {
                    Some(tr!("The EFI partition of Windows is too full for this."))
                }
                _ => None,
            },
            Page::Keyboard | Page::Encryption | Page::Account
                if !self.keyboard_error.is_empty() =>
            {
                Some(tr!("Check the keyboard layout."))
            }
            Page::Encryption if self.encryption.enabled() => {
                secret(&self.passphrase, &self.passphrase_again).or_else(|| {
                    self.encryption
                        .passphrase_problem(&self.passphrase.text)
                        .map(|problem| match problem {
                            PassphraseProblem::Empty => tr!("The disk passphrase is empty."),
                            PassphraseProblem::Unprintable => tr!(
                                "Use printable US characters, which every unlock prompt can type."
                            ),
                        })
                })
            }
            Page::Account if !valid_user(&self.user.text) => {
                Some(tr!("The user name is lower case letters, digits, - and _."))
            }
            Page::Account if taken_user(&self.user.text) => {
                Some(tr!("That name is taken by the system. Choose another."))
            }
            Page::Account if !valid_hostname(&self.hostname.text) => {
                Some(tr!("The computer name is letters, digits and dashes."))
            }
            Page::Account if self.one_password => None,
            Page::Account => secret(&self.password, &self.password_again),
            _ => None,
        }
    }

    fn step(&self) -> Option<usize> {
        STEPS.iter().position(|page| *page == self.page)
    }

    fn next(&mut self) {
        if self.problem().is_some() {
            return;
        }
        if let Some(page) = self.step().and_then(|at| STEPS.get(at + 1)) {
            self.enter(*page);
        }
    }

    fn back(&mut self) {
        if self.page == Page::Failed {
            self.enter(Page::Review);
        } else if let Some(page) = self
            .step()
            .and_then(|at| at.checked_sub(1))
            .and_then(|at| STEPS.get(at))
        {
            self.enter(*page);
        }
    }

    fn enter(&mut self, page: Page) {
        self.page = page;
        self.confirming = false;
        self.menu_open = false;
        self.notice.clear();
        match page {
            Page::Network => {
                self.online = self.machine.online();
                if !self.scanned {
                    self.scan();
                }
            }
            Page::Disk => match self.machine.disks() {
                Ok(disks) => {
                    self.disks = disks;
                    self.disk_error.clear();
                }
                Err(e) => self.disk_error = e,
            },
            _ => {}
        }
    }

    fn scan(&mut self) {
        if self.network_job.is_some() {
            return;
        }
        let (send, events) = channel();
        let machine = self.machine.clone();
        std::thread::spawn(move || drop(send.send(NetworkEvent::Scanned(machine.scan()))));
        self.network_job = Some(events);
        self.joining = false;
    }

    fn join(&mut self) {
        let chosen = self.network.as_deref();
        let Some(network) = self
            .networks
            .iter()
            .find(|n| Some(n.name.as_str()) == chosen)
        else {
            return;
        };
        let password = self.network_password.text.clone();
        let short = network.security == Security::Psk && !(8..=63).contains(&password.len());
        if short && !(self.machine.is_simulated() && password == "wrong") {
            self.network_error = tr!("A Wi-Fi password has 8 to 63 characters.");
            return;
        }
        if self.network_job.is_some() || network.security == Security::Other {
            return;
        }
        let (send, events) = channel();
        let (machine, network) = (self.machine.clone(), network.clone());
        std::thread::spawn(move || {
            let joined = machine.connect(&network, &password);
            drop(send.send(NetworkEvent::Joined(joined)));
        });
        self.network_job = Some(events);
        self.joining = true;
        self.network_error.clear();
    }

    fn config(&self) -> Config {
        let gpus = Gpu::ALL.into_iter().zip(self.gpus);
        Config {
            loader: self.loader,
            tpm: self.tpm && self.encryption == Encryption::Partial,
            esp: match self.chosen_disk().map(|disk| &disk.windows) {
                Some(Windows::StartsHere(esp)) if !self.erase_windows => Some(esp.clone()),
                _ => None,
            },
            erase_windows: self.erase_windows,
            encryption: self.encryption,
            disk: self.disk.clone().unwrap_or_default(),
            user: self.user.text.clone(),
            hostname: self.hostname.text.clone(),
            timezone: self.timezone.clone().unwrap_or_default(),
            locale: LOCALES.get(self.locale).unwrap_or(&LOCALES[0]).1.into(),
            keymap: self.keyboard().keymap.into(),
            gpus: gpus.filter_map(|(gpu, on)| on.then_some(gpu)).collect(),
            channel: self.channel,
            appearance: self.appearance,
            ai: None,
            local: None,
            kernel_params: String::new(),
            passphrase: self.passphrase.text.clone(),
            password: if self.one_password {
                self.passphrase.text.clone()
            } else {
                self.password.text.clone()
            },
            autologin: self.one_password,
        }
    }

    fn start_install(&mut self) {
        let (send, events) = channel();
        let (machine, config) = (self.machine.clone(), self.config());
        std::thread::spawn(move || {
            let result = machine.install(&config, &send);
            drop(send.send(Progress::Finished(result)));
        });
        self.install = Install {
            events: Some(events),
            stage: "Preparing",
            ..Install::default()
        };
        self.enter(Page::Installing);
    }

    /// Takes in what the background threads have to say.
    fn poll(&mut self) {
        match self.network_job.as_ref().map(Receiver::try_recv) {
            Some(Ok(NetworkEvent::Scanned(result))) => {
                self.network_job = None;
                self.scanned = true;
                match result {
                    Ok(networks) => self.networks = networks,
                    Err(e) => self.network_error = e,
                }
            }
            Some(Ok(NetworkEvent::Joined(result))) => {
                self.network_job = None;
                match result {
                    Ok(()) => self.online = true,
                    Err(e) => self.network_error = e,
                }
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.network_job = None;
                self.network_error = tr!("the network task stopped");
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        while let Some(events) = &self.install.events {
            match events.try_recv() {
                Ok(Progress::Stage { name, percent }) => {
                    self.install.stage = name;
                    self.install.percent = percent;
                    self.install.packages = Packages::default();
                }
                Ok(Progress::Line(line)) => {
                    if self.install.log.len() == LOG {
                        self.install.log.pop_front();
                    }
                    let shown = line.chars().filter(|c| !c.is_control()).collect();
                    self.install.packages.read(&line);
                    if let Some(percent) = self.install.packages.percent(PACKAGES_FROM, PACKAGES_TO)
                    {
                        self.install.percent = percent;
                    }
                    self.install.log.push_back(shown);
                }
                Ok(Progress::Finished(result)) => self.finish(result),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.finish(Err(tr!("the installation stopped unexpectedly")));
                }
            }
        }
    }

    fn finish(&mut self, result: Result<(), String>) {
        self.install.events = None;
        match result {
            Ok(()) => self.enter(Page::Done),
            Err(e) => {
                self.install.error = e;
                self.enter(Page::Failed);
            }
        }
    }

    fn open_terminal(&mut self) {
        self.menu_open = false;
        self.notice = match self.machine.open_terminal() {
            Ok(()) if self.machine.is_simulated() => {
                tr!("The live system opens a terminal here; the simulation has none.")
            }
            Ok(()) => String::new(),
            Err(e) => e,
        };
    }

    fn apply_keyboard(&mut self) {
        let wanted = self.typing_keyboard();
        if self.applied == Some(wanted) {
            return;
        }
        self.applied = Some(wanted);
        let keyboard = KEYBOARDS.get(wanted).unwrap_or(&KEYBOARDS[0]);
        self.keyboard_error = match self.machine.set_keyboard(keyboard) {
            Ok(()) => String::new(),
            Err(e) => tr!("Can't switch the keyboard layout: {error}", error = e),
        };
    }
}

impl Wizard {
    /// Placeholders in the interface's language.
    fn name_fields(&mut self) {
        self.try_typing.placeholder = tr!("Type here to try the layout");
        self.timezone_search.placeholder = tr!("Search a city or country");
        self.network_password.placeholder = tr!("Wi-Fi password");
        self.passphrase.placeholder = tr!("Disk passphrase");
        self.passphrase_again.placeholder = tr!("Disk passphrase again");
        self.password.placeholder = tr!("Password");
        self.password_again.placeholder = tr!("Password again");
    }
}

impl View for Wizard {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = self.appearance.theme();
        tess_ui::use_theme(cx, theme);
        self.poll();
        self.apply_keyboard();
        self.name_fields();
        if self.network_job.is_some() || self.install.events.is_some() {
            cx.request_redraw_after(Duration::from_millis(50));
        }
        // A cable may be plugged in at any time.
        if self.page == Page::Network && !self.online {
            self.online = self.machine.online();
            cx.request_redraw_after(Duration::from_secs(1));
        }
        let page = self.page;
        let root = ornate(|| self.draw(cx));
        // A click during `draw` may have changed the page or the layout.
        self.apply_keyboard();
        if self.page != page {
            cx.request_redraw();
        }
        root
    }

    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        if action == BACK {
            self.back();
        } else if action == CLOSE_MENU {
            self.menu_open = false;
        }
    }
}

/// A time zone, and the country it is found by.
#[derive(Debug, PartialEq, Eq)]
struct Zone {
    name: String,
    country: String,
}

impl Zone {
    /// Whether `search` is part of its name or its country.
    fn matches(&self, search: &str) -> bool {
        let plain = |text: &str| text.to_lowercase().replace('_', " ");
        let search = plain(search.trim());
        plain(&self.name).contains(&search) || plain(&self.country).contains(&search)
    }
}

/// Every time zone of the running system, `UTC` first.
fn timezones() -> Vec<Zone> {
    let read = |name: &str| {
        std::fs::read_to_string(format!("/usr/share/zoneinfo/{name}")).unwrap_or_default()
    };
    zones(&read("zone.tab"), &read("iso3166.tab"))
}

/// The zones of a `zone.tab`, where each country has its own, unlike in `zone1970.tab`.
fn zones(table: &str, countries: &str) -> Vec<Zone> {
    let countries: BTreeMap<&str, &str> = countries
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let mut zones: Vec<Zone> = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let code = columns.next()?;
            Some(Zone {
                name: columns.nth(1)?.into(),
                country: countries.get(code).copied().unwrap_or_default().into(),
            })
        })
        .collect();
    zones.sort_by(|a, b| a.name.cmp(&b.name));
    let utc = Zone {
        name: "UTC".into(),
        country: String::new(),
    };
    zones.insert(0, utc);
    zones
}
