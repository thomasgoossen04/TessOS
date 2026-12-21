//! The AI page: provider settings (`/etc/tessos/ai.conf`), the local model
//! (`/etc/tessos/strata.conf` and `tess-strata@<user>.service`) and the shared model store
//! (`tess-models`).

use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use g1::ui::{Cx, Element, Key, TextField, column, label, row};
use g1::uic::{
    Size, Tone, Variant, badge, btn, callout, current_theme, muted, select_scrolling, settings_row,
    settings_section, text_field,
};
use tess_agent::Strata;
use tess_strata::{Choice, Model, PORT, llama_models};
use tess_ui::Secret;

use crate::work::{Job, Work};

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoreEntry {
    name: String,
    size: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServiceStatus {
    active: String,
    enabled: bool,
}

impl ServiceStatus {
    fn running(&self) -> bool {
        self.active == "active"
    }

    fn label(&self) -> &str {
        match self.active.as_str() {
            "active" => "Running",
            "activating" => "Starting",
            "deactivating" => "Stopping",
            "inactive" => "Stopped",
            "failed" => "Failed",
            "" => "Unavailable",
            other => other,
        }
    }

    fn badge_tone(&self) -> Tone {
        match self.active.as_str() {
            "active" => Tone::Success,
            "activating" | "deactivating" => Tone::Warning,
            "failed" => Tone::Danger,
            _ => Tone::Neutral,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AiSnapshot {
    provider: Option<Strata>,
    local_choice: Option<Choice>,
    service: ServiceStatus,
    store_location: String,
    store_models: Vec<StoreEntry>,
}

impl AiSnapshot {
    fn sample() -> Self {
        Self {
            provider: Some(Strata {
                server: ([127, 0, 0, 1], PORT).into(),
                model: "qwen3.5-4b".into(),
            }),
            local_choice: Some(Choice {
                family: tess_strata::SMALL.into(),
                model: tess_strata::SMALL_DEFAULT.into(),
                download_gb: 3,
            }),
            service: ServiceStatus {
                active: "active".into(),
                enabled: true,
            },
            store_location: "Models are on the system drive at /var/lib/tessos/models.".into(),
            store_models: vec![StoreEntry {
                name: "llama.cpp".into(),
                size: "2.7 GB".into(),
            }],
        }
    }
}

#[derive(Debug, Clone)]
enum PendingAction {
    SaveProvider(Strata),
    ApplyLocal {
        choice: Choice,
        server_model: String,
    },
    Service(&'static str),
}

impl PendingAction {
    fn summary(&self) -> String {
        match self {
            PendingAction::SaveProvider(strata) => {
                format!(
                    "Save provider settings ({}, {}) to /etc/tessos/ai.conf.",
                    strata.server, strata.model
                )
            }
            PendingAction::ApplyLocal { choice, .. } => format!(
                "Switch the local model to {}/{} and restart the local model service.",
                choice.family, choice.model
            ),
            PendingAction::Service(verb) => {
                let title = match *verb {
                    "start" => "Start",
                    "stop" => "Stop",
                    _ => "Restart",
                };
                format!("{title} the local model service.")
            }
        }
    }
}

pub(crate) struct AiPage {
    snapshot: Option<AiSnapshot>,
    server: TextField,
    model: TextField,
    local_options: Vec<Model>,
    local_selected: usize,
    local_open: bool,
    load_job: Option<Receiver<AiSnapshot>>,
    test_job: Option<Receiver<Result<(), String>>>,
    apply_job: Option<Receiver<Result<String, String>>>,
    pending: Option<PendingAction>,
    secret: Secret,
    show_password: bool,
    notice: Option<(Tone, String)>,
}

impl AiPage {
    pub(crate) fn new() -> AiPage {
        let local_options = llama_models();
        let local_selected = local_options
            .iter()
            .position(|m| m.recommended)
            .unwrap_or(0);
        AiPage {
            snapshot: None,
            server: TextField::new("127.0.0.1:8080").with_placeholder("127.0.0.1:8080"),
            model: TextField::new("").with_placeholder("qwen3.5-4b"),
            local_options,
            local_selected,
            local_open: false,
            load_job: None,
            test_job: None,
            apply_job: None,
            pending: None,
            secret: Secret::new("Account password"),
            show_password: false,
            notice: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.home.is_none() {
            let sample = AiSnapshot::sample();
            self.apply_snapshot(sample);
            return;
        }
        self.load_job = Some(work.spawn(read_snapshot));
    }

    fn apply_snapshot(&mut self, snapshot: AiSnapshot) {
        if let Some(provider) = &snapshot.provider {
            self.server.set_text(provider.server.to_string());
            self.model.set_text(&provider.model);
        }
        self.local_options = llama_models();
        if let Some(choice) = &snapshot.local_choice {
            if let Some(index) = self
                .local_options
                .iter()
                .position(|m| m.family == choice.family && m.model == choice.model)
            {
                self.local_selected = index;
            } else {
                self.local_options.push(Model {
                    family: choice.family.clone(),
                    title: choice.family.clone(),
                    model: choice.model.clone(),
                    name: snapshot
                        .provider
                        .as_ref()
                        .map(|p| p.model.clone())
                        .unwrap_or_else(|| choice.model.clone()),
                    about: "Configured Strata model.".into(),
                    download_gb: f64::from(choice.download_gb),
                    ram_gb: 0.0,
                    words: String::new(),
                    recommended: false,
                });
                self.local_selected = self.local_options.len() - 1;
            }
        }
        self.snapshot = Some(snapshot);
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(snapshot) = self.load_job.poll() {
            self.load_job = None;
            self.apply_snapshot(snapshot);
        }
        if let Some(result) = self.test_job.poll() {
            self.test_job = None;
            self.notice = Some(match result {
                Ok(()) => (Tone::Success, "Connected to the AI server.".into()),
                Err(e) => (Tone::Danger, e),
            });
        }
        if let Some(result) = self.apply_job.poll() {
            self.apply_job = None;
            match result {
                Ok(message) => {
                    self.notice = Some((Tone::Success, message));
                    self.refresh(work);
                }
                Err(e) => {
                    self.notice = Some((Tone::Danger, e));
                }
            }
        }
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

    fn request_action(&mut self, action: PendingAction, work: &Work) {
        if work.home.is_none() {
            self.apply_simulated(action);
            return;
        }
        self.notice = None;
        self.secret.set("");
        self.show_password = false;
        self.pending = Some(action);
    }

    fn apply_simulated(&mut self, action: PendingAction) {
        if let Some(snapshot) = &mut self.snapshot {
            match action {
                PendingAction::SaveProvider(strata) => {
                    snapshot.provider = Some(strata);
                    self.notice =
                        Some((Tone::Success, "Saved simulated provider settings.".into()));
                }
                PendingAction::ApplyLocal {
                    choice,
                    server_model,
                } => {
                    let provider = Strata {
                        server: ([127, 0, 0, 1], PORT).into(),
                        model: server_model,
                    };
                    self.server.set_text(provider.server.to_string());
                    self.model.set_text(&provider.model);
                    snapshot.provider = Some(provider);
                    snapshot.local_choice = Some(choice);
                    snapshot.service.active = "active".into();
                    self.notice = Some((
                        Tone::Success,
                        "Switched simulated local model and restarted service.".into(),
                    ));
                }
                PendingAction::Service(verb) => {
                    snapshot.service.active = if verb == "stop" {
                        "inactive".into()
                    } else {
                        "active".into()
                    };
                    self.notice = Some((
                        Tone::Success,
                        format!("Simulated service {verb} completed."),
                    ));
                }
            }
        }
    }

    fn busy(&self) -> bool {
        self.test_job.is_some() || self.apply_job.is_some()
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work) -> Element {
        let mut page = column().gap(24.0);
        if self.test_job.is_some() {
            page = page.child(muted("Testing connection to the AI server…"));
        } else if self.apply_job.is_some() {
            page = page.child(muted("Applying AI settings…"));
        } else if let Some((tone, text)) = &self.notice {
            let title = if *tone == Tone::Danger {
                "AI settings"
            } else {
                "Done"
            };
            page = page.child(callout(title, text, *tone));
        }

        if let Some(prompt) = self.render_password_prompt(cx, work) {
            page = page.child(prompt);
        }

        page.child(self.provider_section(work))
            .child(self.local_section(work))
            .child(self.store_section(work))
    }

    fn render_password_prompt(&mut self, cx: &mut Cx, work: &Work) -> Option<Element> {
        let action = self.pending.clone()?;
        let mut submit = false;
        let mut cancel = false;
        for press in cx.key_presses() {
            match press.key {
                Key::Enter => submit = true,
                Key::Escape => cancel = true,
                _ => {}
            }
        }
        let toggle = btn(
            if self.show_password { "Hide" } else { "Show" },
            Variant::Ghost,
            Size::Sm,
        );
        if toggle.clicked() {
            self.show_password = !self.show_password;
        }
        let confirm = btn("Confirm", Variant::Primary, Size::Sm);
        let dismiss = btn("Cancel", Variant::Ghost, Size::Sm);
        if confirm.clicked() {
            submit = true;
        }
        if dismiss.clicked() {
            cancel = true;
        }
        let input = self.secret.input(self.show_password).width(220.0);
        let section = settings_section(
            "Administrator password required",
            &action.summary(),
            vec![settings_row(
                "Password",
                "Used with sudo to update /etc/tessos or control tess-strata.",
                row()
                    .gap(8.0)
                    .align_center()
                    .child(input)
                    .child(toggle)
                    .child(confirm)
                    .child(dismiss),
            )],
        );
        if cancel {
            self.secret.set("");
            self.pending = None;
        } else if submit {
            let password = self.secret.value().to_owned();
            self.secret.set("");
            if password.is_empty() {
                self.notice = Some((Tone::Danger, "Enter your account password.".into()));
            } else {
                self.pending = None;
                self.apply_job = Some(work.spawn(move || perform_action(&action, &password)));
            }
        }
        Some(section)
    }

    fn provider_section(&mut self, work: &Work) -> Element {
        let server_field = text_field(&mut self.server).width(220.0);
        let model_field = text_field(&mut self.model).width(220.0);
        let test_btn = btn("Test connection", Variant::Secondary, Size::Sm);
        let save_btn = btn("Save", Variant::Primary, Size::Sm);

        if test_btn.clicked() && !self.busy() {
            match self.parsed_provider() {
                Ok(strata) => {
                    self.notice = None;
                    if work.home.is_none() {
                        self.notice = Some((
                            Tone::Success,
                            format!(
                                "Simulated connection to {} ({}) succeeded.",
                                strata.server, strata.model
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
                Ok(strata) => self.request_action(PendingAction::SaveProvider(strata), work),
                Err(e) => self.notice = Some((Tone::Danger, e)),
            }
        }

        settings_section(
            "Provider",
            "The server and model used by Tess and tess-agent (/etc/tessos/ai.conf).",
            vec![
                settings_row(
                    "Server",
                    "Local Strata (127.0.0.1:8080) or another OpenAI-compatible host.",
                    server_field,
                ),
                settings_row("Model", "The model name the server expects.", model_field),
                settings_row(
                    "Connection",
                    "Check that the server answers or save these settings.",
                    row()
                        .gap(8.0)
                        .align_center()
                        .child(test_btn)
                        .child(save_btn),
                ),
            ],
        )
    }

    fn local_section(&mut self, work: &Work) -> Element {
        let service = self
            .snapshot
            .as_ref()
            .map(|s| s.service.clone())
            .unwrap_or(ServiceStatus {
                active: String::new(),
                enabled: false,
            });
        let status_badge = badge(service.label(), service.badge_tone());
        let power_btn = btn(
            if service.running() { "Stop" } else { "Start" },
            Variant::Secondary,
            Size::Sm,
        );
        let restart_btn = btn("Restart", Variant::Ghost, Size::Sm);
        if power_btn.clicked() && !self.busy() {
            let verb = if service.running() { "stop" } else { "start" };
            self.request_action(PendingAction::Service(verb), work);
        }
        if restart_btn.clicked() && !self.busy() {
            self.request_action(PendingAction::Service("restart"), work);
        }

        let labels: Vec<String> = self
            .local_options
            .iter()
            .map(|m| {
                if m.download_gb > 0.0 {
                    format!("{} ({:.1} GB)", m.model, m.download_gb)
                } else {
                    m.model.clone()
                }
            })
            .collect();
        let names: Vec<&str> = labels.iter().map(String::as_str).collect();
        let picker = select_scrolling(
            "ai-local-model",
            &names,
            &mut self.local_selected,
            &mut self.local_open,
            crate::view::MENU_ROWS,
        )
        .width(220.0);

        let selected = self.local_options.get(self.local_selected).cloned();
        let detail = selected
            .as_ref()
            .map(|m| {
                if m.ram_gb > 0.0 {
                    format!("{} Needs about {:.0} GB RAM.", m.about, m.ram_gb)
                } else {
                    m.about.clone()
                }
            })
            .unwrap_or_default();

        let apply_btn = btn("Use local model", Variant::Secondary, Size::Sm);
        if apply_btn.clicked()
            && !self.busy()
            && let Some(model) = selected
        {
            self.request_action(
                PendingAction::ApplyLocal {
                    choice: model.choice(),
                    server_model: model.name,
                },
                work,
            );
        }

        settings_section(
            "Local model",
            "The model served on this computer by tess-strata (/etc/tessos/strata.conf).",
            vec![
                settings_row(
                    "Service",
                    if service.enabled {
                        "Starts automatically at login."
                    } else {
                        "Manual start."
                    },
                    row()
                        .gap(8.0)
                        .align_center()
                        .child(status_badge)
                        .child(power_btn)
                        .child(restart_btn),
                ),
                settings_row(
                    "Model",
                    &detail,
                    row().gap(8.0).align_center().child(picker).child(apply_btn),
                ),
            ],
        )
    }

    fn store_section(&mut self, work: &Work) -> Element {
        let refresh = btn("Refresh", Variant::Ghost, Size::Sm);
        if refresh.clicked() && !self.busy() {
            self.refresh(work);
        }
        let (location, entries) = match &self.snapshot {
            Some(s) => (s.store_location.as_str(), s.store_models.as_slice()),
            None => ("Reading the model store…", &[][..]),
        };
        let mut rows = vec![settings_row("Location", location, refresh)];
        if entries.is_empty() {
            rows.push(settings_row(
                "Downloaded models",
                "No models in /var/lib/tessos/models yet.",
                muted("Empty"),
            ));
        } else {
            let muted_color = current_theme().palette.muted;
            for entry in entries {
                rows.push(settings_row(
                    &entry.name,
                    "Stored in the shared model store.",
                    label(entry.size.clone())
                        .text_size(13.0)
                        .text_color(muted_color),
                ));
            }
        }
        settings_section(
            "Model store",
            "Shared across apps at /var/lib/tessos/models. Use `tess-models move` to relocate it to another drive.",
            rows,
        )
    }
}

fn service_unit() -> String {
    let user = std::env::var("USER").unwrap_or_else(|_| "root".into());
    format!("tess-strata@{user}.service")
}

fn read_snapshot() -> AiSnapshot {
    let provider = Strata::load_saved().ok().flatten();
    let local_choice = std::fs::read_to_string(tess_strata::CHOICE)
        .ok()
        .and_then(|text| Choice::parse(&text).ok());
    let unit = service_unit();
    let active = Command::new("/usr/bin/systemctl")
        .args(["is-active", &unit])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    let enabled = Command::new("/usr/bin/systemctl")
        .args(["is-enabled", &unit])
        .output()
        .is_ok_and(|o| o.status.success());
    let (store_location, store_models) = read_model_store();
    AiSnapshot {
        provider,
        local_choice,
        service: ServiceStatus { active, enabled },
        store_location,
        store_models,
    }
}

fn parse_models_list(output: &str) -> (String, Vec<StoreEntry>) {
    let mut lines = output.lines().map(str::trim).filter(|l| !l.is_empty());
    let location = lines
        .next()
        .unwrap_or("Shared model store at /var/lib/tessos/models.")
        .to_owned();
    let mut entries = Vec::new();
    for line in lines {
        if let Some((size, name)) = line.split_once(" GB ") {
            let name = name.trim();
            if !name.is_empty() {
                entries.push(StoreEntry {
                    name: name.to_owned(),
                    size: format!("{} GB", size.trim()),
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
                    "Shared model store at /var/lib/tessos/models.".into(),
                    Vec::new(),
                )
            } else {
                (
                    "No model store found at /var/lib/tessos/models.".into(),
                    Vec::new(),
                )
            }
        }
    }
}

fn sudo_run(password: &str, program: &str, args: &[&str]) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err("Enter your account password.".into());
    }
    let mut child = Command::new("/usr/bin/sudo")
        .args(["-k", "-S", "-p", "", "--", program])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run sudo: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{password}");
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("sudo failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if err.to_lowercase().contains("incorrect password")
            || err.to_lowercase().contains("try again")
        {
            Err("Authentication failed. Check your account password.".into())
        } else if err.is_empty() {
            Err(format!("`{program}` failed."))
        } else {
            Err(err)
        }
    }
}

fn sudo_write_file(password: &str, dest: &str, content: &str) -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!(
        "tess-settings-ai-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&tmp, content).map_err(|e| format!("can't prepare {dest}: {e}"))?;
    let tmp_str = tmp.to_string_lossy().into_owned();
    let result = sudo_run(
        password,
        "/usr/bin/install",
        &["-D", "-m", "644", &tmp_str, dest],
    );
    let _ = std::fs::remove_file(&tmp);
    result
}

fn perform_action(action: &PendingAction, password: &str) -> Result<String, String> {
    match action {
        PendingAction::SaveProvider(strata) => {
            sudo_write_file(password, tess_agent::CONFIG, &strata.file())?;
            Ok("Saved provider settings to /etc/tessos/ai.conf.".into())
        }
        PendingAction::ApplyLocal {
            choice,
            server_model,
        } => {
            let strata = Strata {
                server: ([127, 0, 0, 1], PORT).into(),
                model: server_model.clone(),
            };
            strata.check().map_err(str::to_owned)?;
            choice.check().map_err(str::to_owned)?;
            sudo_write_file(password, tess_strata::CHOICE, &choice.file())?;
            sudo_write_file(password, tess_agent::CONFIG, &strata.file())?;
            let unit = service_unit();
            sudo_run(password, "/usr/bin/systemctl", &["restart", &unit])?;
            Ok(format!(
                "Switched local model to {}/{} and restarted {unit}.",
                choice.family, choice.model
            ))
        }
        PendingAction::Service(verb) => {
            let unit = service_unit();
            sudo_run(password, "/usr/bin/systemctl", &[verb, &unit])?;
            Ok(format!("Ran `systemctl {verb} {unit}`."))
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
}
