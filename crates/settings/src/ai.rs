//! The AI page: provider settings (`/etc/tessos/ai.conf`), the local model
//! (`/etc/tessos/strata.conf` and `tess-strata@<user>.service`) with what it is doing, giving the
//! graphics card to games, and the shared model store (`tess-models`). Changes that need root go
//! through the shared password dialog (`Admin`).

use g1::uic::tr;
use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, TextField, column, label, row};
use g1::uic::{
    Size, Tone, Variant, badge, btn, callout, current_theme, muted, progress_bar, settings_row,
    settings_section, switch_toggle, text_field,
};
use tess_agent::Strata;
use tess_strata::status::{self, Phase, Status};
use tess_strata::{Choice, PORT, games};

use crate::admin::{Admin, Outcome};
use crate::models::{Computer, Picker};
use crate::work::{Job, Work};

/// How often the local model's status is read while the page is shown.
const STATUS_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoreEntry {
    name: String,
    size: String,
}

#[derive(Debug, Clone, PartialEq)]
struct AiSnapshot {
    provider: Option<Strata>,
    local_choice: Option<Choice>,
    store_location: String,
    store_models: Vec<StoreEntry>,
    /// This computer's memory in GB.
    ram_gb: f64,
}

impl AiSnapshot {
    fn sample() -> Self {
        Self {
            provider: Some(Strata {
                server: ([127, 0, 0, 1], PORT).into(),
                model: "qwen3.6-35b-a3b".into(),
            }),
            local_choice: Some(Choice {
                family: tess_strata::SMALL.into(),
                model: "Qwen3.6-35B-A3B".into(),
                download_gb: 23,
            }),
            store_location: tr!("Models are on the system drive at /var/lib/tessos/models."),
            store_models: vec![StoreEntry {
                name: "llama.cpp".into(),
                size: "9.1 GB".into(),
            }],
            ram_gb: 32.0,
        }
    }
}

/// The status read in the background, with whether the owner's games flag is set and Strata is
/// installed.
#[derive(Debug, Clone, PartialEq)]
struct Live {
    status: Status,
    flag: bool,
    strata: bool,
}

impl Live {
    fn sample() -> Self {
        Live {
            status: Status {
                phase: Phase::Downloading {
                    done: 9_100_000_000,
                    total: 22_100_000_000,
                },
                enabled: true,
                playing: false,
            },
            flag: false,
            strata: true,
        }
    }
}

/// A change that needs the password, kept to show its outcome in simulation.
#[derive(Debug, Clone)]
enum Change {
    SaveProvider(Strata),
    UseLocal {
        choice: Choice,
        server_model: String,
    },
    Service(&'static str),
    /// Whether the model starts with the computer. It doesn't start or stop it now.
    Startup(bool),
}

impl Change {
    fn summary(&self) -> String {
        match self {
            Change::SaveProvider(strata) => tr!(
                "Save the provider {server} with the model {model} to /etc/tessos/ai.conf.",
                server = strata.server,
                model = strata.model
            ),
            Change::UseLocal { choice, .. } if choice.small() => tr!(
                "Run {model} on this computer: install llama.cpp if it is missing, write \
                 /etc/tessos/strata.conf and start its service, which downloads the model (about \
                 {size} GB) if it is missing.",
                model = choice.model,
                size = choice.download_gb
            ),
            Change::UseLocal { choice, .. } => tr!(
                "Run {model} on this computer: write /etc/tessos/strata.conf and start its service, \
                 which downloads the model (about {size} GB) if it is missing.",
                model = choice.model,
                size = choice.download_gb
            ),
            Change::Service(verb) => match *verb {
                "start" => tr!("Start the local model's service."),
                "stop" => tr!("Stop the local model's service."),
                _ => tr!("Restart the local model's service."),
            },
            Change::Startup(true) => tr!("Start the local model with the computer."),
            Change::Startup(false) => tr!("Don't start the local model with the computer."),
        }
    }

    fn run(&self, sudo: &crate::admin::Sudo) -> Outcome {
        let unit = status::unit(&user());
        match self {
            Change::SaveProvider(strata) => {
                sudo.write_file(tess_agent::CONFIG, &strata.file())?;
                Ok(tr!("Saved the provider to /etc/tessos/ai.conf."))
            }
            Change::UseLocal {
                choice,
                server_model,
            } => {
                let strata = Strata {
                    server: ([127, 0, 0, 1], PORT).into(),
                    model: server_model.clone(),
                };
                strata.check().map_err(str::to_owned)?;
                choice.check().map_err(str::to_owned)?;
                install_llama(sudo, choice)?;
                let first = saved_choice().is_none();
                sudo.write_file(tess_strata::CHOICE, &choice.file())?;
                sudo.write_file(tess_agent::CONFIG, &strata.file())?;
                if first {
                    sudo.run("/usr/bin/systemctl", &["enable", &unit])?;
                }
                sudo.run("/usr/bin/systemctl", &["restart", &unit])?;
                Ok(tr!(
                    "{model} is set up. The status above follows its download.",
                    model = choice.model
                ))
            }
            Change::Service(verb) => {
                if *verb != "stop"
                    && let Some(choice) = saved_choice()
                {
                    install_llama(sudo, &choice)?;
                }
                sudo.run("/usr/bin/systemctl", &[verb, &unit])?;
                Ok(match *verb {
                    "stop" => tr!("Stopped the local model."),
                    _ => tr!("Started the local model."),
                })
            }
            Change::Startup(on) => {
                let verb = if *on { "enable" } else { "disable" };
                sudo.run("/usr/bin/systemctl", &[verb, &unit])?;
                Ok(if *on {
                    tr!("The local model starts with the computer.")
                } else {
                    tr!("The local model no longer starts with the computer.")
                })
            }
        }
    }
}

pub(crate) struct AiPage {
    snapshot: Option<AiSnapshot>,
    server: TextField,
    model: TextField,
    pub(crate) picker: Picker,
    load_job: Option<Receiver<AiSnapshot>>,
    test_job: Option<Receiver<Result<(), String>>>,
    change: Option<Change>,
    change_job: Option<Receiver<Outcome>>,
    live: Option<Live>,
    live_job: Option<Receiver<Live>>,
    live_read: Option<Instant>,
    /// The last download size seen, and the download's speed in bytes a second.
    seen: Option<(Instant, u64)>,
    rate: Option<f64>,
    notice: Option<(Tone, String)>,
}

impl AiPage {
    pub(crate) fn new() -> AiPage {
        AiPage {
            snapshot: None,
            server: TextField::new("127.0.0.1:8080").with_placeholder("127.0.0.1:8080"),
            model: TextField::new("").with_placeholder("qwen3.5-4b"),
            picker: Picker::new(),
            load_job: None,
            test_job: None,
            change: None,
            change_job: None,
            live: None,
            live_job: None,
            live_read: None,
            seen: None,
            rate: None,
            notice: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.apply_snapshot(AiSnapshot::sample());
            self.live = Some(Live::sample());
            self.rate = Some(42_000_000.0);
            return;
        }
        self.load_job = Some(work.spawn(read_snapshot));
        self.read_live(work);
    }

    fn read_live(&mut self, work: &Work) {
        if work.simulated() || self.live_job.is_some() {
            return;
        }
        let Some(home) = work.home.clone() else {
            return;
        };
        self.live_read = Some(Instant::now());
        self.live_job = Some(work.spawn(move || read_live(&home)));
    }

    fn apply_snapshot(&mut self, snapshot: AiSnapshot) {
        if let Some(provider) = &snapshot.provider {
            self.server.set_text(provider.server.to_string());
            self.model.set_text(&provider.model);
        }
        self.snapshot = Some(snapshot);
    }

    fn apply_live(&mut self, live: Live) {
        let now = Instant::now();
        match live.status.phase {
            Phase::Downloading { done, .. } => {
                if let Some((then, before)) = self.seen {
                    let seconds = now.duration_since(then).as_secs_f64();
                    if seconds > 0.5 && done >= before {
                        let speed = (done - before) as f64 / seconds;
                        self.rate = Some(self.rate.map_or(speed, |r| r * 0.6 + speed * 0.4));
                    }
                }
                self.seen = Some((now, done));
            }
            _ => {
                self.seen = None;
                self.rate = None;
            }
        }
        self.live = Some(live);
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        self.picker.poll();
        if let Some(snapshot) = self.load_job.poll() {
            self.apply_snapshot(snapshot);
        }
        if let Some(live) = self.live_job.poll() {
            self.apply_live(live);
        }
        if let Some(result) = self.test_job.poll() {
            self.notice = Some(match result {
                Ok(()) => (Tone::Success, tr!("Connected to the AI server.")),
                Err(e) => (Tone::Danger, e),
            });
        }
        if self.change_job.is_some() {
            let outcome = self.change_job.poll();
            // A finished or cancelled job is taken out; cancelling gives no outcome.
            if self.change_job.is_none()
                && let Some(change) = self.change.take()
            {
                match outcome {
                    Some(Ok(message)) => {
                        if work.simulated() {
                            self.simulate(change);
                        } else {
                            self.refresh(work);
                        }
                        self.notice = Some((Tone::Success, message));
                    }
                    Some(Err(e)) => self.notice = Some((Tone::Danger, e)),
                    None => {}
                }
            }
        }
    }

    fn simulate(&mut self, change: Change) {
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        match change {
            Change::SaveProvider(strata) => snapshot.provider = Some(strata),
            Change::UseLocal {
                choice,
                server_model,
            } => {
                snapshot.provider = Some(Strata {
                    server: ([127, 0, 0, 1], PORT).into(),
                    model: server_model,
                });
                snapshot.local_choice = Some(choice);
            }
            Change::Service(_) => {}
            Change::Startup(on) => {
                if let Some(live) = &mut self.live {
                    live.status.enabled = on;
                }
            }
        }
        let snapshot = snapshot.clone();
        self.apply_snapshot(snapshot);
    }

    fn parsed_provider(&self) -> Result<Strata, String> {
        let server: SocketAddr =
            self.server.text.trim().parse().map_err(
                |_| "Enter the server as an IP address and port, such as 127.0.0.1:8080.",
            )?;
        let strata = Strata {
            server,
            model: self.model.text.trim().to_owned(),
        };
        strata.check().map_err(str::to_owned)?;
        Ok(strata)
    }

    fn request(&mut self, change: Change, admin: &mut Admin) {
        self.notice = None;
        let job = change.clone();
        let answer = admin.ask(change.summary(), move |sudo| job.run(sudo));
        self.change = Some(change);
        self.change_job = Some(answer);
    }

    fn busy(&self) -> bool {
        self.test_job.is_some() || self.change_job.is_some()
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        let due = self
            .live_read
            .is_none_or(|read| read.elapsed() >= STATUS_EVERY);
        if due {
            self.read_live(work);
        }
        cx.request_redraw_after(STATUS_EVERY);

        let mut page = column().gap(24.0);
        if self.test_job.is_some() {
            page = page.child(muted(&tr!("Testing the connection to the AI server…")));
        } else if self.change_job.is_some() && !admin.asking() {
            page = page.child(muted(&tr!("Applying…")));
        } else if let Some((tone, text)) = &self.notice {
            let title = if *tone == Tone::Danger {
                tr!("That didn't work")
            } else {
                tr!("Done")
            };
            page = page.child(callout(&title, text, *tone));
        }
        page.child(self.local_section(work, admin))
            .child(self.models_section(work, admin))
            .child(self.provider_section(work, admin))
            .child(self.store_section(work))
    }

    fn provider_section(&mut self, work: &Work, admin: &mut Admin) -> Element {
        let server_field = text_field(&mut self.server).width(220.0);
        let model_field = text_field(&mut self.model).width(220.0);
        let test_btn = btn(&tr!("Test connection"), Variant::Secondary, Size::Sm);
        let save_btn = btn(&tr!("Save"), Variant::Primary, Size::Sm);

        if test_btn.clicked() && !self.busy() {
            match self.parsed_provider() {
                Ok(strata) => {
                    self.notice = None;
                    if work.simulated() {
                        self.notice = Some((
                            Tone::Success,
                            tr!(
                                "Simulated connection to {server} ({model}) succeeded.",
                                server = strata.server,
                                model = strata.model
                            ),
                        ));
                    } else {
                        self.test_job = Some(
                            work.spawn(move || strata.test_connection().map_err(str::to_owned)),
                        );
                    }
                }
                Err(e) => self.notice = Some((Tone::Danger, e)),
            }
        }
        if save_btn.clicked() && !self.busy() {
            match self.parsed_provider() {
                Ok(strata) => self.request(Change::SaveProvider(strata), admin),
                Err(e) => self.notice = Some((Tone::Danger, e)),
            }
        }

        settings_section(
            &tr!("Provider"),
            &tr!("The server and model used by Tess and tess-agent (/etc/tessos/ai.conf)."),
            vec![
                settings_row(
                    &tr!("Server"),
                    &tr!("Local Strata (127.0.0.1:8080) or another OpenAI-compatible host."),
                    server_field,
                ),
                settings_row(
                    &tr!("Model"),
                    &tr!("The model name the server expects."),
                    model_field,
                ),
                settings_row(
                    &tr!("Connection"),
                    &tr!("Check that the server answers or save these settings."),
                    row()
                        .gap(8.0)
                        .align_center()
                        .child(test_btn)
                        .child(save_btn),
                ),
            ],
        )
    }

    fn local_section(&mut self, work: &Work, admin: &mut Admin) -> Element {
        let llama = self
            .snapshot
            .as_ref()
            .and_then(|s| s.local_choice.as_ref())
            .is_none_or(|choice| choice.small());
        let mut rows = vec![self.status_row(admin)];
        if let Some(progress) = self.progress() {
            rows.push(progress);
        }

        rows.extend(self.startup_row(admin));
        rows.push(self.games_row(work, llama));
        settings_section(
            &tr!("Local model"),
            &tr!(
                "A model this computer runs itself, which Tess and tess-agent use without the internet."
            ),
            rows,
        )
    }

    /// The models on offer; choosing one asks for the password and sets it up.
    fn models_section(&mut self, work: &Work, admin: &mut Admin) -> Element {
        let live = self.live.as_ref();
        let computer = Computer {
            ram_gb: self.snapshot.as_ref().map_or(0.0, |s| s.ram_gb),
            chosen: self.snapshot.as_ref().and_then(|s| s.local_choice.as_ref()),
            strata: live.is_some_and(|l| l.strata),
            installing: live.is_some_and(|l| l.status.phase == Phase::Installing),
            busy: self.busy(),
        };
        let (list, picked) = self.picker.render(work, computer);
        if let Some(model) = picked {
            self.request(
                Change::UseLocal {
                    choice: model.choice(),
                    server_model: model.name,
                },
                admin,
            );
        }
        list
    }

    /// What the service is doing, with the buttons that start and stop it.
    fn status_row(&mut self, admin: &mut Admin) -> Element {
        let Some(live) = self.live.clone() else {
            return settings_row(&tr!("Local model"), &tr!("Reading…"), muted(""));
        };
        let playing = live.status.playing;
        let (text, tone, hint) = match &live.status.phase {
            Phase::Unset => (
                tr!("Not set up"),
                Tone::Neutral,
                tr!("Choose a model below to run one on this computer."),
            ),
            Phase::Stopped => (
                tr!("Stopped"),
                Tone::Neutral,
                tr!("The model isn't running."),
            ),
            Phase::Failed(why) => (
                tr!("Failed"),
                Tone::Danger,
                tr!("{why} It tries again each minute.", why = why),
            ),
            Phase::Installing => (
                tr!("Installing"),
                Tone::Warning,
                tr!("Installing Strata before its first start."),
            ),
            Phase::Downloading { .. } => (
                tr!("Downloading"),
                Tone::Warning,
                tr!("Downloading the model. It is ready once the download has been loaded."),
            ),
            Phase::Loading => (
                tr!("Loading"),
                Tone::Warning,
                tr!("Loading the model into memory."),
            ),
            Phase::Ready if live.flag => (
                tr!("Ready"),
                Tone::Success,
                tr!(
                    "You freed the graphics card, so the model runs on the processor alone and answers \
                 more slowly."
                ),
            ),
            Phase::Ready if playing => (
                tr!("Ready"),
                Tone::Success,
                tr!(
                    "A game runs, so the model runs on the processor alone and answers more slowly."
                ),
            ),
            Phase::Ready => (
                tr!("Ready"),
                Tone::Success,
                tr!("Answering on 127.0.0.1:{port}.", port = PORT),
            ),
            Phase::Paused if live.flag => (
                tr!("Paused"),
                Tone::Neutral,
                tr!(
                    "You freed the graphics card. Turn the switch below off to start the model again."
                ),
            ),
            Phase::Paused => (
                tr!("Paused"),
                Tone::Neutral,
                tr!("Strata gave the graphics card to a game and starts again when it has ended."),
            ),
        };
        let mut controls = row().gap(8.0).align_center().child(badge(&text, tone));
        let stopped = matches!(live.status.phase, Phase::Stopped | Phase::Failed(_));
        if !matches!(live.status.phase, Phase::Unset) {
            let power = btn(
                &if stopped { tr!("Start") } else { tr!("Stop") },
                Variant::Secondary,
                Size::Sm,
            );
            let restart = btn(&tr!("Restart"), Variant::Ghost, Size::Sm);
            if power.clicked() && !self.busy() {
                let verb = if stopped { "start" } else { "stop" };
                self.request(Change::Service(verb), admin);
            }
            if restart.clicked() && !self.busy() {
                self.request(Change::Service("restart"), admin);
            }
            controls = controls.child(power).child(restart);
        }
        let title = self
            .snapshot
            .as_ref()
            .and_then(|s| s.local_choice.as_ref())
            .map_or_else(|| tr!("No model"), |c| self.picker.name_of(c));
        settings_row(&title, &hint, controls)
    }

    /// The download's progress bar, while there is one.
    fn progress(&self) -> Option<Element> {
        let Phase::Downloading { done, total } = self.live.as_ref()?.status.phase else {
            return None;
        };
        let gb = |bytes: u64| bytes as f64 / 1e9;
        let mut text = tr!(
            "{done} of {total} GB",
            done = format!("{:.1}", gb(done)),
            total = format!("{:.1}", gb(total))
        );
        if let Some(rate) = self.rate.filter(|r| *r > 1.0) {
            let left = total.saturating_sub(done) as f64 / rate;
            let when = if left < 60.0 {
                tr!("less than a minute left")
            } else if left < 3600.0 {
                tr!(
                    "about {time} min left",
                    time = format!("{:.0}", left / 60.0)
                )
            } else {
                tr!(
                    "about {time} h left",
                    time = format!("{:.1}", left / 3600.0)
                )
            };
            text = tr!(
                "{text} · {speed} MB/s · {when}",
                text = text,
                speed = format!("{:.1}", rate / 1e6),
                when = when
            );
        }
        let fraction = if total > 0 {
            done as f32 / total as f32
        } else {
            0.0
        };
        Some(settings_row(
            &tr!("Download"),
            &text,
            column()
                .width(300.0)
                .child(progress_bar(fraction, Tone::Neutral)),
        ))
    }

    /// The switch that starts the model with the computer, once there is one.
    fn startup_row(&mut self, admin: &mut Admin) -> Option<Element> {
        let status = &self.live.as_ref()?.status;
        if status.phase == Phase::Unset {
            return None;
        }
        let mut on = status.enabled;
        let switch = switch_toggle(&tr!("Start with the computer"), &mut on);
        if switch.changed() && !self.busy() {
            self.request(Change::Startup(on), admin);
        }
        Some(settings_row(
            &tr!("Startup"),
            &tr!("When off, the model runs only after you start it."),
            switch,
        ))
    }

    /// The switch that keeps the model off the graphics card, for games that aren't found by
    /// themselves.
    fn games_row(&mut self, work: &Work, llama: bool) -> Element {
        let mut on = self.live.as_ref().is_some_and(|l| l.flag);
        let switch = switch_toggle(&tr!("Free the graphics card now"), &mut on);
        if switch.changed() {
            if let Some(live) = &mut self.live {
                live.flag = on;
            }
            if !work.simulated() {
                let flag = games::flag(uid());
                drop(work.spawn(move || games::set(&flag, on)));
            }
        }
        let what = if llama {
            tr!("moves the model to the processor")
        } else {
            tr!("stops the model")
        };
        settings_row(
            &tr!("Graphics card"),
            &tr!(
                "This {what} until you turn it off again. Games from Steam or gamemoderun do it \
                 by themselves; use the switch for other games.",
                what = what
            ),
            switch,
        )
    }

    fn store_section(&mut self, work: &Work) -> Element {
        let refresh = btn(&tr!("Refresh"), Variant::Ghost, Size::Sm);
        if refresh.clicked() && !self.busy() {
            self.refresh(work);
        }
        let reading = tr!("Reading the model store…");
        let (location, entries) = match &self.snapshot {
            Some(s) => (s.store_location.as_str(), s.store_models.as_slice()),
            None => (&*reading, &[][..]),
        };
        let mut rows = vec![settings_row(&tr!("Location"), location, refresh)];
        if entries.is_empty() {
            rows.push(settings_row(
                &tr!("Downloaded models"),
                &tr!("No models in /var/lib/tessos/models yet."),
                muted(&tr!("Empty")),
            ));
        } else {
            let muted_color = current_theme().palette.muted;
            for entry in entries {
                rows.push(settings_row(
                    &entry.name,
                    &tr!("Stored in the shared model store."),
                    label(entry.size.clone())
                        .text_size(13.0)
                        .text_color(muted_color),
                ));
            }
        }
        settings_section(
            &tr!("Model store"),
            &tr!(
                "Shared across apps at /var/lib/tessos/models. Use `tess-models move` to relocate it to another drive."
            ),
            rows,
        )
    }
}

/// What serves the models of llama.cpp on any maker's card. The installer adds them only when a
/// model is chosen there.
const LLAMA_PACKAGES: [&str; 2] = ["llama-cpp", "ggml-vulkan"];

/// The packages to install before `llama-server` can serve. One the owner built or got elsewhere
/// is left alone, as pacman's would conflict with it.
fn missing_packages(server: bool, installed: impl Fn(&str) -> bool) -> Vec<&'static str> {
    if server && !installed(LLAMA_PACKAGES[0]) {
        return Vec::new();
    }
    LLAMA_PACKAGES
        .into_iter()
        .filter(|package| !installed(package))
        .collect()
}

/// Installs llama.cpp if `choice` needs it and it is missing.
fn install_llama(sudo: &crate::admin::Sudo, choice: &Choice) -> Result<(), String> {
    if !choice.small() {
        return Ok(());
    }
    let installed = |package: &str| {
        Command::new("/usr/bin/pacman")
            .args(["-Q", "--", package])
            .output()
            .is_ok_and(|out| out.status.success())
    };
    let missing = missing_packages(Path::new("/usr/bin/llama-server").exists(), installed);
    if missing.is_empty() {
        return Ok(());
    }
    let args = [&["-S", "--needed", "--noconfirm", "--"], missing.as_slice()].concat();
    sudo.run("/usr/bin/pacman", &args).map_err(|e| {
        tr!(
            "Could not install llama.cpp, which runs the model. Install the updates on the \
             Updates page and try again. {error}",
            error = e
        )
    })
}

fn saved_choice() -> Option<Choice> {
    let text = std::fs::read_to_string(tess_strata::CHOICE).ok()?;
    Choice::parse(&text).ok()
}

fn user() -> String {
    std::env::var("USER").unwrap_or_else(|_| "root".into())
}

fn uid() -> u32 {
    std::fs::metadata("/proc/self").map_or(0, |m| m.uid())
}

fn read_snapshot() -> AiSnapshot {
    let provider = Strata::load_saved().ok().flatten();
    let local_choice = saved_choice();
    let (store_location, store_models) = read_model_store();
    let ram_gb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|info| memory_gb(&info))
        .unwrap_or(0.0);
    AiSnapshot {
        provider,
        local_choice,
        store_location,
        store_models,
        ram_gb,
    }
}

/// `MemTotal` of `/proc/meminfo`, in GB as memory is sold.
fn memory_gb(meminfo: &str) -> Option<f64> {
    let kib: f64 = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some((kib * 1024.0 / (1u64 << 30) as f64).ceil())
}

fn read_live(home: &Path) -> Live {
    let uid = uid();
    Live {
        status: status::read(&status::unit(&user()), home, uid),
        flag: games::flag(uid).exists(),
        strata: tess_strata::installed(home),
    }
}

fn parse_models_list(output: &str) -> (String, Vec<StoreEntry>) {
    let mut lines = output.lines().map(str::trim).filter(|l| !l.is_empty());
    let location = lines
        .next()
        .unwrap_or(&tr!("Shared model store at /var/lib/tessos/models."))
        .to_owned();
    let mut entries = Vec::new();
    for line in lines {
        if let Some((size, name)) = line.split_once(" GB ") {
            let name = name.trim();
            if !name.is_empty() {
                entries.push(StoreEntry {
                    name: name.to_owned(),
                    size: tr!("{size} GB", size = size.trim()),
                });
            }
        }
    }
    (location, entries)
}

fn read_model_store() -> (String, Vec<StoreEntry>) {
    match Command::new("/usr/bin/tess-models").arg("list").output() {
        Ok(out) if out.status.success() => parse_models_list(&String::from_utf8_lossy(&out.stdout)),
        _ => {
            if Path::new("/var/lib/tessos/models").is_dir() {
                (
                    tr!("Shared model store at /var/lib/tessos/models."),
                    Vec::new(),
                )
            } else {
                (
                    tr!("No model store found at /var/lib/tessos/models."),
                    Vec::new(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tess_models_list_output() {
        let out = "\
Models are on the system drive at /var/lib/tessos/models.
     2.7 GB  llama.cpp
    14.2 GB  strata
";
        let (location, entries) = parse_models_list(out);
        assert_eq!(
            location,
            "Models are on the system drive at /var/lib/tessos/models."
        );
        assert_eq!(
            entries,
            vec![
                StoreEntry {
                    name: "llama.cpp".into(),
                    size: "2.7 GB".into(),
                },
                StoreEntry {
                    name: "strata".into(),
                    size: "14.2 GB".into(),
                },
            ]
        );
    }

    #[test]
    fn validates_provider_fields() {
        let mut page = AiPage::new();
        page.server.set_text("127.0.0.1:8080");
        page.model.set_text("qwen3.5-4b");
        assert_eq!(
            page.parsed_provider(),
            Ok(Strata {
                server: ([127, 0, 0, 1], 8080).into(),
                model: "qwen3.5-4b".into(),
            })
        );
        page.server.set_text("not-an-addr");
        assert!(page.parsed_provider().is_err());
        page.server.set_text("127.0.0.1:8080");
        page.model.set_text("");
        assert!(page.parsed_provider().is_err());
    }

    #[test]
    fn llama_cpp_is_installed_when_it_is_missing() {
        assert_eq!(missing_packages(false, |_| false), LLAMA_PACKAGES);
        assert_eq!(
            missing_packages(true, |p| p == "llama-cpp"),
            ["ggml-vulkan"]
        );
        assert!(missing_packages(true, |_| true).is_empty());
        assert!(missing_packages(true, |_| false).is_empty(), "the owner's");
    }

    #[test]
    fn memory_is_counted_as_it_is_sold() {
        assert_eq!(memory_gb("MemTotal:       32562448 kB\n"), Some(32.0));
        assert_eq!(memory_gb("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn the_download_shows_its_progress_and_speed() {
        let mut page = AiPage::new();
        page.live = Some(Live::sample());
        page.rate = Some(42_000_000.0);
        assert!(page.progress().is_some());
        page.apply_live(Live {
            status: Status {
                phase: Phase::Ready,
                enabled: true,
                playing: false,
            },
            flag: false,
            strata: false,
        });
        assert!(page.progress().is_none() && page.rate.is_none());
    }
}
