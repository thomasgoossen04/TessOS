//! The setup wizard: the owner's choices page by page, then the installation. This file holds the
//! choices and how the pages follow each other; `pages.rs` draws them.

mod pages;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use g1::ui::{
    Action, AppOptions, Cx, Element, TextField, Theme, View, WindowOptions, run as run_window,
};
use g1::uic::{apply_theme, ornate};

use crate::config::{Config, Gpu, KEYBOARDS, Keyboard, valid_hostname, valid_user};
use crate::install::Progress;
use crate::machine::{Disk, Machine, Security, Wifi};
use crate::plan::{PACKAGES_FROM, PACKAGES_TO};
use tess_agent::Strata;
use tess_strata::Catalog;
use tess_ui::{Appearance, Packages, Secret};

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

const AI_CHOICES: [(&str, &str); 3] = [
    (
        "A model on this computer",
        "Download it when the new system first starts.",
    ),
    (
        "Strata on another computer",
        "Connect to an existing model server.",
    ),
    ("Decide later", "Install without an AI connection."),
];
const LOCAL: usize = 0;
const STRATA: usize = 1;
/// What the system takes of a disk beside the model, in bytes, with room to work in.
const SYSTEM_ROOM: u64 = 30_000_000_000;

type Models = Result<Catalog, String>;

type Probe = Result<(), &'static str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Welcome,
    Appearance,
    Keyboard,
    Region,
    Network,
    Disk,
    Account,
    Drivers,
    Ai,
    Review,
    Installing,
    Done,
    Failed,
}

/// The pages the owner walks through.
const STEPS: [Page; 10] = [
    Page::Welcome,
    Page::Appearance,
    Page::Keyboard,
    Page::Region,
    Page::Network,
    Page::Disk,
    Page::Account,
    Page::Drivers,
    Page::Ai,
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
    keyboard: usize,
    /// What `set_keyboard` was last given.
    applied: Option<usize>,
    keyboard_error: String,
    try_typing: TextField,
    locale: usize,
    timezones: Vec<String>,
    timezone: String,
    timezone_search: TextField,
    online: bool,
    networks: Vec<Wifi>,
    scanned: bool,
    network: Option<String>,
    network_password: Secret,
    network_job: Option<Receiver<NetworkEvent>>,
    joining: bool,
    network_error: String,
    disks: Vec<Disk>,
    disk_error: String,
    disk: Option<String>,
    passphrase: Secret,
    passphrase_again: Secret,
    user: TextField,
    hostname: TextField,
    password: Secret,
    password_again: Secret,
    show_secrets: bool,
    one_password: bool,
    gpus: [bool; 5],
    ai: usize,
    endpoint: TextField,
    model: TextField,
    catalog: Option<Models>,
    catalog_job: Option<Receiver<Models>>,
    /// The models on offer: the small ones, then what Strata's catalog adds.
    models: Vec<tess_strata::Model>,
    /// The chosen entry of `models`.
    picked: Option<usize>,
    model_search: TextField,
    /// Leaves out the models this computer can't run well.
    only_fitting: bool,
    probe: Option<Receiver<(Strata, Probe)>>,
    tested: Option<(Strata, Probe)>,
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
    tess_ui::avoid_broken_vulkan()?;
    let mut wizard = Wizard::new(machine);
    let options = AppOptions {
        window: WindowOptions {
            title: "TessOS Setup".into(),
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
            page: Page::Welcome,
            appearance: Appearance::default(),
            keyboard: 0,
            applied: None,
            keyboard_error: String::new(),
            try_typing: TextField::default().with_placeholder("Type here to try the layout"),
            locale: 0,
            timezones: timezones(),
            timezone: "UTC".into(),
            timezone_search: TextField::default().with_placeholder("Search a city or region"),
            online: false,
            networks: Vec::new(),
            scanned: false,
            network: None,
            network_password: Secret::new("Wi-Fi password"),
            network_job: None,
            joining: false,
            network_error: String::new(),
            disks: Vec::new(),
            disk_error: String::new(),
            disk: None,
            passphrase: Secret::new("Disk passphrase"),
            passphrase_again: Secret::new("Disk passphrase again"),
            user: TextField::default().with_placeholder("alex"),
            hostname: TextField::new("tessos"),
            password: Secret::new("Password"),
            password_again: Secret::new("Password again"),
            show_secrets: false,
            one_password: false,
            gpus: Gpu::ALL.map(|gpu| detected.contains(&gpu)),
            ai: AI_CHOICES.len() - 1,
            endpoint: TextField::default().with_placeholder("192.168.1.10:8080"),
            model: TextField::default().with_placeholder("Qwen4"),
            catalog: None,
            catalog_job: None,
            models: tess_strata::small_models(),
            picked: default_model(&tess_strata::small_models()),
            model_search: TextField::default().with_placeholder("Search models"),
            only_fitting: true,
            probe: None,
            tested: None,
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

    /// The layout the current page is typed with: GRUB reads the disk passphrase with a US
    /// layout, so it is typed with one.
    fn typing_keyboard(&self) -> usize {
        if self.page == Page::Disk {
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
    fn problem(&self) -> Option<&'static str> {
        let secret = |first: &Secret, again: &Secret| {
            if first.value().is_empty() {
                Some("Choose one and type it twice.")
            } else if first.value() != again.value() {
                Some("The two do not match.")
            } else {
                None
            }
        };
        match self.page {
            Page::Network if !self.online => Some("Connect to a network to continue."),
            Page::Disk if self.chosen_disk().is_none() => Some("Choose a disk."),
            Page::Disk => secret(&self.passphrase, &self.passphrase_again),
            Page::Account if !valid_user(&self.user.text) => {
                Some("The user name is lower case letters, digits, - and _, and not root.")
            }
            Page::Account if !valid_hostname(&self.hostname.text) => {
                Some("The computer name is letters, digits and dashes.")
            }
            Page::Account if self.one_password => None,
            Page::Account => secret(&self.password, &self.password_again),
            Page::Ai if self.ai == LOCAL => match self.local() {
                None => Some("Choose a model."),
                Some(model) if !self.disk_holds(model) => {
                    Some("That model does not fit on the chosen disk.")
                }
                _ => None,
            },
            Page::Ai if self.ai == STRATA => match self.strata() {
                Err(message) => Some(message),
                Ok(_) if self.probe.is_some() => Some("Waiting for Strata…"),
                Ok(settings) => match &self.tested {
                    Some((tested, result)) if tested == &settings => result.err(),
                    _ => Some("Test the connection to continue."),
                },
            },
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
        let password = self.network_password.value().to_string();
        let short = network.security == Security::Psk && !(8..=63).contains(&password.len());
        if short && !(self.machine.is_simulated() && password == "wrong") {
            self.network_error = "A Wi-Fi password has 8 to 63 characters.".into();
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
            disk: self.disk.clone().unwrap_or_default(),
            user: self.user.text.clone(),
            hostname: self.hostname.text.clone(),
            timezone: self.timezone.clone(),
            locale: LOCALES.get(self.locale).unwrap_or(&LOCALES[0]).1.into(),
            keymap: self.keyboard().keymap.into(),
            gpus: gpus.filter_map(|(gpu, on)| on.then_some(gpu)).collect(),
            appearance: self.appearance,
            ai: match self.ai {
                LOCAL => self.local().map(|model| Strata {
                    server: ([127, 0, 0, 1], tess_strata::PORT).into(),
                    model: model.name.clone(),
                }),
                STRATA => self.strata().ok(),
                _ => None,
            },
            local: self
                .local()
                .filter(|_| self.ai == LOCAL)
                .map(tess_strata::Model::choice),
            kernel_params: String::new(),
            passphrase: self.passphrase.value().to_string(),
            password: if self.one_password {
                self.passphrase.value().to_string()
            } else {
                self.password.value().to_string()
            },
            autologin: self.one_password,
        }
    }

    /// The chosen model.
    fn local(&self) -> Option<&tess_strata::Model> {
        self.models.get(self.picked?)
    }

    /// Whether this computer can run `model` well. Strata's verdict counts only where it could
    /// read a graphics card.
    fn fits(&self, model: &tess_strata::Model, ram_gb: f64) -> bool {
        let card = matches!(&self.catalog, Some(Ok(catalog)) if catalog.gpu);
        self.disk_holds(model)
            && model.ram_gb <= ram_gb
            && !(card && model.words == "may run slower")
    }

    fn disk_holds(&self, model: &tess_strata::Model) -> bool {
        let size = self.chosen_disk().map_or(0, |disk| disk.size);
        model.download_gb * 1e9 + SYSTEM_ROOM as f64 <= size as f64
    }

    fn read_catalog(&mut self) {
        if self.catalog_job.is_some() {
            return;
        }
        let (send, receive) = channel();
        let machine = self.machine.clone();
        std::thread::spawn(move || drop(send.send(machine.catalog())));
        self.catalog = None;
        self.catalog_job = Some(receive);
    }

    fn strata(&self) -> Result<Strata, &'static str> {
        let settings = Strata {
            server: self
                .endpoint
                .text
                .trim()
                .parse()
                .map_err(|_| "Enter an IP address and port, like 10.0.2.2:8080.")?,
            model: self.model.text.trim().into(),
        };
        settings.check()?;
        Ok(settings)
    }

    fn test_strata(&mut self) {
        if self.ai != STRATA || self.probe.is_some() {
            return;
        }
        let Ok(settings) = self.strata() else { return };
        let machine = self.machine.clone();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            let result = machine.test_strata(&settings);
            drop(send.send((settings, result)));
        });
        self.probe = Some(receive);
        self.tested = None;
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
        match self.probe.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.probe = None;
                self.tested = Some(result);
            }
            Some(Err(TryRecvError::Disconnected)) => self.probe = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        match self.catalog_job.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.catalog_job = None;
                if let Ok(catalog) = &result {
                    self.models.extend(catalog.models.iter().cloned());
                }
                self.catalog = Some(result);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.catalog_job = None;
                self.catalog = Some(Err("Reading the models stopped.".into()));
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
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
                self.network_error = "the network task stopped".into();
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
                    self.finish(Err("the installation stopped unexpectedly".into()));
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
                "The live system opens a terminal here; the simulation has none.".into()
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
            Err(e) => format!("Can't switch the keyboard layout: {e}"),
        };
    }
}

impl View for Wizard {
    fn render(&mut self, cx: &mut Cx) -> Element {
        // Setting a theme asks for another frame, so it is only set when it differs.
        let theme = self.appearance.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
        self.poll();
        self.apply_keyboard();
        if self.network_job.is_some() || self.install.events.is_some() || self.probe.is_some() {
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

/// Every time zone of the running system, `UTC` first.
fn timezones() -> Vec<String> {
    let table = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab").unwrap_or_default();
    let mut zones: Vec<String> = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split('\t').nth(2))
        .map(String::from)
        .collect();
    zones.sort();
    zones.insert(0, "UTC".into());
    zones
}

fn default_model(models: &[tess_strata::Model]) -> Option<usize> {
    models
        .iter()
        .position(|m| m.model == tess_strata::SMALL_DEFAULT)
}
