//! The window: the projects in a sidebar, and a project's agents side by side in a strip that scrolls,
//! or what they changed.
//! Without a system the projects are samples and the agents have no programs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::terminal::{Terminal, TerminalOptions};
use g1::ui::{
    Action, Align, Cursor, Cx, DialogError, Element, ElementId, FileDialog, FileDialogHandle,
    FileDialogKind, Key, TextField, View, Visual, column, div, label, row, scroll_y, spacer,
};
use g1::uic::{
    Mode, Size, ThemePreset, Tone, UiIcon, Variant, alert_dialog, badge, btn, btn_outline,
    btn_primary, callout, card, current_theme, dialog_card, empty_state, field, heading, kbd,
    menu_item, modal_backdrop, muted, number_stepper, ornate, overline, progress_bar,
    resizable_split, segmented, select_scrolling, settings_row, settings_section,
    sidebar_item_ui_icon, sidebar_toggle, switch_toggle, text_field, tr, ui_icon, ui_icon_button,
};
use tess_ui::{Appearance, section_header};

use crate::about::{self, Limit, Model};
use crate::away::{self, Failure, Session, What};
use crate::changes::{self, Changes, Scene, Wish, counts, dismissed, menu_below, tip};
use crate::devices::{Devices, State, ask, is_address};
use crate::files;
use crate::git;
use crate::keys::{Shortcuts, is_modifier};
use crate::kind::{Kind, Launch, Own, token};
use crate::loaded::Loaded;
use crate::pane::{self, Pane, Shell, short};
use crate::plugin::{self, Act, Link, PLUGINS};
use crate::project::{self, Agent, Away, Folder, Project, Settings, Store, WIDTHS};
use crate::strip;
use crate::team::{self, Member, Office, Place};
use crate::tidy::{self, BuildFolder, Leftover, Survey, size};
use crate::work::{self, Checkout, Op, Unsaved};
use tess_code_executor::protocol::{Info, Program, Request};

const NEXT: Action = Action::new(1);
const PREVIOUS: Action = Action::new(2);
const WIDER: Action = Action::new(3);
const NARROWER: Action = Action::new(4);
const TERMINAL: Action = Action::new(5);
const CHANGES: Action = Action::new(6);
/// In the order of [`Shortcuts`].
const ACTIONS: [Action; Shortcuts::COUNT] = [NEXT, PREVIOUS, WIDER, NARROWER, TERMINAL, CHANGES];

/// Where the key between the two views is in [`ACTIONS`].
const TURN: usize = 5;
const SIDEBAR: f32 = 220.0;
/// How often the theme is read again.
/// How long after the app opens it cleans up, and how often after that.
const TIDY_FIRST: Duration = Duration::from_mins(1);
const TIDY: Duration = Duration::from_mins(30);
/// How old the sizes on the page of the folders may be.
const SURVEY: Duration = Duration::from_mins(1);
/// How old what is left of the plans may be while its page is open.
const USAGE: Duration = Duration::from_mins(2);
const REFRESH: Duration = Duration::from_secs(3);

/// What the app uses of the computer.
pub(crate) struct System {
    pub store: Store,
    /// The file of the settings.
    pub settings: PathBuf,
    pub socket: PathBuf,
    /// Where agents make files for pages, a folder for each. They last as long as the sessions.
    pub pages: PathBuf,
    /// Whether the app has a theme setting, because the desktop has no theme of TessOS.
    pub own_theme: bool,
    /// This program, which agents run for the tools.
    pub program: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The agents of the chosen project.
    Agents,
    /// What they changed, and git.
    Changes,
    /// Its folders and files for agents.
    Folders,
    NewProject,
    /// What is left of the owner's plans.
    Usage,
    Settings,
}

/// What a folder of the chosen project has, read when the page opens and after each change.
struct Details {
    folder: Folder,
    branch: String,
    /// The files for agents the app keeps for it.
    stored: Vec<String>,
    /// The ones that are in the folder itself.
    found: Vec<String>,
}

/// What a finished job brings back.
enum Done {
    /// The worktrees of a new agent are there.
    Made {
        project: String,
        name: String,
        kind: Kind,
        model: String,
        away: Option<Away>,
    },
    /// A closed agent's worktrees are gone, except these.
    Removed { kept: Vec<String> },
    /// What was cleaned up, a line for each thing.
    Cleaned(Vec<String>),
    /// The owner's work on a checkout of `project` is done.
    Git {
        project: String,
        op: Op,
        told: String,
    },
}

/// What the owner is about to close.
#[derive(Debug, Clone, PartialEq)]
enum Leaving {
    Agent(String),
    App,
}

/// The question before closing, once what would be left behind is known.
#[derive(Debug, Clone, PartialEq)]
struct Goodbye {
    leaving: Leaving,
    /// Work that isn't committed or merged and programs that run, a line for each.
    open: Vec<String>,
}

/// A device that is being added, updated or removed, by `tess-code` in a terminal.
struct Setup {
    title: String,
    terminal: Terminal,
    /// Whether it worked, once it ended.
    ended: Option<bool>,
}

/// The unsaved work in some checkouts, by the name of their project.
type Found = Result<Vec<(String, Unsaved)>, String>;

pub(crate) struct Code {
    system: Option<System>,
    look: Appearance,
    settings: Settings,
    arguments: Vec<TextField>,
    /// The command and the arguments for resuming of each program the owner added.
    own: Vec<[TextField; 2]>,
    /// The name, command and arguments for resuming of one to add.
    adding: [TextField; 3],
    /// The name and address of a device to add.
    new_device: [TextField; 2],
    setup: Option<Setup>,
    /// Which of the lists for the theme is open.
    list: Option<usize>,
    /// The shortcut whose new keys are waited for.
    recording: Option<usize>,
    /// Why the keys for this shortcut were refused.
    refused: Option<(usize, String)>,
    projects: Vec<Project>,
    /// The chosen project.
    chosen: usize,
    page: Page,
    /// The open agents of each project that was opened, in the order of its agents.
    panes: HashMap<String, Vec<Pane>>,
    /// The focused column of each project.
    focus: HashMap<String, usize>,
    /// The focused column gets the keyboard in the next frame.
    refocus: bool,
    collapsed: bool,
    office: Office,
    job: Option<Receiver<Result<Done, String>>>,
    busy: String,
    error: String,
    note: String,
    details: Vec<Details>,
    folder: TextField,
    name: TextField,
    /// The dialog that is open for a folder, and the page and project it was opened from.
    picking: Option<(Page, usize, FileDialogHandle)>,
    changes: Changes,
    /// The menu of programs for a new agent is open.
    starting: bool,
    /// The models of each program by its id, asked for when one can be started.
    models: HashMap<String, Loaded<(), Vec<Model>>>,
    /// The model chosen in each list of models, by the id of the list.
    picked: HashMap<String, String>,
    /// The list of models that is open.
    model_list: Option<String>,
    /// What is left of the plan of each program by its id, and the time it was asked for.
    usage: HashMap<String, Loaded<Instant, Vec<Limit>>>,
    usage_at: Instant,
    /// Looking for unsaved work before something closes.
    looking: Option<(Leaving, Receiver<Found>)>,
    history_open: bool,
    goodbye: Option<Goodbye>,
    /// The window closes in the next frame.
    leave: bool,
    removing: bool,
    /// What is known to take space, and when it was measured.
    survey: Survey,
    surveyed: Option<Instant>,
    /// A survey that runs, and whether to clean up after it.
    surveying: Option<(bool, Receiver<Survey>)>,
    /// When to clean up next.
    tidy_at: Option<Instant>,
    /// The closed agent whose unmerged work is about to be deleted.
    discarding: Option<Leftover>,
    build_names: TextField,
    checked: Instant,
}

/// `typed` with `~` as the owner's home.
fn expand(typed: &str) -> PathBuf {
    let typed = typed.trim();
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    match typed.strip_prefix('~') {
        Some(rest) => home().join(rest.trim_start_matches('/')),
        None if typed.is_empty() => home(),
        None => typed.into(),
    }
}

/// A program in the menu for a new agent, with its models beside it.
fn start_row(item: Element, models: Option<Element>) -> Element {
    row()
        .gap(6.0)
        .align_center()
        .child(item.grow(1.0))
        .children(models)
}

fn no_programs() -> String {
    tr!("Install Claude Code, Codex, Antigravity or OpenCode, or add a program under Settings.")
}

fn limit_row(limit: &Limit) -> Element {
    let tone = match limit.left {
        left if left < 0.1 => Tone::Danger,
        left if left < 0.25 => Tone::Warning,
        _ => Tone::Success,
    };
    let percent = format!("{:.0}", limit.left * 100.0);
    let percent = tr!("{percent}% left", percent = percent);
    let control = row()
        .gap(12.0)
        .align_center()
        .child(
            row()
                .width(200.0)
                .child(progress_bar(limit.left, tone).grow(1.0)),
        )
        .child(
            row()
                .width(64.0)
                .child(label(percent).text_size(12.5).nowrap()),
        );
    settings_row(&limit.name, &limit.resets, control)
}

fn own_fields(own: &Own) -> [TextField; 2] {
    [TextField::new(&own.command), TextField::new(&own.resume)]
}

fn samples() -> Vec<Project> {
    let folder = |name: &str| Folder {
        name: name.into(),
        path: format!("/home/alex/{name}").into(),
    };
    let agent = |name: &str, kind| Agent {
        name: name.into(),
        kind,
        session: "sample".into(),
        model: String::new(),
        started: false,
        width: 0.5,
        away: None,
    };
    let away = Away {
        device: "mac".into(),
        id: "sample".into(),
    };
    vec![
        Project {
            id: "garden".into(),
            name: "garden".into(),
            folders: vec![folder("garden"), folder("seeds")],
            agents: vec![
                agent("claude", Kind::Claude),
                agent("codex", Kind::Codex),
                Agent {
                    away: Some(away),
                    ..agent("claude-2", Kind::Claude)
                },
            ],
            devices: vec!["mac".into()],
            plugins: Vec::new(),
            unseen_models: false,
        },
        Project {
            id: "website".into(),
            name: "website".into(),
            folders: vec![folder("website")],
            agents: Vec::new(),
            devices: Vec::new(),
            plugins: Vec::new(),
            unseen_models: false,
        },
        Project {
            id: "poster".into(),
            name: "poster".into(),
            folders: vec![folder("poster")],
            agents: vec![agent("claude", Kind::Claude)],
            devices: Vec::new(),
            plugins: vec!["preview".into()],
            unseen_models: false,
        },
    ]
}

/// Who the commits of the repository in `dir` are by, for an agent on a device that doesn't know.
fn author(dir: &Path) -> Vec<(String, String)> {
    let mut variables = Vec::new();
    for (key, end) in [("user.name", "NAME"), ("user.email", "EMAIL")] {
        if let Ok(value) = git::git(dir, &["config", key]) {
            for who in ["AUTHOR", "COMMITTER"] {
                variables.push((format!("GIT_{who}_{end}"), value.clone()));
            }
        }
    }
    variables
}

/// `command` as a device gets it.
fn sent(command: &std::process::Command, environment: &[(String, String)]) -> Program {
    let text = |text: &std::ffi::OsStr| text.to_string_lossy().into_owned();
    let own = command.get_envs();
    let own = own.filter_map(|(name, value)| Some((text(name), text(value?))));
    Program {
        name: text(command.get_program()),
        arguments: command.get_args().map(text).collect(),
        environment: environment.iter().cloned().chain(own).collect(),
    }
}

/// The id of the page beside an agent, which has the keyboard after a click.
fn page_id(project: &str, agent: &str) -> String {
    format!("page {project} {agent}")
}

/// Opens a file, folder or address in the desktop's own program for it.
pub(crate) fn open_outside(target: &std::ffi::OsStr) -> Result<(), String> {
    let opened = std::process::Command::new("xdg-open").arg(target).spawn();
    let mut child = opened.map_err(|e| {
        tr!(
            "can't open {target}: {error}",
            target = target.to_string_lossy(),
            error = e
        )
    })?;
    // Waiting for it keeps no process behind.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn away_agents(project: &Project) -> Vec<String> {
    let away = project.agents.iter().filter(|agent| agent.away.is_some());
    away.map(|agent| agent.name.clone()).collect()
}

/// Removes the folders where commands of an agent ran, on the devices that are connected.
fn forget_runs(devices: &Devices, project: &Project, agent: &str) {
    for device in &project.devices {
        if devices.is_ready(device)
            && let Ok((conn, _)) = devices.connect(device)
        {
            let close = Request::Close {
                project: project.id.clone(),
                agent: agent.into(),
                seen: Vec::new(),
            };
            drop(ask::<()>(&conn, &close));
        }
    }
}

fn state_line(state: &State) -> String {
    match state {
        State::Idle => tr!("Not used yet"),
        State::Connecting => tr!("Connecting…"),
        State::Ready(info) => tr!("Connected: {system}", system = info.system()),
        State::Failed(error) => tr!("Not connected: {error}", error = error),
    }
}

impl Code {
    pub(crate) fn new(system: Option<System>, look: Appearance) -> Code {
        let settings = system.as_ref().map_or_else(Settings::default, |system| {
            Settings::parse(&std::fs::read_to_string(&system.settings).unwrap_or_default())
        });
        let build_names = TextField::new(&settings.build_names);
        let projects = system
            .as_ref()
            .map_or_else(samples, |system| system.store.load());
        Code {
            page: if projects.is_empty() {
                Page::NewProject
            } else {
                Page::Agents
            },
            arguments: settings.arguments.iter().map(TextField::new).collect(),
            own: settings.own.iter().map(own_fields).collect(),
            adding: ["Qwen", "qwen --verbose", "--continue"]
                .map(|example| TextField::default().with_placeholder(example)),
            look: match &system {
                Some(system) if system.own_theme => settings.look,
                _ => look,
            },
            changes: Changes::new(system.is_none()),
            new_device: ["mac", "me@10.0.0.2"]
                .map(|example| TextField::default().with_placeholder(example)),
            setup: None,
            office: Office::new(match &system {
                Some(_) => Devices::default(),
                None => Devices::sample(),
            }),
            system,
            list: None,
            recording: None,
            refused: None,
            settings,
            projects,
            chosen: 0,
            panes: HashMap::new(),
            focus: HashMap::new(),
            refocus: true,
            collapsed: false,
            job: None,
            busy: String::new(),
            error: String::new(),
            note: String::new(),
            details: Vec::new(),
            folder: TextField::default().with_placeholder("~/Dev/website"),
            name: TextField::default(),
            picking: None,
            starting: false,
            models: HashMap::new(),
            picked: HashMap::new(),
            model_list: None,
            usage: HashMap::new(),
            usage_at: Instant::now(),
            looking: None,
            history_open: false,
            goodbye: None,
            leave: false,
            removing: false,
            survey: Survey::default(),
            surveyed: None,
            surveying: None,
            tidy_at: None,
            discarding: None,
            build_names,
            checked: Instant::now(),
        }
    }

    /// Starts answering agents and opens the first project.
    pub(crate) fn open(&mut self) -> Result<(), String> {
        if let Some(system) = &self.system {
            self.office.open(&system.socket)?;
            self.office.open_devices(system.store.devices());
            self.tidy_at = Some(Instant::now() + TIDY_FIRST);
        } else {
            self.survey = Survey::sample();
            let mut team = self.office.team();
            team.record(
                "garden",
                "claude",
                "codex",
                "Can you check the seed import?",
            );
            team.record(
                "garden",
                "codex",
                "claude",
                "The import tests pass. I added a check for duplicate seeds.",
            );
            team.pages_mut("poster", "claude").show(plugin::sample());
        }
        self.look_for_programs();
        for project in &self.projects {
            let mut team = self.office.team();
            team.allow(&project.id, &project.devices);
            team.use_plugins(&project.id, &project.plugins);
            team.show_models(&project.id, !project.unseen_models);
        }
        if !self.projects.is_empty() {
            self.choose(0);
        }
        Ok(())
    }

    fn look_for_programs(&self) {
        self.office.devices.look_for(self.settings.program_names());
    }

    fn clear(&mut self) {
        self.error.clear();
        self.note.clear();
    }

    fn fail(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.error = error;
        }
    }

    fn id(&self) -> String {
        self.projects
            .get(self.chosen)
            .map_or_else(String::new, |project| project.id.clone())
    }

    fn save(&mut self, at: usize) {
        if let Some(system) = &self.system {
            let saved = system.store.save(&self.projects[at]);
            self.fail(saved);
        }
    }

    /// Shows a project. The first time, its files are linked and its agents go on.
    fn choose(&mut self, at: usize) {
        self.clear();
        self.chosen = at;
        self.page = Page::Agents;
        self.refocus = true;
        let project = self.projects[at].clone();
        if self.panes.contains_key(&project.id) {
            return;
        }
        self.panes.insert(project.id.clone(), Vec::new());
        if self.system.is_some() && !self.settings.keep_conversations {
            // Those on other devices never stopped.
            let agents = self.projects[at].agents.iter_mut();
            for agent in agents.filter(|agent| agent.away.is_none()) {
                agent.session = agent.kind.new_session();
                agent.started = false;
            }
        }
        self.link(at);
        for index in 0..project.agents.len() {
            self.start(at, index);
        }
    }

    fn link(&mut self, at: usize) {
        let Some(system) = &self.system else {
            return;
        };
        match system.store.link(&self.projects[at]) {
            Ok(blocked) if blocked.is_empty() => {}
            Ok(blocked) => {
                self.note = tr!(
                    "These are in the folder itself, so the app's own are not used there: {files}.",
                    files = blocked.join(", ")
                );
            }
            Err(error) => self.error = error,
        }
    }

    /// Starts the program of an agent, or starts it again.
    fn start(&mut self, at: usize, index: usize) {
        let project = &self.projects[at];
        let agent = project.agents[index].clone();
        let boss = index == 0;
        let resume = agent.started && self.settings.resumes(&agent.kind);
        let (started, failure) = match self.spawn(project, &agent, resume) {
            Ok(Some((terminal, failure))) => (Ok(Some(terminal)), failure),
            Ok(None) => (Ok(None), None),
            Err(error) => (Err(error), None),
        };
        let mut pane = Pane::new(resume, started);
        pane.failure = failure;
        let introduce = |office: &Office, name: &str| {
            let mut team = office.team();
            if let Some(member) = team.member(&project.id, name) {
                let text = team.introduction(&member);
                drop(team.post(&project.id, name, "the Code app", &text));
            }
        };
        if self.system.is_some() {
            // Programs that take the tools get this from them, and an agent alone is an ordinary
            // session. The owner's programs have no option for the project's other folders.
            let folders = matches!(agent.kind, Kind::Own(_)) && project.folders.len() > 1;
            let pages = !project.plugins.is_empty() && agent.away.is_none();
            let concerns = !boss || project.agents.len() > 1 || folders || pages;
            // On a device it gets no plugin.
            let has_rules = agent.kind == Kind::Antigravity && agent.away.is_none();
            if !resume && concerns && !agent.kind.has_tools() && !has_rules {
                introduce(&self.office, &agent.name);
            }
            let first = &project.agents[0];
            if index == 1
                && !agent.started
                && !first.kind.has_tools()
                && first.kind != Kind::Antigravity
            {
                introduce(&self.office, &first.name);
            }
        }
        let ran = pane.terminal.is_some();
        let panes = self.panes.entry(project.id.clone()).or_default();
        if index < panes.len() {
            pane.shell = panes[index].shell.take();
            pane.beside = std::mem::take(&mut panes[index].beside);
            panes[index] = pane;
        } else {
            panes.push(pane);
        }
        if ran && !agent.started {
            self.projects[at].agents[index].started = true;
            self.save(at);
        }
        self.refocus = true;
    }

    fn spawn(
        &self,
        project: &Project,
        agent: &Agent,
        resume: bool,
    ) -> Result<Option<(Terminal, Option<Failure>)>, String> {
        let Some(system) = &self.system else {
            return Ok(None);
        };
        let places = system.store.places(project, &agent.name);
        let token = token();
        if !resume {
            self.forget_pages(&project.id, &agent.name);
        }
        let pages = if project.plugins.is_empty() || agent.away.is_some() {
            None
        } else {
            let pages = system.pages.join(&project.id).join(&agent.name);
            std::fs::create_dir_all(&pages).map_err(|e| {
                tr!(
                    "can't make {path}: {error}",
                    path = pages.display(),
                    error = e
                )
            })?;
            Some(pages)
        };
        let member = Member {
            token: token.clone(),
            project: project.id.clone(),
            name: agent.name.clone(),
            program: self.settings.name(&agent.kind),
            branch: project::branch(&agent.name),
            has_tools: agent.kind.has_tools(),
            away: agent.away.clone(),
            places: project
                .folders
                .iter()
                .zip(&places)
                .map(|(folder, path)| Place {
                    name: folder.name.clone(),
                    path: path.clone(),
                    origin: (*path != folder.path).then(|| folder.path.clone()),
                })
                .collect(),
            pages: pages.clone(),
            inbox: Vec::new(),
        };
        self.office.team().join(member.clone());
        if let Some(away) = &agent.away {
            let session = self.session_on(system, project, agent, member, away, resume)?;
            let (terminal, failure) = session.show(self.options())?;
            return Ok(Some((terminal, Some(failure))));
        }
        let (program, extra) = self.settings.program(&agent.kind, resume)?;
        let mut tools = vec![
            system.program.to_string_lossy().into_owned(),
            "mcp".into(),
            "--socket".into(),
            system.socket.to_string_lossy().into_owned(),
            "--agent".into(),
            token.clone(),
        ];
        if !project.devices.is_empty() {
            tools.push("--devices".into());
        }
        if pages.is_some() {
            tools.push("--pages".into());
            if project
                .plugins
                .iter()
                .any(|id| id == crate::model::PLUGIN.id)
            {
                tools.push("--models".into());
            }
        }
        let config_dir = if agent.kind == Kind::Antigravity {
            let dir = system.store.agent_dir(&project.id, &agent.name);
            let rules = {
                let team = self.office.team();
                team.member(&project.id, &agent.name)
                    .map(|member| team.introduction(&member))
                    .unwrap_or_default()
            };
            crate::kind::write_antigravity_rules(&dir, &rules)?;
            Some(dir)
        } else {
            None
        };
        let mut command = agent.kind.command(&Launch {
            program: &program,
            extra: &extra,
            folders: &places,
            session: &agent.session,
            model: &agent.model,
            resume,
            tools: &tools,
            config_dir: config_dir.as_deref(),
            pages: pages.as_deref(),
        });
        command
            .env(team::SOCKET, &system.socket)
            .env(team::AGENT, &token)
            .env_remove("CLAUDECODE");
        // The commands are in the agent's PATH also when the app isn't installed.
        let own = system.program.parent().map(Path::to_owned);
        let path = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = std::env::join_paths(std::env::split_paths(&path).chain(own)) {
            command.env("PATH", path);
        }
        Terminal::spawn(command, self.options())
            .map(|terminal| Some((terminal, None)))
            .map_err(|e| {
                tr!(
                    "{program} doesn't start: {error}",
                    program = self.settings.name(&agent.kind),
                    error = e
                )
            })
    }

    /// Closes the pages of an agent and deletes the files it made for them.
    fn forget_pages(&self, project: &str, agent: &str) {
        self.office.team().pages_mut(project, agent).close(|_| true);
        if let Some(system) = &self.system {
            drop(std::fs::remove_dir_all(
                system.pages.join(project).join(agent),
            ));
        }
    }

    fn options(&self) -> TerminalOptions {
        pane::options(self.look, self.settings.font_size)
    }

    /// What starts an agent on its device, or finds it running there.
    fn session_on(
        &self,
        system: &System,
        project: &Project,
        agent: &Agent,
        member: Member,
        away: &Away,
        resume: bool,
    ) -> Result<Session, String> {
        let name = self.settings.name(&agent.kind);
        let (program, extra) = self
            .settings
            .program_elsewhere(&agent.kind, resume)
            .ok_or_else(|| tr!("{name} isn't one of the programs.", name = name))?;
        let mut files = Vec::new();
        let repositories = away::repositories(&member);
        for (folder, _) in &repositories {
            if let Some(folder) = project.folders.iter().find(|f| f.name == *folder) {
                let store = system.store.files(&project.id, folder);
                files.extend(files::copies(&store, &folder.name)?);
            }
        }
        let environment = repositories.first().map(|(_, dir)| author(dir));
        let environment = environment.unwrap_or_default();
        let (kind, model, session, device) = (
            agent.kind.clone(),
            agent.model.clone(),
            agent.session.clone(),
            away.device.clone(),
        );
        let make = move |info: &Info, folders: &[PathBuf], token: &str| {
            // An absolute path is looked for when it starts.
            if !program.contains(['/', '\\']) && !info.programs.contains(&program) {
                return Err(tr!(
                    "{name} isn't installed on {device}. Install it there and sign in once.",
                    name = name,
                    device = device
                ));
            }
            let command = kind.command(&Launch {
                program: Path::new(&program),
                extra: &extra,
                folders,
                session: &session,
                model: &model,
                resume,
                tools: &[
                    info.executor.clone(),
                    "mcp".into(),
                    "--agent".into(),
                    token.into(),
                ],
                config_dir: None,
                pages: None,
            });
            Ok(sent(&command, &environment))
        };
        Ok(Session {
            office: self.office.clone(),
            away: away.clone(),
            member,
            what: What::Agent {
                conversation: agent.session.clone(),
                files,
                make: Box::new(make),
            },
        })
    }

    /// Runs `task` on a thread; git takes a while in a large repository.
    fn run(&mut self, busy: String, task: impl FnOnce() -> Result<Done, String> + Send + 'static) {
        let (send, receive) = mpsc::channel();
        self.busy = busy;
        self.job = Some(receive);
        std::thread::spawn(move || drop(send.send(task())));
    }

    /// Starts another agent, on this computer or on a device.
    fn new_agent(&mut self, kind: Kind, model: String, device: Option<String>) {
        self.clear();
        let project = self.projects[self.chosen].clone();
        let id = project.id.clone();
        let store = self.system.as_ref().map(|system| system.store.clone());
        let Some(store) = store else {
            let name = format!("{}-{}", kind.id(), project.agents.len() + 1);
            let away = device.map(|device| Away {
                device,
                id: name.clone(),
            });
            self.add(&id, name, kind, model, away);
            return;
        };
        if project.agents.is_empty() {
            let name = store.agent_name(&project, &kind);
            self.add(&id, name, kind, model, None);
            return;
        }
        self.run(tr!("Making worktrees…"), move || {
            let name = store.agent_name(&project, &kind);
            store.make_worktrees(&project, &name)?;
            let away = device.map(|device| Away {
                device,
                id: format!("{name}-{}", token().split('-').next().unwrap_or_default()),
            });
            Ok(Done::Made {
                away,
                project: id,
                name,
                kind,
                model,
            })
        });
    }

    fn add(&mut self, project: &str, name: String, kind: Kind, model: String, away: Option<Away>) {
        let Some(at) = self.projects.iter().position(|p| p.id == project) else {
            return;
        };
        let agents = &mut self.projects[at].agents;
        agents.push(Agent {
            name,
            session: kind.new_session(),
            kind,
            model,
            started: false,
            width: self.settings.width as f32 / 100.0,
            away,
        });
        let index = agents.len() - 1;
        self.focus.insert(project.into(), index);
        self.save(at);
        self.start(at, index);
    }

    /// Closes an agent for good. Its work stays unless it is merged.
    fn close(&mut self, name: &str) {
        self.clear();
        let at = self.chosen;
        let id = self.id();
        let Some(index) = self.projects[at].agents.iter().position(|a| a.name == name) else {
            return;
        };
        let project = self.projects[at].clone();
        self.projects[at].agents.remove(index);
        if let Some(panes) = self.panes.get_mut(&id).filter(|panes| index < panes.len()) {
            panes.remove(index);
        }
        self.forget_pages(&id, name);
        let member = self.office.team().member(&id, name);
        self.office.team().leave(&id, name);
        self.save(at);
        let focus = self.focus.entry(id).or_default();
        *focus = focus.saturating_sub(usize::from(*focus >= index && *focus > 0));
        self.refocus = true;
        let store = self.system.as_ref().map(|system| system.store.clone());
        if let Some(store) = store.filter(|_| index > 0) {
            let name = name.to_owned();
            let office = self.office.clone();
            self.run(tr!("Removing worktrees…"), move || {
                let left = member.and_then(|member| match member.away {
                    Some(_) => away::close(&office, &member).err(),
                    None => {
                        forget_runs(&office.devices, &project, &name);
                        None
                    }
                });
                let mut kept = store.remove_worktrees(&project, &name);
                kept.extend(left);
                Ok(Done::Removed { kept })
            });
        }
    }

    /// Starts an agent whose program ended.
    fn restart(&mut self, at: usize, index: usize, fresh: bool) {
        if fresh {
            let agent = &mut self.projects[at].agents[index];
            agent.session = agent.kind.new_session();
            agent.started = false;
        }
        self.start(at, index);
    }

    fn poll(&mut self, cx: &mut Cx) {
        self.office.set_waker(cx.waker());
        self.poll_dialog();
        self.poll_leaving(cx);
        if let Some(job) = &self.job {
            match job.try_recv() {
                Err(TryRecvError::Empty) => cx.request_redraw_after(Duration::from_millis(80)),
                other => {
                    self.changes.look_again();
                    self.job = None;
                    self.busy.clear();
                    match other {
                        Ok(Ok(Done::Made {
                            project,
                            name,
                            kind,
                            model,
                            away,
                        })) => self.add(&project, name, kind, model, away),
                        Ok(Ok(Done::Removed { kept })) => {
                            self.surveyed = None;
                            self.note = kept.join("\n");
                        }
                        Ok(Ok(Done::Cleaned(gone))) => {
                            self.surveyed = None;
                            if !gone.is_empty() && self.note.is_empty() {
                                self.note = tr!("Cleaned up: {items}.", items = gone.join(", "));
                            }
                        }
                        Ok(Ok(Done::Git { project, op, told })) => {
                            if matches!(op, Op::Commit { .. }) {
                                self.changes.committed();
                            }
                            // Another branch can bring or lack files the app links.
                            if op.moves_files()
                                && let Some(at) = self.projects.iter().position(|p| p.id == project)
                            {
                                self.link(at);
                            }
                            if self.note.is_empty() {
                                self.note = told;
                            }
                        }
                        Ok(Err(error)) => self.error = error,
                        Err(_) => self.error = tr!("The command stopped."),
                    }
                }
            }
        }
        if self.system.is_none() {
            return;
        }
        self.poll_survey();
        let mut unresumed = Vec::new();
        for (at, project) in self.projects.iter().enumerate() {
            let Some(panes) = self.panes.get_mut(&project.id) else {
                continue;
            };
            for (index, (agent, pane)) in project.agents.iter().zip(panes).enumerate() {
                if pane.check() {
                    unresumed.push((at, index));
                }
                let waiting = self.office.team().waiting(&project.id, &agent.name);
                if let Some(time) = pane.deliver(&waiting, &agent.kind) {
                    cx.request_redraw_after(time);
                }
            }
        }
        for (at, index) in unresumed {
            self.restart(at, index, true);
        }
        if self.checked.elapsed() >= REFRESH {
            self.checked = Instant::now();
            if self.system.as_ref().is_some_and(|system| !system.own_theme) {
                self.look = Appearance::load();
            }
        }
        cx.request_redraw_after(REFRESH);
    }

    /// Gives every terminal the colors of the theme, which may have changed.
    fn recolor(&mut self) {
        let colors = pane::colors(self.look);
        let panes = self.panes.values_mut().flatten().flat_map(|pane| {
            let shell = pane
                .shell
                .as_mut()
                .and_then(|shell| shell.terminal.as_mut());
            pane.terminal.as_mut().into_iter().chain(shell)
        });
        let setup = self.setup.as_mut().map(|setup| &mut setup.terminal);
        for terminal in panes.chain(setup) {
            if let Err(error) = terminal.set_colors(colors) {
                self.error = tr!(
                    "A terminal can't take the theme's colors: {error}",
                    error = error
                );
            }
        }
    }

    /// Measures what takes space when it is time to, and cleans up.
    fn poll_survey(&mut self) {
        if let Some((tidies, survey)) = &self.surveying {
            let tidies = *tidies;
            match survey.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.surveying = None,
                // Worktrees are made by jobs, so while none runs every one there has its agent.
                Ok(_) if self.job.is_some() => {
                    self.surveying = None;
                    if tidies {
                        self.tidy_at = Some(Instant::now());
                    }
                }
                Ok(survey) => {
                    self.surveying = None;
                    self.survey = survey;
                    self.surveyed = Some(Instant::now());
                    if tidies {
                        self.tidy();
                    }
                }
            }
            return;
        }
        let tidies = self.tidy_at.is_some_and(|at| Instant::now() >= at);
        let is_old = self.surveyed.is_none_or(|at| at.elapsed() >= SURVEY);
        let Some(system) = self.system.as_ref().filter(|_| self.job.is_none()) else {
            return;
        };
        if tidies || self.page == Page::Folders && is_old {
            let (send, receive) = mpsc::channel();
            let (store, projects) = (system.store.clone(), self.projects.clone());
            let names = self.settings.rules().names;
            std::thread::spawn(move || drop(send.send(tidy::survey(&store, &projects, &names))));
            self.surveying = Some((tidies, receive));
            if tidies {
                self.tidy_at = Some(Instant::now() + TIDY);
            }
        }
    }

    fn tidy(&mut self) {
        let rules = self.settings.rules();
        let is_large = |bytes| rules.limit.is_some_and(|limit| bytes > limit);
        let leftovers = &self.survey.leftovers;
        if leftovers.iter().all(|left| !left.work.is_empty())
            && !self
                .survey
                .build
                .iter()
                .any(|folder| is_large(folder.bytes))
        {
            return;
        }
        let survey = self.survey.clone();
        self.clean_up(move |store, projects| Ok(tidy::clean(store, projects, &survey, &rules)));
    }

    /// Runs `task`, which deletes something and says what.
    fn clean_up(
        &mut self,
        task: impl FnOnce(&Store, &[Project]) -> Result<Vec<String>, String> + Send + 'static,
    ) {
        let Some(system) = &self.system else {
            self.note = tr!("These are samples, so nothing is deleted.");
            return;
        };
        let (store, projects) = (system.store.clone(), self.projects.clone());
        self.run(tr!("Cleaning up…"), move || {
            task(&store, &projects).map(Done::Cleaned)
        });
    }

    /// The repositories of a project as each of its agents has them.
    fn checkouts(&self, project: &Project) -> Vec<Checkout> {
        let folders = project.folders.iter();
        let folders: Vec<(String, PathBuf)> = folders
            .map(|folder| (folder.name.clone(), folder.path.clone()))
            .collect();
        let agents: Vec<String> = project.agents.iter().map(|a| a.name.clone()).collect();
        let own = || folders.iter().map(|(_, path)| path.clone()).collect();
        let places = |agent: &str| match &self.system {
            _ if agent.is_empty() || project.is_boss(agent) => own(),
            Some(system) => system.store.places(project, agent),
            None => folders
                .iter()
                .map(|(name, _)| Path::new("/home/alex/worktrees").join(agent).join(name))
                .collect(),
        };
        let is_repository = |path: &Path| self.system.is_none() || path.join(".git").exists();
        changes::checkouts(&folders, &agents, places, is_repository)
    }

    /// Looks for unsaved work and asks before closing if there is any.
    fn take_leave(&mut self, leaving: Leaving) {
        let projects: Vec<&Project> = match &leaving {
            Leaving::Agent(_) => self.projects.get(self.chosen).into_iter().collect(),
            Leaving::App => {
                let open = |project: &&Project| self.panes.contains_key(&project.id);
                self.projects.iter().filter(open).collect()
            }
        };
        let mut all: Vec<(String, Vec<Checkout>)> = Vec::new();
        for project in projects {
            let mut checkouts = self.checkouts(project);
            if let Leaving::Agent(name) = &leaving {
                checkouts.retain(|checkout| checkout.agent == *name);
            }
            // Agents on devices go on without the app.
            if leaving == Leaving::App {
                let away = away_agents(project);
                checkouts.retain(|checkout| !away.contains(&checkout.agent));
            }
            all.push((project.name.clone(), checkouts));
        }
        let member = match &leaving {
            Leaving::Agent(name) => self.office.team().member(&self.id(), name),
            Leaving::App => None,
        };
        let office = self.office.clone();
        let (send, receive) = mpsc::channel();
        self.looking = Some((leaving, receive));
        let look = move || {
            if let Some(member) = member {
                away::bring(&office, &member)?;
            }
            let mut found = Vec::new();
            for (project, checkouts) in all {
                let unsaved = work::unsaved(&checkouts)?;
                found.extend(unsaved.into_iter().map(|one| (project.clone(), one)));
            }
            Ok(found)
        };
        if self.system.is_none() {
            drop(send.send(Ok(Vec::new())));
            return;
        }
        std::thread::spawn(move || drop(send.send(look())));
    }

    fn poll_leaving(&mut self, cx: &mut Cx) {
        if self.leave {
            cx.close();
        }
        let Some((_, receive)) = &self.looking else {
            return;
        };
        let found = match receive.try_recv() {
            Err(TryRecvError::Empty) => return cx.request_redraw_after(Duration::from_millis(80)),
            Err(TryRecvError::Disconnected) => Err(tr!("Looking for unsaved work stopped.")),
            Ok(found) => found,
        };
        let Some((leaving, _)) = self.looking.take() else {
            return;
        };
        let open = self.left_open(&leaving, found);
        if leaving == Leaving::App && open.is_empty() {
            cx.close();
        } else {
            self.goodbye = Some(Goodbye { leaving, open });
        }
        cx.request_redraw();
    }

    /// What closing would leave behind or end, a line for each.
    fn left_open(&self, leaving: &Leaving, found: Found) -> Vec<String> {
        let mut open = Vec::new();
        let several = self.panes.len() > 1;
        let who = |project: &str, agent: &str| match (leaving, agent) {
            (Leaving::Agent(_), _) => String::new(),
            (Leaving::App, "") => format!("{project}: "),
            (Leaving::App, agent) if several => format!("{project}, {agent}: "),
            (Leaving::App, agent) => format!("{agent}: "),
        };
        match found {
            Ok(found) => {
                for (project, mut unsaved) in found {
                    // A branch keeps its commits, and the agent comes back to them.
                    if *leaving == Leaving::App {
                        unsaved.commits = 0;
                    }
                    if unsaved.files + unsaved.commits > 0 {
                        open.push(format!("{}{unsaved}", who(&project, &unsaved.agent)));
                    }
                }
            }
            Err(error) => open.push(tr!(
                "Unsaved work can't be looked for: {error}",
                error = error
            )),
        }
        for (at, project) in self.projects.iter().enumerate() {
            let panes = self.panes.get(&project.id).into_iter().flatten();
            for (agent, pane) in project.agents.iter().zip(panes) {
                let closes = match leaving {
                    Leaving::Agent(name) => at == self.chosen && agent.name == *name,
                    Leaving::App => true,
                };
                if closes && pane.shell.as_ref().is_some_and(Shell::is_busy) {
                    let who = who(&project.name, &agent.name);
                    let running = tr!("a program runs in its terminal");
                    open.push(format!("{who}{running}"));
                }
            }
        }
        if *leaving == Leaving::App && self.job.is_some() {
            open.push(tr!(
                "{task} isn't finished",
                task = self.busy.trim_end_matches('…')
            ));
        }
        open
    }

    /// Does what the owner chose in the Changes view.
    fn grant(&mut self, wish: Wish) {
        self.clear();
        match wish {
            Wish::Tell { agent, text } => {
                let id = self.id();
                let sent = self.office.team().post(&id, &agent, "the Code app", &text);
                if sent.is_ok() {
                    self.note = tr!("{agent} gets this as a message.", agent = agent);
                }
                self.fail(sent);
            }
            Wish::Do(..) if self.system.is_none() => {
                self.note = tr!("These are sample projects, so nothing changes.");
            }
            Wish::Do(..) if self.job.is_some() => {}
            Wish::Do(checkout, op) => {
                let project = self.id();
                let office = self.office.clone();
                let member = office.team().member(&project, &checkout.agent);
                self.run(op.busy(), move || {
                    if let Some(member) = member {
                        away::bring(&office, &member)?;
                    }
                    let told = office.alone(|| {
                        let state = work::read(&checkout)?;
                        work::apply(&checkout, &state, &op)
                    })?;
                    Ok(Done::Git { project, op, told })
                });
            }
        }
    }

    fn read_details(&mut self) {
        let project = &self.projects[self.chosen];
        self.details = project
            .folders
            .iter()
            .map(|folder| {
                let Some(system) = &self.system else {
                    return Details {
                        folder: folder.clone(),
                        branch: "main".into(),
                        stored: vec!["AGENTS.md".into()],
                        found: vec![".claude".into()],
                    };
                };
                let store = system.store.files(&project.id, folder);
                let mut stored: Vec<String> = std::fs::read_dir(&store)
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                    .collect();
                stored.sort();
                Details {
                    folder: folder.clone(),
                    branch: git::branch(&folder.path),
                    stored,
                    found: files::found(&folder.path, &store),
                }
            })
            .collect();
    }

    fn sidebar(&mut self) -> Element {
        let toggle = sidebar_toggle("code-sidebar", &mut self.collapsed);
        if self.collapsed {
            let look = |page| {
                if self.page == page {
                    Variant::Secondary
                } else {
                    Variant::Ghost
                }
            };
            let usage = ui_icon_button("Usage", UiIcon::Gauge, look(Page::Usage), Size::Sm);
            let settings =
                ui_icon_button("Settings", UiIcon::Settings, look(Page::Settings), Size::Sm);
            if usage.clicked() {
                self.clear();
                self.page = Page::Usage;
            }
            if settings.clicked() {
                self.clear();
                self.page = Page::Settings;
            }
            return column()
                .width(48.0)
                .full_height()
                .padding(10.0)
                .gap(6.0)
                .align_center()
                .child(toggle)
                .child(spacer())
                .child(usage)
                .child(settings);
        }
        let mut list = column().gap(4.0);
        for at in 0..self.projects.len() {
            let project = &self.projects[at];
            let panes = self.panes.get(&project.id);
            let running = panes.map_or(0, |panes| {
                panes.iter().filter(|pane| pane.ended.is_none()).count()
            });
            let calls = panes.is_some_and(|panes| panes.iter().any(|pane| pane.attention));
            let count = match (running, calls) {
                (0, _) => String::new(),
                (n, true) => format!("{n} !"),
                (n, false) => n.to_string(),
            };
            let active = self.chosen == at
                && matches!(self.page, Page::Agents | Page::Changes | Page::Folders);
            let item = sidebar_item_ui_icon(
                &format!("project {}", project.id),
                UiIcon::Folder,
                &project.name,
                active,
                &count,
            );
            if item.clicked() {
                let page = self.page;
                self.choose(at);
                if page == Page::Changes {
                    self.page = page;
                }
            }
            list = list.child(item);
        }
        let new = sidebar_item_ui_icon(
            "New project",
            UiIcon::Plus,
            &tr!("New project"),
            self.page == Page::NewProject,
            "",
        );
        if new.clicked() {
            self.clear();
            self.page = Page::NewProject;
            self.folder.set_text("");
            self.name.set_text("");
        }
        let usage = sidebar_item_ui_icon(
            "Usage",
            UiIcon::Gauge,
            &tr!("Usage"),
            self.page == Page::Usage,
            "",
        );
        if usage.clicked() {
            self.clear();
            self.page = Page::Usage;
        }
        let settings = sidebar_item_ui_icon(
            "Settings",
            UiIcon::Settings,
            &tr!("Settings"),
            self.page == Page::Settings,
            "",
        );
        if settings.clicked() {
            self.clear();
            self.page = Page::Settings;
        }
        column()
            .width(SIDEBAR)
            .full_height()
            .padding(10.0)
            .gap(8.0)
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .padding_xy(6.0, 4.0)
                    .child(ui_icon(UiIcon::Code, 20.0))
                    .child(heading(&tr!("Code"), 3).grow(1.0))
                    .child(toggle),
            )
            .child(overline(&tr!("PROJECTS")))
            .child(scroll_y("projects").grow(1.0).child(list.child(new)))
            .child(column().gap(4.0).child(usage).child(settings))
    }

    /// The programs that are installed.
    fn programs(&self) -> Vec<Kind> {
        let own = self.settings.own.iter();
        let own = own.map(|own| Kind::Own(own.id.clone()));
        let installed =
            |kind: &Kind| self.system.is_none() || self.settings.program(kind, false).is_ok();
        let all = Kind::KNOWN.into_iter().chain(own);
        all.filter(installed).collect()
    }

    /// The list of the models of `kind` for the button `start`, and the chosen one, which is empty for
    /// the one the program would take. The owner's programs have none.
    fn model_choice(&mut self, cx: &Cx, kind: &Kind, start: &str) -> (Option<Element>, String) {
        if matches!(kind, Kind::Own(_)) {
            return (None, String::new());
        }
        let program = self.system.as_ref().map(|_| kind.find());
        let known = self.models.entry(kind.id().into()).or_default();
        let (waker, asked) = (cx.waker(), kind.clone());
        known.want(
            program.is_some().then_some(&waker),
            (),
            move || match program {
                None => Ok(about::sample_models(&asked)),
                Some(Some(program)) => about::models(&asked, &program),
                // It runs on a device only.
                Some(None) if asked == Kind::Claude => Ok(about::claude_models()),
                Some(None) => Ok(Vec::new()),
            },
        );
        let models = known.get().and_then(|(_, models)| models.ok());
        let models = models.map_or(&[][..], Vec::as_slice);
        let id = format!("model of {start}");
        let default_model = tr!("Default model");
        let names: Vec<&str> = std::iter::once(default_model.as_str())
            .chain(models.iter().map(|model| model.name.as_str()))
            .collect();
        let picked = self.picked.get(&id);
        let at = models.iter().position(|model| Some(&model.id) == picked);
        let mut index = at.map_or(0, |at| at + 1);
        let mut open = self.model_list.as_ref() == Some(&id);
        let list = select_scrolling(&id, &names, &mut index, &mut open, 8);
        let model = index.checked_sub(1).and_then(|at| models.get(at));
        let model = model.map(|model| model.id.clone()).unwrap_or_default();
        if open {
            self.model_list = Some(id.clone());
        } else if self.model_list.as_ref() == Some(&id) {
            self.model_list = None;
        }
        self.picked.insert(id, model.clone());
        let list = row().width(190.0).shrink(0.0).child(list.grow(1.0));
        (Some(list), model)
    }

    /// The buttons that start the first agent.
    fn starters(&mut self, cx: &Cx) -> Element {
        let programs = self.programs();
        if programs.is_empty() {
            return muted(&no_programs());
        }
        let mut buttons = column().gap(6.0);
        for kind in programs {
            let id = format!("start {}", kind.id());
            let (models, model) = self.model_choice(cx, &kind, &id);
            let start = btn(&self.settings.name(&kind), Variant::Outline, Size::Sm)
                .id(ElementId::new(&id))
                .width(150.0)
                .disabled(self.job.is_some());
            if start.clicked() {
                self.new_agent(kind, model, None);
            }
            let line = row().gap(6.0).align_center().child(start);
            buttons = buttons.child(line.children(models));
        }
        buttons
    }

    /// The button for another agent, with the programs in a menu.
    fn new_agent_menu(&mut self, cx: &mut Cx) -> Vec<Element> {
        const BUTTON: &str = "New agent";
        const MENU: &str = "new-agent-menu";
        let button = btn("", Variant::Outline, Size::Sm)
            .id(BUTTON)
            .gap(6.0)
            .disabled(self.job.is_some())
            .child(ui_icon(UiIcon::Plus, 13.0))
            .child(label(tr!("New agent")).text_size(12.5).nowrap())
            .child(ui_icon(UiIcon::ChevronDown, 12.0));
        if button.clicked() {
            self.starting = !self.starting;
            if self.starting {
                self.reach(&self.projects[self.chosen].devices);
                // Ask those again that failed.
                self.models
                    .retain(|_, models| !matches!(models.get(), Some((_, Err(_)))));
            }
        } else if self.starting && self.model_list.is_none() && dismissed(cx, BUTTON, MENU) {
            self.starting = false;
        }
        let mut parts = vec![button];
        if !self.starting {
            return parts;
        }
        let programs = self.programs();
        let mut items = Vec::new();
        let devices = self.projects[self.chosen].devices.clone();
        let mut chosen = None;
        if !devices.is_empty() {
            items.push(overline(&tr!("ON THIS COMPUTER")).padding(6.0));
        }
        if programs.is_empty() {
            items.push(muted(&no_programs()).padding(8.0));
        }
        for kind in programs {
            let id = format!("start {}", kind.id());
            let (models, model) = self.model_choice(cx, &kind, &id);
            let item =
                menu_item(&id, &self.settings.name(&kind), "", false).id(ElementId::new(&id));
            if item.clicked() {
                chosen = Some((kind, model, None));
            }
            items.push(start_row(item, models));
        }
        for device in devices {
            items.push(overline(&tr!("ON {device}", device = device.to_uppercase())).padding(6.0));
            match self.programs_on(&device) {
                Ok(programs) if programs.is_empty() => {
                    items.push(
                        muted(&tr!("No program for agents is installed there.")).padding(8.0),
                    );
                }
                Ok(programs) => {
                    for kind in programs {
                        let id = format!("start {} on {device}", kind.id());
                        let (models, model) = self.model_choice(cx, &kind, &id);
                        let item = menu_item(&id, &self.settings.name(&kind), "", false)
                            .id(ElementId::new(&id));
                        if item.clicked() {
                            chosen = Some((kind, model, Some(device.clone())));
                        }
                        items.push(start_row(item, models));
                    }
                }
                Err(why) => items.push(muted(&why).padding(8.0)),
            }
        }
        if let Some((kind, model, device)) = chosen {
            self.starting = false;
            self.model_list = None;
            self.page = Page::Agents;
            self.new_agent(kind, model, device);
        }
        parts.push(menu_below(BUTTON, MENU, 360.0, items));
        parts
    }

    /// The programs that are installed on a device, or why that isn't known.
    fn programs_on(&self, device: &str) -> Result<Vec<Kind>, String> {
        let info = match self.office.devices.state(device) {
            State::Ready(info) => info,
            State::Idle | State::Connecting => return Err(tr!("Connecting…")),
            State::Failed(_) => return Err(tr!("It can't be reached now.")),
        };
        let own = self.settings.own.iter();
        let own = own.map(|own| Kind::Own(own.id.clone()));
        let is_there = |kind: &Kind| {
            let program = self.settings.program_elsewhere(kind, false);
            program.is_some_and(|(name, _)| name.contains('/') || info.programs.contains(&name))
        };
        let all = Kind::KNOWN.into_iter().chain(own);
        Ok(all.filter(is_there).collect())
    }

    /// Connects to `devices` that aren't, without waiting for them.
    fn reach(&self, devices: &[String]) {
        for name in devices {
            if self.system.is_some() && !matches!(self.office.devices.state(name), State::Ready(_))
            {
                let (office, name) = (self.office.clone(), name.clone());
                std::thread::spawn(move || drop(office.devices.connect(&name)));
            }
        }
    }

    /// What is above both views of a project.
    fn top(&mut self, cx: &mut Cx) -> Element {
        let folders = ui_icon_button("folders", UiIcon::FolderOpen, Variant::Ghost, Size::Sm)
            .id("Folders and files");
        if folders.clicked() {
            self.clear();
            self.page = Page::Folders;
            self.folder.set_text("");
            self.read_details();
        }
        let messages = btn(&tr!("Messages"), Variant::Outline, Size::Sm).id("agent messages");
        if messages.clicked() {
            self.history_open = true;
            cx.focus("close messages");
        }
        let at = usize::from(self.page == Page::Changes);
        let tab_agents = tr!("Agents");
        let tab_changes = tr!("Changes");
        let views = segmented(
            "project views",
            &[tab_agents.as_str(), tab_changes.as_str()],
            at,
        );
        if views.selected().is_some() {
            self.turn();
        }
        let name = self.projects[self.chosen].name.clone();
        let mut top = row()
            .gap(10.0)
            .align_center()
            .shrink(0.0)
            .child(heading(&name, 3).truncate())
            .child(tip("folders tip", &tr!("Folders and files"), folders))
            .child(views)
            .child(messages)
            .child(spacer())
            .child(muted(&self.busy));
        if !self.projects[self.chosen].agents.is_empty() {
            top = top.children(self.new_agent_menu(cx));
        }
        top
    }

    /// Goes from the agents to their changes or back.
    fn turn(&mut self) {
        self.page = match self.page {
            Page::Changes => Page::Agents,
            Page::Agents | Page::Folders | Page::NewProject | Page::Usage | Page::Settings => {
                Page::Changes
            }
        };
        self.refocus = true;
    }

    fn changes(&mut self, cx: &mut Cx) -> Element {
        let top = self.top(cx);
        let project = &self.projects[self.chosen];
        let checkouts = self.checkouts(project);
        let panes = self.panes.get(&project.id).into_iter().flatten();
        let running: Vec<String> = project
            .agents
            .iter()
            .zip(panes)
            .filter(|(_, pane)| pane.ended.is_none())
            .map(|(agent, _)| agent.name.clone())
            .collect();
        let away = away_agents(project);
        let scene = Scene {
            checkouts: &checkouts,
            away: &away,
            running: &running,
            busy: self.job.is_some(),
        };
        let view = self.changes.view(cx, &scene);
        let mut page = column().full_size().padding(10.0).gap(10.0).child(top);
        for keys in self.settings.shortcuts.keys(TURN) {
            page = page.shortcut(&keys, CHANGES);
        }
        page.children(self.messages()).child(view)
    }

    fn agents(&mut self, cx: &mut Cx) -> Element {
        let id = self.id();
        let empty = self.projects[self.chosen].agents.is_empty();
        let page = column()
            .full_size()
            .padding(10.0)
            .gap(10.0)
            .child(self.top(cx))
            .children(self.messages());
        if empty || self.projects[self.chosen].agents.is_empty() {
            let start = self.starters(cx);
            return page.child(column().grow(1.0).justify_center().child(empty_state(
                &tr!("No agents"),
                &tr!(
                    "The first one works in the project's own folders. Each one after it gets \
                     worktrees of its own, and the first merges their work."
                ),
                Some(start),
            )));
        }
        let checkouts = self.checkouts(&self.projects[self.chosen]);
        self.changes.refresh(cx, &checkouts, false);
        page.child(self.strip(cx, &id, &checkouts))
    }

    fn strip(&mut self, cx: &mut Cx, id: &str, checkouts: &[Checkout]) -> Element {
        let at = self.chosen;
        let root = || div().id("strip").grow(1.0).full_width().clip();
        let Some(area) = cx.rect_of("strip").filter(|area| area.width > 0.0) else {
            cx.request_redraw();
            return root();
        };
        let count = self.projects[at].agents.len();
        let terminal_id = |agent: &str| format!("terminal {id} {agent}");
        let shell_id = |agent: &str| format!("shell {id} {agent}");
        let mut focus = self.focus.get(id).copied().unwrap_or(0).min(count - 1);
        let focused = cx.focused();
        let clicked = self.projects[at].agents.iter().position(|agent| {
            let page = page_id(id, &agent.name);
            [terminal_id(&agent.name), shell_id(&agent.name), page]
                .iter()
                .any(|id| ElementId::new(id) == focused)
        });
        if let Some(clicked) = clicked.filter(|_| !self.refocus) {
            focus = clicked;
        }
        if !self.history_open && self.goodbye.is_none() && (self.refocus || focused.is_none()) {
            let agent = &self.projects[at].agents[focus];
            cx.focus(ElementId::new(&terminal_id(&agent.name)));
            self.refocus = false;
        }
        self.focus.insert(id.into(), focus);

        // A page takes as much again as its agent, as far as the window has room.
        let paged: Vec<bool> = {
            let team = self.office.team();
            let agents = self.projects[at].agents.iter();
            agents
                .map(|agent| !team.pages(id, &agent.name).open.is_empty())
                .collect()
        };
        let agents = self.projects[at].agents.iter().zip(&paged);
        let shares: Vec<f32> = agents
            .map(|(agent, paged)| match paged {
                true => (agent.width * 2.0).min(1.0),
                false => agent.width,
            })
            .collect();
        let columns = strip::columns(&shares, area.width);
        let key = format!("offset {id}");
        let now = cx.get_state(key.as_str(), 0.0);
        let target = strip::scroll(&columns, focus, area.width, now);
        cx.set_state(key.as_str(), target);
        let offset = cx.animate(format!("scroll {id}").as_str(), target);

        let mut strip = root();
        for (index, &(x, width)) in columns.iter().enumerate() {
            let edge = format!("edge {index}");
            if let Some(drag) = cx.drag(edge.as_str()) {
                let right = drag.from.x + drag.moved().x - area.x + offset;
                let share = (right - x + strip::GAP) / (area.width + strip::GAP);
                let share = if paged[index] { share / 2.0 } else { share };
                self.projects[at].agents[index].width = share.clamp(*WIDTHS.start(), *WIDTHS.end());
                if drag.released {
                    self.save(at);
                }
                cx.request_redraw();
            }
            let left = x - offset;
            if left + width < 0.0 || left > area.width {
                continue;
            }
            let Some(column) = self.column(cx, id, index, index == focus, checkouts) else {
                continue;
            };
            strip = strip
                .child(column.absolute(left, 0.0).width(width).height(area.height))
                .child(
                    div()
                        .id(edge.as_str())
                        .absolute(left + width, 0.0)
                        .width(strip::GAP)
                        .height(area.height)
                        .cursor(Cursor::ResizeColumn)
                        .interactive(),
                );
        }
        for (at, action) in ACTIONS.into_iter().enumerate() {
            for keys in self.settings.shortcuts.keys(at) {
                strip = strip.shortcut(&keys, action);
            }
        }
        strip
    }

    /// The owner's terminal below an agent, and the line above it.
    fn shell(&mut self, cx: &mut Cx, id: &str, index: usize) -> Option<Element> {
        let agent = self.projects[self.chosen].agents[index].name.clone();
        let canvas = self.look.theme().colors().canvas.with_alpha(1.0);
        let pane = self.panes.get_mut(id)?.get_mut(index)?;
        let shell = pane.shell.as_mut().filter(|shell| shell.shown)?;
        let end = format!("end shell {agent}");
        let end =
            ui_icon_button(&end, UiIcon::Close, Variant::Ghost, Size::Sm).id(ElementId::new(&end));
        let head = row()
            .gap(8.0)
            .padding_xy(10.0, 2.0)
            .align_center()
            .shrink(0.0)
            .child(ui_icon(UiIcon::Terminal, 13.0))
            .child(muted(&short(&shell.folder)).truncate().grow(1.0))
            .child(tip(
                &format!("end shell tip {agent}"),
                &tr!("End this terminal"),
                end.clone(),
            ));
        let view = match &mut shell.terminal {
            Some(terminal) => terminal.view(cx, &format!("shell {id} {agent}")),
            None => muted(&tr!("Your shell runs here.")),
        };
        let body = column()
            .grow(1.0)
            .padding(6.0)
            .background(canvas)
            .child(view);
        if end.clicked() {
            pane.shell = None;
            self.refocus = true;
        }
        Some(column().child(head).child(body))
    }

    /// The page beside an agent.
    fn page_beside(&mut self, cx: &mut Cx, id: &str, index: usize) -> Option<Element> {
        let agent = self.projects[self.chosen].agents[index].name.clone();
        let pages = self.office.team().pages(id, &agent);
        let sample = self.system.is_none();
        let pane = self.panes.get_mut(id)?.get_mut(index)?;
        let name = page_id(id, &agent);
        let (page, act) = pane.beside.view(cx, &name, &pages, sample, true)?;
        if let Some(act) = act {
            self.act_on_page(id, &agent, act);
            cx.request_redraw();
        }
        Some(page)
    }

    fn act_on_page(&mut self, id: &str, agent: &str, act: Act) {
        self.clear();
        let mut team = self.office.team();
        let done = match act {
            Act::Front(at) => {
                team.pages_mut(id, agent).front = at;
                Ok(())
            }
            Act::Close(path) => {
                team.pages_mut(id, agent).close(|page| page.path == path);
                self.refocus = true;
                Ok(())
            }
            Act::Outside(path) => open_outside(path.as_os_str()),
            Act::Follow(Link::Web(address)) => open_outside(address.as_ref()),
            Act::Follow(Link::Mention(text)) => {
                self.refocus = true;
                let panes = self.projects.iter().find(|p| p.id == id);
                let at = panes.and_then(|p| p.agents.iter().position(|a| a.name == agent));
                let pane = at.and_then(|at| self.panes.get_mut(id)?.get_mut(at));
                pane.map_or(Ok(()), |pane| pane.mention(&text, Instant::now()))
            }
            Act::Follow(Link::File(path)) => {
                let member = team.member(id, agent);
                let page = member
                    .ok_or_else(|| tr!("{agent} doesn't run.", agent = agent))
                    .and_then(|member| team.find_page(&member, &path.to_string_lossy()));
                page.map(|page| team.pages_mut(id, agent).show(page))
            }
        };
        drop(team);
        self.fail(done);
    }

    /// Shows or hides the owner's terminal of an agent, and starts it the first time.
    fn toggle_shell(&mut self, cx: &mut Cx, index: usize) {
        let id = self.id();
        let project = &self.projects[self.chosen];
        let Some(agent) = project.agents.get(index) else {
            return;
        };
        let places = match &self.system {
            Some(system) => system.store.places(project, &agent.name),
            None => project.folders.iter().map(|f| f.path.clone()).collect(),
        };
        let (look, size) = (self.look, self.settings.font_size);
        let name = agent.name.clone();
        let pane = self
            .panes
            .get_mut(&id)
            .and_then(|panes| panes.get_mut(index));
        let (Some(pane), Some(folder)) = (pane, places.first()) else {
            return;
        };
        match &mut pane.shell {
            Some(shell) => shell.shown = !shell.shown,
            None if self.system.is_none() => pane.shell = Some(Shell::sample(folder)),
            None if agent.away.is_some() => {
                let member = self.office.team().member(&id, &name);
                let session = member
                    .zip(agent.away.clone())
                    .map(|(member, away)| Session {
                        office: self.office.clone(),
                        away,
                        member,
                        what: What::Shell,
                    });
                let options = pane::options(look, size);
                match session.map(|session| session.show(options)) {
                    Some(Ok((terminal, _))) => {
                        let device = agent.away.as_ref().map_or("", |away| &away.device);
                        pane.shell = Some(Shell::with(terminal, Path::new(device)));
                    }
                    Some(Err(error)) => self.error = error,
                    None => {}
                }
            }
            None => match Shell::open(folder, look, size) {
                Ok(shell) => pane.shell = Some(shell),
                Err(error) => self.error = error,
            },
        }
        self.focus.insert(id.clone(), index);
        if pane.shell.as_ref().is_some_and(|shell| shell.shown) {
            cx.focus(ElementId::new(&format!("shell {id} {name}")));
            self.refocus = false;
        } else {
            self.refocus = true;
        }
    }

    fn column(
        &mut self,
        cx: &mut Cx,
        id: &str,
        index: usize,
        focused: bool,
        checkouts: &[Checkout],
    ) -> Option<Element> {
        let at = self.chosen;
        let agent = self.projects[at].agents[index].clone();
        let several = self.projects[at].agents.len() > 1;
        let waiting = self.office.team().waiting(id, &agent.name).len();
        let canvas = self.look.theme().colors().canvas.with_alpha(1.0);
        let theme = current_theme();
        let palette = &theme.palette;
        let shell = self.shell(cx, id, index);
        let page = self.page_beside(cx, id, index);
        let (lines, any) = self.changes.lines(checkouts, &agent.name);
        let look = if shell.is_some() {
            Variant::Secondary
        } else {
            Variant::Ghost
        };
        let open = format!("open shell {}", agent.name);
        let open =
            ui_icon_button(&open, UiIcon::Terminal, look, Size::Sm).id(ElementId::new(&open));
        if open.clicked() {
            self.toggle_shell(cx, index);
        }
        let changed = any.then(|| {
            row()
                .id(ElementId::new(&format!("changes of {}", agent.name)))
                .height(22.0)
                .padding_xy(6.0, 0.0)
                .shrink(0.0)
                .align_center()
                .rounded(4.0)
                .hover(Visual::background(palette.accent.with_alpha(0.14)))
                .interactive()
                .child(counts(lines))
        });
        if changed.as_ref().is_some_and(Element::clicked) {
            self.changes.show(&agent.name);
            self.page = Page::Changes;
        }
        let pane = self.panes.get_mut(id)?.get_mut(index)?;

        let shut = ui_icon_button(
            &format!("close {}", agent.name),
            UiIcon::Close,
            Variant::Ghost,
            Size::Sm,
        )
        .disabled(self.job.is_some());
        let mut leaving = None;
        if shut.clicked() {
            if index == 0 && several {
                self.error = tr!("Close the other agents first: this one merges their work.");
            } else {
                leaving = Some(Leaving::Agent(agent.name.clone()));
            }
        }
        let title = pane
            .terminal
            .as_ref()
            .map_or_else(String::new, Terminal::title);
        let mut head = row()
            .gap(8.0)
            .padding_xy(10.0, 4.0)
            .align_center()
            .shrink(0.0)
            .child(label(&agent.name).medium().nowrap());
        if index == 0 && several {
            head = head.child(badge(&tr!("Boss"), Tone::Accent));
        }
        if let Some(away) = &agent.away {
            let (tone, text) = match self.office.devices.state(&away.device) {
                State::Ready(_) => (Tone::Success, away.device.clone()),
                State::Idle | State::Connecting => (
                    Tone::Neutral,
                    tr!("{device}, connecting", device = away.device),
                ),
                State::Failed(_) => (
                    Tone::Warning,
                    tr!("{device}, not connected", device = away.device),
                ),
            };
            head = head.child(badge(&text, tone));
        }
        let running = self.office.devices.running();
        let running = running
            .iter()
            .find(|running| running.project == id && running.agent == agent.name);
        head = match running {
            Some(running) => {
                let text = tr!(
                    "On {device}: {command}",
                    device = running.device,
                    command = running.command
                );
                head.child(ui_icon(UiIcon::Terminal, 13.0))
                    .child(muted(&text).truncate().grow(1.0))
            }
            None => head.child(muted(&title).truncate().grow(1.0)),
        };
        if waiting > 0 && pane.has_draft() {
            let held = btn(&tr!("Show message"), Variant::Outline, Size::Sm)
                .id(ElementId::new(&format!("deliver {}", agent.name)));
            if held.clicked() {
                pane.forget_draft();
                self.refocus = true;
            }
            head = head.child(held);
        }
        if pane.attention && !focused {
            head = head.child(badge(&tr!("Waiting"), Tone::Warning));
        }
        head = head
            .children(changed)
            .child(tip(
                &format!("open shell tip {}", agent.name),
                &tr!("A terminal in this agent's folder"),
                open,
            ))
            .child(shut);

        let mut again = None;
        let body = if let Some(why) = pane.ended.clone() {
            let resume = btn_primary(&tr!("Start again"))
                .id(ElementId::new(&format!("again {}", agent.name)));
            let fresh = btn_outline(&tr!("New conversation"))
                .id(ElementId::new(&format!("fresh {}", agent.name)));
            if resume.clicked() {
                again = Some(false);
            } else if fresh.clicked() {
                again = Some(true);
            }
            column()
                .grow(1.0)
                .padding(20.0)
                .justify_center()
                .child(empty_state(
                    &agent.name,
                    &why,
                    Some(row().gap(8.0).child(resume).child(fresh)),
                ))
        } else if let Some(terminal) = &mut pane.terminal {
            if focused {
                pane.attention = false;
            }
            let name = format!("terminal {id} {}", agent.name);
            let has_keyboard = cx.focused() == ElementId::new(&name);
            let view = terminal.view(cx, &name);
            if has_keyboard {
                pane.follow(&cx.events(), &cx.key_presses(), Instant::now());
            }
            column()
                .grow(1.0)
                .padding(6.0)
                .background(canvas)
                .child(view)
        } else {
            column().grow(1.0).padding(20.0).child(muted(&tr!(
                "{program} runs here.",
                program = self.settings.name(&agent.kind)
            )))
        };
        let body = match (shell, pane.shell.as_mut()) {
            (Some(below), Some(shell)) => {
                let split = format!("shell split {}", agent.name);
                resizable_split(&split, &mut shell.ratio, true, body, below).grow(1.0)
            }
            _ => body,
        };
        let body = match page {
            Some(page) => {
                let split = format!("page split {}", agent.name);
                resizable_split(&split, &mut pane.beside.ratio, false, body, page).grow(1.0)
            }
            None => body,
        };
        if let Some(fresh) = again {
            self.restart(at, index, fresh);
        }
        if let Some(leaving) = leaving {
            self.take_leave(leaving);
            cx.request_redraw();
        }
        let line = if focused {
            palette.accent
        } else {
            palette.line
        };
        Some(
            column()
                .clip()
                .rounded(theme.style.radius)
                .background(palette.surface)
                .border(theme.style.border_width.max(1.0), line)
                .child(head)
                .child(body),
        )
    }

    fn messages(&self) -> Vec<Element> {
        let mut messages = Vec::new();
        if !self.error.is_empty() {
            messages.push(callout(&tr!("That didn't work"), &self.error, Tone::Danger).shrink(0.0));
        }
        if !self.note.is_empty() {
            messages.push(callout(&tr!("Good to know"), &self.note, Tone::Accent).shrink(0.0));
        }
        messages
    }

    /// A field for a folder, with a button that opens the desktop's dialog to choose it.
    fn folder_field(&mut self, cx: &mut Cx) -> Element {
        let choose = btn_outline(&tr!("Choose…"))
            .id("choose folder")
            .disabled(self.picking.is_some());
        if choose.clicked() {
            self.clear();
            if self.system.is_none() {
                self.picked(Ok(Some(vec!["/home/alex/sample".into()])));
            } else {
                // Projects are usually beside each other.
                let beside = self
                    .projects
                    .get(self.chosen)
                    .and_then(|p| p.folders.first());
                let dialog = cx.open_dialog(FileDialog {
                    kind: FileDialogKind::OpenFolder,
                    title: tr!("Choose a folder"),
                    accept_label: tr!("Choose"),
                    start_folder: beside.and_then(|f| f.path.parent()).map(Path::to_owned),
                    ..Default::default()
                });
                self.picking = Some((self.page, self.chosen, dialog));
            }
        }
        row()
            .gap(8.0)
            .align_center()
            .child(text_field(&mut self.folder).grow(1.0))
            .child(choose.shrink(0.0))
    }

    /// Takes the answer of the folder dialog.
    fn picked(&mut self, answer: Result<Option<Vec<PathBuf>>, DialogError>) {
        match answer {
            Ok(paths) => {
                if let Some(path) = paths.and_then(|paths| paths.into_iter().next()) {
                    self.folder.set_text(short(&path));
                }
            }
            Err(DialogError::Unsupported | DialogError::Unavailable { .. }) => {
                self.error = tr!("This desktop has no dialog for folders. Type the path instead.");
            }
            Err(error) => self.error = error.to_string(),
        }
    }

    /// Looks whether the folder dialog was answered. It closes when its page is left.
    fn poll_dialog(&mut self) {
        let Some((page, chosen, dialog)) = &mut self.picking else {
            return;
        };
        if (*page, *chosen) != (self.page, self.chosen) {
            self.picking = None;
        } else if let Some(answer) = dialog.poll() {
            self.picking = None;
            self.picked(answer);
        }
    }

    fn new_project(&mut self, cx: &mut Cx) -> Element {
        let path = self.folder_field(cx);
        self.name.placeholder = tr!("The name of the folder");
        let name = text_field(&mut self.name);
        let create =
            btn_primary(&tr!("Create project")).disabled(self.folder.text.trim().is_empty());
        if create.clicked() {
            self.clear();
            let folder = expand(&self.folder.text);
            let made = match &self.system {
                Some(system) => system.store.create(&self.name.text, &folder),
                None => Ok(Project {
                    id: format!("sample-{}", self.projects.len()),
                    name: self.name.text.clone(),
                    folders: vec![Folder {
                        name: "sample".into(),
                        path: folder,
                    }],
                    agents: Vec::new(),
                    devices: Vec::new(),
                    plugins: Vec::new(),
                    unseen_models: false,
                }),
            };
            match made {
                Ok(project) => {
                    self.projects.push(project);
                    self.choose(self.projects.len() - 1);
                }
                Err(error) => self.error = error,
            }
        }
        column()
            .padding(20.0)
            .gap(12.0)
            .child(heading(&tr!("New project"), 1))
            .children(self.messages())
            .child(
                card()
                    .full_width()
                    .gap(12.0)
                    .child(section_header(
                        &tr!("Start with a folder"),
                        &tr!("Usually a git repository. More can be added afterwards."),
                    ))
                    .child(field(&tr!("Folder"), "", path))
                    .child(field(&tr!("Name"), "", name))
                    .child(row().child(create)),
            )
    }

    /// Changes the folders of the project, which only happens while the boss is alone: worktrees are
    /// made for the folders an agent starts with.
    fn change_folders(&mut self, change: impl FnOnce(&Store, &mut Project) -> Result<(), String>) {
        self.clear();
        let at = self.chosen;
        if let Some(system) = &self.system {
            let changed = change(&system.store, &mut self.projects[at]);
            self.fail(changed);
            self.save(at);
            self.link(at);
        }
        self.read_details();
    }

    fn folder_card(&mut self, index: usize) -> Element {
        let details = &self.details[index];
        let folder = details.folder.clone();
        let id = |action: &str| ElementId::new(&format!("{action} {}", folder.name));
        let alone = self.projects[self.chosen].agents.len() < 2;
        let place = if details.branch.is_empty() {
            tr!(
                "{path}, not a git repository: agents share it",
                path = short(&folder.path)
            )
        } else {
            tr!(
                "{path}, on {branch}",
                path = short(&folder.path),
                branch = details.branch
            )
        };
        let stored = if details.stored.is_empty() {
            tr!("None yet")
        } else {
            details.stored.join(", ")
        };
        let found = details.found.join(", ");

        let open = btn_outline(&tr!("Open the files")).id(id("open"));
        let take = btn_primary(&tr!("Move them out")).id(id("take"));
        let remove = btn_outline(&tr!("Remove folder"))
            .id(id("remove"))
            .disabled(!alone || self.details.len() == 1 || self.job.is_some());
        let (opened, taken, removed) = (open.clicked(), take.clicked(), remove.clicked());
        let mut content = card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(&folder.name, &place))
            .child(settings_row(
                &tr!("Files for agents"),
                &tr!(
                    "Kept by the app and linked into the folder: {stored}",
                    stored = stored
                ),
                row().child(open.disabled(self.system.is_none())),
            ));
        if !found.is_empty() {
            content = content.child(settings_row(
                &tr!("Still in the folder itself"),
                &tr!(
                    "{found}. Moving them out leaves links that git doesn't see. For the ones git \
                     tracks, their removal is staged for you to commit.",
                    found = found
                ),
                row().child(take),
            ));
        }
        if opened {
            self.open_files(&folder);
        } else if taken {
            self.take_files(&folder);
        } else if removed {
            self.change_folders(|store, project| store.remove_folder(project, &folder.name));
        }
        content.child(row().child(remove))
    }

    /// Shows the kept files of a folder in the file browser, with an AGENTS.md to start from.
    fn open_files(&mut self, folder: &Folder) {
        self.clear();
        let Some(system) = &self.system else {
            return;
        };
        let store = system.store.files(&self.id(), folder);
        let opened = std::fs::create_dir_all(&store)
            .and_then(|()| {
                let empty = std::fs::read_dir(&store)?.next().is_none();
                if empty && files::found(&folder.path, &store).is_empty() {
                    std::fs::write(store.join("AGENTS.md"), format!("# {}\n", folder.name))?;
                }
                Ok(())
            })
            .map_err(|e| {
                tr!(
                    "can't open {path}: {error}",
                    path = store.display(),
                    error = e
                )
            })
            .and_then(|()| open_outside(store.as_os_str()));
        self.fail(opened);
        self.link(self.chosen);
        self.read_details();
    }

    fn take_files(&mut self, folder: &Folder) {
        self.clear();
        if let Some(system) = &self.system {
            let store = system.store.files(&self.id(), folder);
            let taken = files::adopt(&folder.path, &store);
            self.link(self.chosen);
            match taken {
                Ok(tracked) if tracked.is_empty() => {}
                Ok(tracked) => {
                    self.note = tr!(
                        "Commit the removal of {files} in {folder}. Until then new worktrees still have them.",
                        files = tracked.join(", "),
                        folder = folder.name
                    );
                }
                Err(error) => self.error = error,
            }
        }
        self.read_details();
    }

    fn folders(&mut self, cx: &mut Cx) -> Element {
        let back = btn_outline(&tr!("Back to the agents"));
        if back.clicked() {
            self.clear();
            self.page = Page::Agents;
            self.refocus = true;
            self.link(self.chosen);
        }
        let mut page = column()
            .padding(20.0)
            .gap(12.0)
            .child(
                row()
                    .align_center()
                    .child(heading(&self.projects[self.chosen].name, 1))
                    .child(spacer())
                    .child(back),
            )
            .children(self.messages());
        for index in 0..self.details.len() {
            // A change of the folders reads the list again.
            if index < self.details.len() {
                let card = self.folder_card(index);
                page = page.child(card);
            }
        }
        let agents = self.projects[self.chosen].agents.len();
        let path = self.folder_field(cx);
        let add = btn_primary(&tr!("Add folder"))
            .disabled(agents > 1 || self.job.is_some() || self.folder.text.trim().is_empty());
        if add.clicked() {
            let folder = expand(&self.folder.text);
            self.change_folders(|store, project| store.add_folder(project, &folder));
            if self.error.is_empty() {
                self.folder.set_text("");
            }
        }
        let remove = btn_outline(&tr!("Remove project")).disabled(agents > 0 || self.job.is_some());
        if remove.clicked() {
            self.removing = true;
        }
        let plugins = self.plugins_card();
        let devices = self.devices_card();
        let space = self.space_card();
        page.child(plugins).children(devices).children(space).child(
            card()
                .full_width()
                .shrink(0.0)
                .gap(12.0)
                .child(section_header(
                    &tr!("Another folder"),
                    &tr!(
                        "Agents see it when they start. The folders can change while there is at most \
                         one agent."
                    ),
                ))
                .child(path)
                .child(row().child(add)),
        )
        .child(
            card()
                .full_width()
                .shrink(0.0)
                .gap(12.0)
                .child(section_header(
                    &tr!("Remove the project"),
                    &tr!(
                        "Its folders stay, and get their files for agents back. Close its agents first."
                    ),
                ))
                .child(row().child(remove)),
        )
    }

    /// The worktrees that closed agents left and the build folders, with their sizes.
    fn space_card(&mut self) -> Option<Element> {
        let project = &self.projects[self.chosen];
        let is_open = |name: &str| project.agents.iter().any(|agent| agent.name == name);
        let leftovers = self.survey.leftovers.iter();
        let leftovers: Vec<Leftover> = leftovers
            .filter(|left| left.project == project.id && !is_open(&left.agent))
            .cloned()
            .collect();
        let build = self.survey.build.iter();
        let build: Vec<BuildFolder> = build
            .filter(|folder| folder.project == project.id)
            .cloned()
            .collect();
        if leftovers.is_empty() && build.is_empty() {
            return None;
        }
        let about = if self.settings.empty_builds {
            tr!(
                "Worktrees of closed agents go once their work is merged, and build folders over {limit} \
                 GB when nothing uses them. Settings has the limit.",
                limit = self.settings.build_limit
            )
        } else {
            tr!("Worktrees of closed agents go once their work is merged.")
        };
        let mut rows = card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(&tr!("Disk space"), &about));
        let button = |text: &str, id: &str| {
            btn(text, Variant::Outline, Size::Sm)
                .id(ElementId::new(id))
                .disabled(self.job.is_some())
        };
        let (mut left_out, mut emptied) = (None, None);
        for left in leftovers {
            let remove = button(&tr!("Remove"), &format!("remove leftover {}", left.agent));
            let work = if left.work.is_empty() {
                tr!("Closed, and all of its work is merged")
            } else {
                tr!("Closed. {work}", work = left.work.join(". "))
            };
            let about = format!("{}. {work}", size(left.bytes));
            rows = rows.child(settings_row(&left.agent, &about, remove.clone()));
            if remove.clicked() {
                left_out = Some(left);
            }
        }
        for folder in build {
            let within = folder.path.strip_prefix(&folder.checkout);
            let within = within.unwrap_or(&folder.path).display().to_string();
            let empty = button(&tr!("Delete"), &format!("empty {}", folder.path.display()));
            let whose = match folder.agent.as_str() {
                "" => short(&folder.checkout),
                agent => tr!("the worktree of {agent}", agent = agent),
            };
            let about = tr!(
                "{size} of build files in {whose}",
                size = size(folder.bytes),
                whose = whose
            );
            rows = rows.child(settings_row(&within, &about, empty.clone()));
            if empty.clicked() {
                emptied = Some(folder);
            }
        }
        if let Some(left) = left_out {
            self.clear();
            if left.work.is_empty() {
                self.clean_up(move |store, projects| {
                    let project = projects.iter().find(|project| project.id == left.project);
                    let project = project.ok_or_else(|| tr!("The project is gone."))?;
                    let kept = store.remove_worktrees(project, &left.agent);
                    if kept.is_empty() {
                        Ok(vec![format!("{} ({})", left.agent, size(left.bytes))])
                    } else {
                        Err(kept.join("\n"))
                    }
                });
            } else {
                self.discarding = Some(left);
            }
        }
        if let Some(folder) = emptied {
            self.clear();
            let names = self.settings.rules().names;
            self.clean_up(move |_, _| {
                let bytes = tidy::empty(&folder, &names, Duration::ZERO)?;
                Ok(vec![format!("{} ({})", folder.path.display(), size(bytes))])
            });
        }
        Some(rows)
    }

    /// Which plugins the project has.
    fn plugins_card(&mut self) -> Element {
        let at = self.chosen;
        let mut rows = card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(
                &tr!("Plugins"),
                &tr!("Pages that agents open beside them to show you what they work on."),
            ));
        let mut changed = false;
        for plugin in &PLUGINS {
            let plugins = &mut self.projects[at].plugins;
            let before = plugins.iter().any(|id| id == plugin.id);
            let mut on = before;
            let toggle =
                switch_toggle("", &mut on).id(ElementId::new(&format!("plugin {}", plugin.id)));
            if toggle.clicked() {
                plugins.retain(|id| id != plugin.id);
                if !before {
                    plugins.push(plugin.id.into());
                }
                changed = true;
            }
            let (plugin_name, plugin_about) = match plugin.id {
                "preview" => (
                    tr!("Preview"),
                    tr!(
                        "Agents show you HTML, Markdown and pictures, such as a design, a diagram or a plan."
                    ),
                ),
                "models" => (
                    tr!("Models"),
                    tr!(
                        "Agents make 3D models with Blender in the background, and you turn them around beside \
                         them, click parts and say what to change."
                    ),
                ),
                _ => (plugin.name.to_owned(), plugin.about.to_owned()),
            };
            rows = rows.child(settings_row(&plugin_name, &plugin_about, toggle));
            if plugin.id == crate::model::PLUGIN.id && on {
                let project = &mut self.projects[at];
                let mut sees = !project.unseen_models;
                let toggle = switch_toggle("", &mut sees).id(ElementId::new("models seen"));
                if toggle.clicked() {
                    project.unseen_models = !project.unseen_models;
                    changed = true;
                }
                rows = rows.child(settings_row(
                    &tr!("Agents see their models"),
                    &tr!(
                        "They get pictures of what they make, and fix what looks wrong before you see it."
                    ),
                    toggle,
                ));
            }
        }
        if changed {
            let project = &self.projects[at];
            let mut team = self.office.team();
            team.use_plugins(&project.id, &project.plugins);
            team.show_models(&project.id, !project.unseen_models);
            drop(team);
            self.note = tr!("Agents see the change after they start again.");
            self.save(at);
        }
        rows
    }

    /// Which devices the project may use.
    fn devices_card(&mut self) -> Option<Element> {
        let known = self.office.devices.all();
        if known.is_empty() {
            return None;
        }
        let at = self.chosen;
        let mut rows = card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(
                &tr!("Devices"),
                &tr!(
                    "Agents can run commands on the ones that are on, and be started there. The \
                     project's files are sent to them."
                ),
            ));
        let mut changed = false;
        for device in known {
            let devices = &mut self.projects[at].devices;
            let before = devices.contains(&device.name);
            let mut on = before;
            let toggle =
                switch_toggle("", &mut on).id(ElementId::new(&format!("allow {}", device.name)));
            if toggle.clicked() {
                devices.retain(|name| *name != device.name);
                if !before {
                    devices.push(device.name.clone());
                }
                changed = true;
            }
            rows = rows.child(settings_row(
                &device.name,
                &state_line(&device.state()),
                toggle,
            ));
        }
        if changed {
            let project = &self.projects[at];
            self.office.team().allow(&project.id, &project.devices);
            self.reach(&project.devices);
            self.note = tr!("Agents see the change after they start again.");
            self.save(at);
        }
        Some(rows)
    }

    /// Runs `tess-code` with `arguments` in a terminal on the settings page.
    fn set_up(&mut self, title: String, arguments: &[&str]) {
        let Some(system) = &self.system else {
            self.note = tr!("These are sample devices, so nothing changes.");
            return;
        };
        let mut command = std::process::Command::new(&system.program);
        command.args(arguments);
        match Terminal::spawn(command, self.options()) {
            Ok(terminal) => {
                self.setup = Some(Setup {
                    title,
                    terminal,
                    ended: None,
                });
            }
            Err(e) => self.error = tr!("The terminal doesn't start: {error}", error = e),
        }
    }

    /// The devices, one to add, and the terminal of what is being done with them.
    fn device_rows(&mut self, cx: &mut Cx) -> Vec<Element> {
        let busy = self
            .setup
            .as_ref()
            .is_some_and(|setup| setup.ended.is_none());
        let mut rows = Vec::new();
        for device in self.office.devices.all() {
            let name = device.name.as_str();
            let button = |text: &str, id: &str| {
                btn(text, Variant::Outline, Size::Sm)
                    .id(ElementId::new(&format!("{id} device {name}")))
                    .disabled(busy)
            };
            let (update, remove) = (
                button(&tr!("Update"), "update"),
                button(&tr!("Remove"), "remove"),
            );
            let used = |agent: &Agent| agent.away.as_ref().is_some_and(|a| a.device == name);
            let agents = self.projects.iter().flat_map(|project| &project.agents);
            if update.clicked() {
                self.set_up(
                    tr!("Updating {name}", name = name),
                    &["update-device", name],
                );
            } else if remove.clicked() {
                if agents.clone().any(used) {
                    self.error = tr!("Agents run on {name}. Close them first.", name = name);
                } else {
                    self.set_up(
                        tr!("Removing {name}", name = name),
                        &["remove-device", name],
                    );
                }
            }
            let about = format!("{}. {}", device.address, state_line(&device.state()));
            let buttons = row().gap(8.0).child(update).child(remove);
            rows.push(settings_row(name, &about, buttons));
        }
        let [name, address] = &mut self.new_device;
        let is_known = self
            .office
            .devices
            .all()
            .iter()
            .any(|d| d.name == name.text.trim());
        let add = btn_outline(&tr!("Add device")).disabled(
            busy || is_known || name.text.trim().is_empty() || !is_address(address.text.trim()),
        );
        let given = (name.text.trim().to_owned(), address.text.trim().to_owned());
        rows.push(
            row()
                .padding(16.0)
                .gap(8.0)
                .align(Align::End)
                .child(field(&tr!("Name"), "", text_field(name)).grow(1.0))
                .child(field(&tr!("Address for ssh"), "", text_field(address)).grow(2.0))
                .child(add.clone().shrink(0.0)),
        );
        if add.clicked() {
            let (name, address) = given;
            self.set_up(
                tr!("Adding {name}", name = name),
                &["add-device", &name, &address],
            );
        }
        rows.extend(self.setup_view(cx));
        rows
    }

    fn setup_view(&mut self, cx: &mut Cx) -> Option<Element> {
        let setup = self.setup.as_mut()?;
        if setup.ended.is_none()
            && let Some(status) = setup.terminal.exit_status()
        {
            setup.ended = Some(status.success());
            self.office.devices.reload();
            if status.success() {
                for field in &mut self.new_device {
                    field.set_text("");
                }
            }
            let names: Vec<String> = self
                .office
                .devices
                .all()
                .iter()
                .map(|d| d.name.clone())
                .collect();
            // A device that was removed is no longer allowed either.
            for project in &mut self.projects {
                project.devices.retain(|name| names.contains(name));
                self.office.team().allow(&project.id, &project.devices);
            }
            (0..self.projects.len()).for_each(|at| self.save(at));
            self.reach(&names);
        }
        let setup = self.setup.as_mut()?;
        let title = match setup.ended {
            None => format!("{}…", setup.title),
            Some(true) => tr!("{title}: done", title = setup.title),
            Some(false) => tr!("{title}: that didn't work", title = setup.title),
        };
        let shut_label = if setup.ended.is_some() {
            tr!("Close")
        } else {
            tr!("Cancel")
        };
        let shut = btn(&shut_label, Variant::Outline, Size::Sm).id("close setup");
        let view = setup.terminal.view(cx, "device setup");
        let page = column()
            .full_width()
            .padding(16.0)
            .gap(8.0)
            .child(
                row()
                    .align_center()
                    .child(label(&title).medium().grow(1.0))
                    .child(shut.clone()),
            )
            .child(
                column()
                    .full_width()
                    .height(260.0)
                    .padding(6.0)
                    .background(self.look.theme().colors().canvas.with_alpha(1.0))
                    .child(view),
            );
        if shut.clicked() {
            self.setup = None;
        }
        Some(page)
    }

    /// The rows for the theme, where the desktop doesn't give one.
    fn theme_rows(&mut self) -> Vec<Element> {
        let mut look = self.settings.look;
        let mut choose = |id: &str, at: usize, names: &[&str], chosen: usize| {
            let mut index = chosen;
            let mut open = self.list == Some(at);
            let control = select_scrolling(id, names, &mut index, &mut open, 8);
            if open {
                self.list = Some(at);
            } else if self.list == Some(at) {
                self.list = None;
            }
            (row().width(200.0).child(control.grow(1.0)), index)
        };
        let themes = ThemePreset::ALL.map(ThemePreset::name);
        let theme = ThemePreset::ALL.iter().position(|t| *t == look.preset);
        let (theme, preset) = choose("theme", 0, &themes, theme.unwrap_or_default());
        let palettes: Vec<Appearance> = look.palettes().collect();
        let palette_names: Vec<String> = palettes
            .iter()
            .map(|look| look.translated_palette_name())
            .collect();
        let names: Vec<&str> = palette_names.iter().map(String::as_str).collect();
        let at = palettes.iter().position(|other| *other == look);
        let at = at.unwrap_or_default();
        let (colors, palette) = choose("palette", 1, &names, at);
        if palette != at {
            look = palettes[palette];
        }
        let accents = look.accents();
        let names: Vec<&str> = accents.iter().map(|look| look.accent_name()).collect();
        let at = accents.iter().position(|other| *other == look);
        let at = at.unwrap_or_default();
        let (accent, hue) = choose("accent", 2, &names, at);
        if hue != at {
            look = accents[hue];
        }
        let modes = [Mode::Dark, Mode::Light];
        let mode_dark = tr!("Dark");
        let mode_light = tr!("Light");
        let mode = segmented(
            "mode",
            &[mode_dark.as_str(), mode_light.as_str()],
            usize::from(look.mode == Mode::Light),
        );
        if let Some(chosen) = mode.selected() {
            look.mode = modes[chosen];
        }
        look.preset = ThemePreset::ALL[preset];
        if look != self.settings.look {
            self.settings.look = look;
            self.look = look;
        }
        vec![
            settings_row(&tr!("Theme"), "", theme),
            settings_row(&tr!("Mode"), "", row().child(mode)),
            settings_row(&tr!("Colors"), "", colors),
            settings_row(&tr!("Accent"), "", accent),
        ]
    }

    /// The rows of the programs the owner added, and one to add another.
    fn own_programs(&mut self) -> Vec<Element> {
        let mut rows = Vec::new();
        let mut removed = None;
        for (index, own) in self.settings.own.iter_mut().enumerate() {
            let [command, resume] = &mut self.own[index];
            let state = match own.start(false) {
                Some((path, _)) => short(&path),
                None => tr!("Not installed"),
            };
            let remove = ui_icon_button(
                &format!("remove program {}", own.id),
                UiIcon::Trash,
                Variant::Ghost,
                Size::Sm,
            );
            if remove.clicked() {
                removed = Some(index);
            }
            command.placeholder = tr!("Command");
            resume.placeholder = tr!("To resume");
            let fields = row()
                .gap(8.0)
                .align_center()
                .child(row().width(280.0).child(text_field(command).grow(1.0)))
                .child(row().width(140.0).child(text_field(resume).grow(1.0)))
                .child(remove);
            own.command.clone_from(&command.text);
            own.resume.clone_from(&resume.text);
            rows.push(settings_row(&own.name, &state, fields));
        }
        if let Some(index) = removed {
            self.settings.own.remove(index);
            self.own.remove(index);
        }
        let [name, command, resume] = &mut self.adding;
        let add = btn_outline(&tr!("Add program"))
            .disabled(name.text.trim().is_empty() || command.text.trim().is_empty());
        if add.clicked() {
            self.settings
                .add_own(&name.text, &command.text, &resume.text);
            self.own.extend(self.settings.own.last().map(own_fields));
            for field in &mut self.adding {
                field.set_text("");
            }
        }
        let [name, command, resume] = &mut self.adding;
        rows.push(
            row()
                .padding(16.0)
                .gap(8.0)
                .align(Align::End)
                .child(field(&tr!("Name"), "", text_field(name)).grow(1.0))
                .child(field(&tr!("Command"), "", text_field(command)).grow(2.0))
                .child(field(&tr!("To resume"), "", text_field(resume)).grow(1.0))
                .child(add.shrink(0.0)),
        );
        rows
    }

    /// Takes the keys pressed for the shortcut that waits for them. Escape leaves it as it was.
    fn record(&mut self, cx: &mut Cx) {
        let Some(at) = self.recording else {
            return;
        };
        // Enter and Space would press the focused button too.
        cx.blur();
        let presses = cx.key_presses();
        let Some(press) = presses.iter().find(|press| !is_modifier(press.key)) else {
            return;
        };
        self.recording = None;
        if press.key != Key::Escape {
            let set = self.settings.shortcuts.set(at, press);
            self.refused = set.err().map(|why| (at, why));
        }
    }

    fn shortcut_rows(&mut self, cx: &mut Cx) -> Vec<Element> {
        self.record(cx);
        let mut rows = Vec::new();
        for at in 0..Shortcuts::COUNT {
            let name = Shortcuts::title(at);
            let mut keys = row().gap(6.0).align_center();
            let waiting = self.recording == Some(at);
            if waiting {
                keys = keys.child(muted(&tr!("Press the keys, or Esc")));
            } else {
                let current = self.settings.shortcuts.keys(at);
                keys = keys.children(current.iter().map(|keys| kbd(keys)));
            }
            let text = if waiting {
                tr!("Cancel")
            } else {
                tr!("Change")
            };
            let change = btn(&text, Variant::Outline, Size::Sm)
                .id(ElementId::new(&format!("change shortcut {at}")));
            if change.clicked() {
                self.recording = (!waiting).then_some(at);
                self.refused = None;
            }
            if self.settings.shortcuts.is_changed(at) && !waiting {
                let reset = btn(&tr!("Reset"), Variant::Ghost, Size::Sm)
                    .id(ElementId::new(&format!("reset shortcut {at}")));
                if reset.clicked() {
                    let reset = self.settings.shortcuts.reset(at);
                    self.refused = reset.err().map(|why| (at, why));
                }
                keys = keys.child(reset);
            }
            let refused = self.refused.as_ref().filter(|(of, _)| *of == at);
            let why = refused.map_or("", |(_, why)| why);
            rows.push(settings_row(&name, why, keys.child(change)));
        }
        rows
    }

    /// What is left of the plan of each program that is installed.
    fn usage(&mut self, cx: &mut Cx) -> Element {
        let again = ui_icon_button("refresh usage", UiIcon::Refresh, Variant::Ghost, Size::Sm)
            .id("refresh usage");
        if again.clicked() || self.usage_at.elapsed() >= USAGE {
            self.usage_at = Instant::now();
        }
        cx.request_redraw_after(USAGE.saturating_sub(self.usage_at.elapsed()));
        let mut sections = Vec::new();
        for kind in self.programs() {
            if matches!(kind, Kind::Own(_)) {
                continue;
            }
            let program = self.system.as_ref().map(|_| kind.find());
            let known = self.usage.entry(kind.id().into()).or_default();
            let (waker, asked) = (cx.waker(), kind.clone());
            known.want(
                program.is_some().then_some(&waker),
                self.usage_at,
                move || match program {
                    None => about::sample_limits(&asked),
                    Some(Some(program)) => about::limits(&asked, &program),
                    Some(None) => Err(tr!("It isn't installed.")),
                },
            );
            let rows = match known.get() {
                None => vec![muted(&tr!("Asking…")).padding(12.0)],
                Some((_, Err(why))) => vec![muted(why).padding(12.0)],
                Some((_, Ok(limits))) => limits.iter().map(limit_row).collect(),
            };
            sections.push(settings_section(kind.name(), "", rows));
        }
        if sections.is_empty() {
            sections.push(muted(&no_programs()));
        }
        column()
            .padding(20.0)
            .gap(12.0)
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(heading(&tr!("Usage"), 1))
                    .child(tip("refresh usage tip", &tr!("Ask again"), again)),
            )
            .child(muted(&tr!(
                "What is left of your plan with each program, for the account it is signed in with on \
                 this computer."
            )))
            .children(sections)
    }

    fn settings(&mut self, cx: &mut Cx) -> Element {
        let before = self.settings.clone();
        let own_theme = self.system.as_ref().is_none_or(|system| system.own_theme);
        let theme = own_theme.then(|| {
            settings_section(
                &tr!("Appearance"),
                &tr!("The theme of this window and its terminals."),
                self.theme_rows(),
            )
        });
        let width = number_stepper("column-width", &mut self.settings.width, 20, 100, 5);
        let size = number_stepper("font-size", &mut self.settings.font_size, 8, 32, 1);
        let keep = switch_toggle("", &mut self.settings.keep_conversations);
        let empties = switch_toggle("", &mut self.settings.empty_builds);
        let limit = number_stepper("build-limit", &mut self.settings.build_limit, 5, 1000, 5);
        let names = text_field(&mut self.build_names);
        self.settings.build_names.clone_from(&self.build_names.text);
        let mut programs = Vec::new();
        for (index, kind) in Kind::KNOWN.into_iter().enumerate() {
            let state = if self.system.is_none() {
                tr!("Installed")
            } else {
                kind.find()
                    .map_or_else(|| tr!("Not installed"), |path| short(&path))
            };
            let input = text_field(&mut self.arguments[index]);
            programs.push(settings_row(
                kind.name(),
                &state,
                row().width(320.0).child(input.grow(1.0)),
            ));
            self.settings.arguments[index].clone_from(&self.arguments[index].text);
        }
        let own = self.own_programs();
        let devices = self.device_rows(cx);
        let shortcuts = self.shortcut_rows(cx);
        if self.settings != before {
            self.clear();
            self.look_for_programs();
            if let Some(system) = &self.system {
                let dir = system.settings.parent().unwrap_or(Path::new("/"));
                let saved = std::fs::create_dir_all(dir)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        g1::fs::write_atomic(&system.settings, self.settings.file().as_bytes())
                            .map_err(|e| e.to_string())
                    })
                    .map_err(|e| tr!("can't save the settings: {error}", error = e));
                self.fail(saved);
            }
        }
        column()
            .padding(20.0)
            .gap(12.0)
            .child(heading(&tr!("Settings"), 1))
            .children(self.messages())
            .children(theme)
            .child(settings_section(
                &tr!("Columns"),
                &tr!("They apply to agents that start after the change."),
                vec![
                    settings_row(
                        &tr!("Width"),
                        &tr!("Percent of the window for a new agent"),
                        width,
                    ),
                    settings_row(&tr!("Text size"), "", size),
                ],
            ))
            .child(settings_section(
                &tr!("Closing the app"),
                &tr!(
                    "Agents stop when the app closes, and start again with their project. Those on other \
                     devices go on."
                ),
                vec![settings_row(
                    &tr!("Keep conversations"),
                    &tr!("Off, each agent starts a new conversation. Its worktrees and work stay."),
                    keep,
                )],
            ))
            .child(settings_section(
                &tr!("Disk space"),
                &tr!(
                    "Builds fill folders that can be made again. The app looks at those of every project \
                     and worktree each half hour, and deletes one that is too large when nothing uses it \
                     or changed it for ten minutes. The next build takes longer."
                ),
                vec![
                    settings_row(&tr!("Delete large build folders"), "", empties),
                    settings_row(&tr!("Too large"), &tr!("Gigabytes for one folder"), limit),
                    settings_row(
                        &tr!("Build folders"),
                        &tr!(
                            "Names with a space between them, such as target node_modules. Only what \
                             git ignores counts."
                        ),
                        row().width(320.0).child(names.grow(1.0)),
                    ),
                ],
            ))
            .child(settings_section(
                &tr!("Programs"),
                &tr!("Extra arguments, such as --model, with a space between them."),
                programs,
            ))
            .child(settings_section(
                &tr!("Your own programs"),
                &tr!(
                    "Any other agent that runs in a terminal: its command, and the arguments that go on \
                     with the last conversation, if it has any."
                ),
                own,
            ))
            .child(settings_section(
                &tr!("Devices"),
                &tr!(
                    "Other computers with Linux, macOS or Windows that you reach with ssh. Adding one \
                     installs a small program there and a key that can only start it. An agent can do \
                     there what the user of the address can, so a user without administrator rights is \
                     best. Each project chooses its devices under Folders and files."
                ),
                devices,
            ))
            .child(settings_section(
                &tr!("Shortcuts"),
                &tr!(
                    "Keys the desktop uses itself don't reach this window. Press Change and then the new \
                     keys: if nothing happens, the desktop has them."
                ),
                shortcuts,
            ))
    }

    fn history_dialog(&mut self, cx: &Cx) -> Element {
        let project = &self.projects[self.chosen];
        let messages = self.office.team().history(&project.id);
        let mut list = column().id("message list").full_width().gap(16.0);
        if messages.is_empty() {
            list = list.child(muted(&tr!("No messages between agents yet.")));
        }
        for message in messages {
            list = list.child(
                column()
                    .full_width()
                    .gap(4.0)
                    .shrink(0.0)
                    .child(label(format!("{} → {}", message.from, message.to)).medium())
                    .child(label(&message.text).text_size(13.0).line_height(1.45)),
            );
        }
        let viewport = cx.viewport();
        let body = scroll_y(ElementId::new(&format!("messages {}", project.id)))
            .max_height((viewport.height * 0.55).min(540.0))
            .child(list);
        let close = btn_outline(&tr!("Close")).id("close messages");
        let mut open = !close.clicked();
        let description = tr!(
            "{project} · Up to {limit} messages this session, newest first",
            project = project.name,
            limit = crate::team::HISTORY_LIMIT
        );
        let dialog = dialog_card(&tr!("Agent messages"), &description, body, close)
            .width((viewport.width - 40.0).min(640.0));
        let popup = modal_backdrop(dialog, &mut open);
        if !open {
            self.history_open = false;
            self.refocus = true;
        }
        popup
    }

    fn dialogs(&mut self, cx: &Cx) -> Option<Element> {
        if let Some(goodbye) = self.goodbye.clone() {
            return Some(self.goodbye(&goodbye));
        }
        if self.history_open {
            return Some(self.history_dialog(cx));
        }
        if self.page == Page::Changes
            && let Some(project) = self.projects.get(self.chosen)
        {
            let checkouts = self.checkouts(project);
            if let Some(dialog) = self.changes.dialog(&checkouts) {
                return Some(dialog);
            }
        }
        if let Some(left) = self.discarding.clone() {
            let mut open = true;
            let about = tr!(
                "{work}. This work is deleted for good. To keep it, merge {branch} first, with Merge in the \
                 Changes view.",
                work = left.work.join(". "),
                branch = project::branch(&left.agent)
            );
            let title = tr!("Delete the work of {agent}?", agent = left.agent);
            let dialog = alert_dialog("discard", &title, &about, &tr!("Delete"), true, &mut open);
            if dialog.changed() {
                self.discarding = None;
                self.clean_up(move |store, projects| {
                    let project = projects.iter().find(|project| project.id == left.project);
                    store.discard(
                        project.ok_or_else(|| tr!("The project is gone."))?,
                        &left.agent,
                    )?;
                    Ok(vec![format!("{} ({})", left.agent, size(left.bytes))])
                });
            } else if !open {
                self.discarding = None;
            }
            return Some(dialog);
        }
        if self.removing {
            let mut open = true;
            let dialog = alert_dialog(
                "remove-project",
                &tr!("Remove this project?"),
                &tr!("Its folders and your work in them stay."),
                &tr!("Remove"),
                true,
                &mut open,
            );
            if dialog.changed() {
                self.removing = false;
                self.remove_project();
            } else if !open {
                self.removing = false;
            }
            return Some(dialog);
        }
        None
    }

    fn goodbye(&mut self, goodbye: &Goodbye) -> Element {
        let unsaved = !goodbye.open.is_empty();
        let is_boss = |name: &str| self.projects[self.chosen].is_boss(name);
        let (title, text) = match (&goodbye.leaving, unsaved) {
            (Leaving::Agent(name), false) if is_boss(name) => (
                tr!("Close {name}?", name = name),
                tr!("Its conversation ends. Nothing in the project's folders is left uncommitted."),
            ),
            (Leaving::Agent(name), false) => (
                tr!("Close {name}?", name = name),
                tr!(
                    "Its conversation ends. All of its work is merged, so its worktrees are removed."
                ),
            ),
            (Leaving::Agent(name), true) => (
                tr!("Close {name} with work left open?", name = name),
                tr!(
                    "Its conversation ends and it leaves the project. Changes and commits stay on disk \
                     where they are; programs in its terminal end."
                ),
            ),
            (Leaving::App, _) => (
                tr!("Close with work left open?"),
                tr!(
                    "The agents on this computer stop. Changes stay on disk where they are; programs in terminals end."
                ),
            ),
        };
        let mut lines = column().gap(4.0).full_width();
        for line in &goodbye.open {
            lines = lines.child(label(format!("• {line}")).text_size(13.0));
        }
        let lines = scroll_y("left open").max_height(220.0).child(lines);
        let cancel = btn_outline(&tr!("Cancel")).id("stay");
        let close_label = if unsaved {
            tr!("Close anyway")
        } else {
            tr!("Close")
        };
        let close = btn(
            &close_label,
            if unsaved {
                Variant::Danger
            } else {
                Variant::Primary
            },
            Size::Md,
        )
        .id("leave");
        let mut buttons = row().gap(8.0).child(cancel.clone());
        let look = btn_outline(&tr!("Show changes")).id("show changes");
        if let Leaving::Agent(name) = &goodbye.leaving
            && unsaved
        {
            if look.clicked() {
                self.changes.show(name);
                self.page = Page::Changes;
                self.goodbye = None;
            }
            buttons = buttons.child(look);
        }
        let mut open = !cancel.clicked();
        let dialog = modal_backdrop(
            dialog_card(&title, &text, lines, buttons.child(close.clone())),
            &mut open,
        );
        if close.clicked() {
            self.goodbye = None;
            match &goodbye.leaving {
                Leaving::Agent(name) => self.close(name),
                Leaving::App => self.leave = true,
            }
        } else if !open {
            self.goodbye = None;
            self.refocus = true;
        }
        dialog
    }

    fn remove_project(&mut self) {
        self.clear();
        let at = self.chosen;
        if let Some(system) = &self.system
            && let Err(error) = system.store.remove(&mut self.projects[at])
        {
            self.error = error;
            self.read_details();
            return;
        }
        let project = self.projects.remove(at);
        self.panes.remove(&project.id);
        self.focus.remove(&project.id);
        self.details.clear();
        if self.projects.is_empty() {
            self.chosen = 0;
            self.page = Page::NewProject;
        } else {
            self.choose(at.min(self.projects.len() - 1));
        }
    }

    /// What decides which elements there are: a frame that changed it is followed by another.
    fn shape(&self) -> impl PartialEq + use<> {
        (
            (self.page, self.chosen, self.collapsed, self.goodbye.clone()),
            (self.changes.shape(), self.starting, self.leave),
            (self.model_list.clone(), self.picked.clone(), self.usage_at),
            self.projects.clone(),
            (self.error.clone(), self.note.clone(), self.busy.clone()),
            (
                self.removing,
                self.history_open,
                self.refocus,
                self.details.len(),
            ),
            (self.folder.text.clone(), self.look, self.list),
            (
                self.settings.own.len(),
                self.settings.shortcuts.clone(),
                self.recording,
                self.refused.clone(),
            ),
        )
    }

    fn draw(&mut self, cx: &mut Cx) -> Element {
        let sidebar = self.sidebar();
        if self.page != Page::Settings {
            self.recording = None;
            self.refused = None;
        }
        let page = match self.page {
            Page::Agents if self.projects.is_empty() => self.new_project(cx),
            Page::Agents => self.agents(cx),
            Page::Changes => self.changes(cx),
            Page::Folders => self.folders(cx),
            Page::NewProject => self.new_project(cx),
            Page::Usage => self.usage(cx),
            Page::Settings => self.settings(cx),
        };
        if let Some(wish) = self.changes.take_wish() {
            self.grant(wish);
        }
        let page = if matches!(self.page, Page::Agents | Page::Changes) {
            page
        } else {
            scroll_y("page").full_size().child(page)
        };
        let line = current_theme().palette.line;
        row()
            .full_size()
            .child(sidebar.shrink(0.0))
            .child(div().width(1.0).full_height().shrink(0.0).background(line))
            .child(column().grow(1.0).full_height().child(page))
            .children(self.dialogs(cx))
    }
}

impl View for Code {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let before = self.shape();
        self.poll(cx);
        self.recolor();
        tess_ui::use_theme(cx, self.look.theme());
        cx.set_blur_behind(self.look.see_through());
        let root = ornate(|| self.draw(cx));
        if before != self.shape() {
            cx.request_redraw();
        }
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(root)
    }

    fn on_close(&mut self) -> bool {
        match (&self.looking, &self.goodbye) {
            _ if self.system.is_none() => true,
            // Asked again while git doesn't answer.
            (Some((Leaving::App, _)), _) => true,
            (
                _,
                Some(Goodbye {
                    leaving: Leaving::App,
                    ..
                }),
            ) => false,
            _ => {
                self.goodbye = None;
                self.take_leave(Leaving::App);
                false
            }
        }
    }

    fn on_action(&mut self, action: Action, cx: &mut Cx) {
        let id = self.id();
        if action == CHANGES {
            return self.turn();
        }
        if action == TERMINAL {
            let focus = self.focus.get(&id).copied().unwrap_or(0);
            return self.toggle_shell(cx, focus);
        }
        let Some(project) = self.projects.get_mut(self.chosen) else {
            return;
        };
        let focus = self.focus.entry(id).or_default();
        match action {
            NEXT | PREVIOUS => {
                *focus = strip::step(*focus, project.agents.len(), action == NEXT);
                self.refocus = true;
            }
            WIDER | NARROWER => {
                if let Some(agent) = project.agents.get_mut(*focus) {
                    let step = if action == WIDER { 0.05 } else { -0.05 };
                    agent.width = (agent.width + step).clamp(*WIDTHS.start(), *WIDTHS.end());
                    self.save(self.chosen);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{Scratch, commit};
    use std::io::Write;

    use g1::ui::{InputEvent, Key, MouseButton, Point, Size as Area, Theme, Ui};

    const WINDOW: Area = Area::new(1200.0, 2200.0);

    struct Zoomed<'a>(&'a mut Code, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }

        fn on_action(&mut self, action: Action, cx: &mut Cx) {
            self.0.on_action(action, cx);
        }
    }

    fn frames(ui: &mut Ui, app: &mut Code, count: usize) -> f32 {
        let mut zoomed = Zoomed(app, 1.0);
        for _ in 0..count {
            ui.frame(&mut zoomed, WINDOW, 1.0, 1.0 / 60.0);
        }
        zoomed.1
    }

    fn place(ui: &Ui, id: &str) -> Option<g1::ui::Rect> {
        let id = ElementId::new(id);
        ui.rect_of(id)
            .or_else(|| ui.rect_of(id.child(1)))
            .or_else(|| ui.rect_of(id.child(0)))
    }

    fn click(ui: &mut Ui, app: &mut Code, id: &str) {
        frames(ui, app, 3);
        let r = place(ui, id).unwrap_or_else(|| panic!("missing {id}"));
        click_at(ui, app, r);
    }

    fn click_at(ui: &mut Ui, app: &mut Code, r: g1::ui::Rect) {
        let zoom = frames(ui, app, 1);
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.0) * zoom,
            (r.y + r.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        frames(ui, app, 3);
    }

    fn press(ui: &mut Ui, app: &mut Code, held: Key, key: Key) {
        for key in [held, key] {
            ui.push_event(InputEvent::KeyDown { key, repeat: false });
        }
        for key in [key, held] {
            ui.push_event(InputEvent::KeyUp(key));
        }
        frames(ui, app, 3);
    }

    fn sample() -> (Ui, Code) {
        let mut app = Code::new(None, Appearance::default());
        app.open().expect("samples open");
        (Ui::new(Theme::dark()), app)
    }

    #[test]
    fn messages_open_from_both_project_views() {
        let (mut ui, mut app) = sample();
        for page in [Page::Agents, Page::Changes] {
            app.page = page;
            click(&mut ui, &mut app, "agent messages");
            assert!(app.history_open);
            if page == Page::Agents {
                let height = |ui: &Ui| place(ui, "messages garden").expect("history").height;
                let before = height(&ui);
                assert!(before > 0.0);
                app.office
                    .team()
                    .record("garden", "claude", "codex", "Thanks!");
                frames(&mut ui, &mut app, 3);
                assert!(height(&ui) > before);
            }
            click(&mut ui, &mut app, "close messages");
            assert!(!app.history_open);
        }
    }

    #[test]
    fn long_messages_scroll_to_the_end_without_moving_close() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "agent messages");
        let zoom = frames(&mut ui, &mut app, 24);
        let text = "A long message that wraps across multiple lines. ".repeat(30);
        for _ in 0..crate::team::HISTORY_LIMIT {
            app.office.team().record("garden", "one", "two", &text);
        }
        frames(&mut ui, &mut app, 2);
        let body = ui.rect_of("messages garden").expect("history");
        let close = ui.rect_of("close messages").expect("close");
        let list = |ui: &Ui| ui.rect_of("message list").expect("list");
        assert!(
            list(&ui).height > body.height * 100.0,
            "{:?} {body:?}",
            list(&ui)
        );
        assert!(body.bottom() <= close.y);
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (body.x + 20.0) * zoom,
            (body.y + 20.0) * zoom,
        )));
        let mut scroll = |y| {
            ui.push_event(InputEvent::Scroll { x: 0.0, y });
            frames(&mut ui, &mut app, 2);
            assert_eq!(ui.rect_of("close messages"), Some(close));
            list(&ui)
        };
        assert!(scroll(-1.0).y < body.y);
        assert!((scroll(-100_000.0).bottom() - body.bottom()).abs() < 1.0);
        assert!((scroll(100_000.0).y - body.y).abs() < 1.0);
    }

    #[test]
    fn the_strip_follows_the_keyboard_round_the_agents() {
        let (mut ui, mut app) = sample();
        frames(&mut ui, &mut app, 3);
        let focus = |app: &Code| app.focus["garden"];
        press(&mut ui, &mut app, Key::Ctrl, Key::Right);
        press(&mut ui, &mut app, Key::Ctrl, Key::Right);
        assert_eq!(focus(&app), 2);
        frames(&mut ui, &mut app, 200);
        assert!(place(&ui, "close claude-2").is_some());
        assert!(
            place(&ui, "close claude").is_none(),
            "the first column scrolled away"
        );
        press(&mut ui, &mut app, Key::Ctrl, Key::Right);
        assert_eq!(focus(&app), 0);
        press(&mut ui, &mut app, Key::Alt, Key::Right);
        assert!((app.projects[0].agents[0].width - 0.55).abs() < 0.001);
    }

    #[test]
    fn a_shortcut_takes_the_keys_that_are_pressed_for_it() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "Settings");
        click(&mut ui, &mut app, "change shortcut 0");
        press(&mut ui, &mut app, Key::Ctrl, Key::Escape);
        assert!(app.recording.is_none() && !app.settings.shortcuts.is_changed(0));
        click(&mut ui, &mut app, "change shortcut 0");
        press(&mut ui, &mut app, Key::Alt, Key::Right);
        assert!(app.refused.is_some() && !app.settings.shortcuts.is_changed(0));
        click(&mut ui, &mut app, "change shortcut 0");
        press(&mut ui, &mut app, Key::Ctrl, Key::Enter);
        assert!(app.recording.is_none() && app.refused.is_none());
        assert_eq!(app.settings.shortcuts.keys(0), ["Ctrl+Enter"]);

        click(&mut ui, &mut app, "project garden");
        press(&mut ui, &mut app, Key::Ctrl, Key::Right);
        assert_eq!(app.focus["garden"], 0);
        press(&mut ui, &mut app, Key::Ctrl, Key::Enter);
        assert_eq!(app.focus["garden"], 1);

        click(&mut ui, &mut app, "Settings");
        click(&mut ui, &mut app, "reset shortcut 0");
        assert!(!app.settings.shortcuts.is_changed(0));
    }

    #[test]
    fn a_collapsed_sidebar_still_opens_the_settings() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "code-sidebar");
        assert!(app.collapsed);
        click(&mut ui, &mut app, "Settings");
        assert!(app.page == Page::Settings && app.collapsed);
    }

    #[test]
    fn the_boss_closes_last() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "close claude");
        assert!(app.goodbye.is_none() && !app.error.is_empty());
        app.close("codex");
        app.close("claude-2");
        assert_eq!(app.projects[0].agents.len(), 1);
        click(&mut ui, &mut app, "close claude");
        let goodbye = app.goodbye.clone().expect("a question");
        assert_eq!(goodbye.leaving, Leaving::Agent("claude".into()));
        click(&mut ui, &mut app, "leave");
        assert!(app.projects[0].agents.is_empty());
    }

    #[test]
    fn changes_are_looked_at_by_agent_list_file_and_version() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "changes of codex");
        assert!(app.page == Page::Changes);
        frames(&mut ui, &mut app, 5);
        assert!(place(&ui, "deliver").is_some() && place(&ui, "branches").is_none());
        assert!(
            place(&ui, "commit").is_none(),
            "all work has nothing to commit"
        );
        click(&mut ui, &mut app, "file src/bed.rs");
        click(&mut ui, &mut app, "split");
        let versions = ElementId::new("shown");
        for version in 1..=3 {
            frames(&mut ui, &mut app, 3);
            let button = ui.rect_of(versions.child(version)).expect("version");
            click_at(&mut ui, &mut app, button);
        }
        assert!(
            ui.rect_of(versions.child(4)).is_none(),
            "Rust has no preview"
        );
        click(&mut ui, &mut app, "file NOTES.md");
        frames(&mut ui, &mut app, 3);
        let preview = ui.rect_of(versions.child(4)).expect("a preview");
        click_at(&mut ui, &mut app, preview);
        frames(&mut ui, &mut app, 3);

        click(&mut ui, &mut app, "tab claude");
        frames(&mut ui, &mut app, 5);
        for button in ["branches", "merge", "fetch", "push", "commit", "discard"] {
            assert!(place(&ui, button).is_some(), "{button}");
        }
        click(&mut ui, &mut app, "merge");
        click(&mut ui, &mut app, "branch code/codex");
        click(&mut ui, &mut app, "Merge");
        assert!(app.note.contains("sample"), "{}", app.note);
        let history = ElementId::new("change lists").child(2);
        frames(&mut ui, &mut app, 3);
        let history = ui.rect_of(history).expect("history");
        click_at(&mut ui, &mut app, history);
        click(&mut ui, &mut app, "commit 9ac01be442");
        click(&mut ui, &mut app, "file src/bed.rs");
        click(&mut ui, &mut app, "all commits");
        press(&mut ui, &mut app, Key::Ctrl, Key::Right);
        assert_eq!(app.focus["garden"], 0, "columns have no keys here");
        click(&mut ui, &mut app, "New agent");
        click(&mut ui, &mut app, "start opencode");
        assert!(app.page == Page::Agents && app.projects[0].agents.len() == 4);
    }

    #[test]
    fn an_agent_has_a_terminal_that_stays_while_hidden() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "open shell codex");
        let shell = |app: &Code| {
            app.panes["garden"][1]
                .shell
                .as_ref()
                .map(|shell| shell.shown)
        };
        assert_eq!((shell(&app), app.focus["garden"]), (Some(true), 1));
        assert!(place(&ui, "end shell codex").is_some());
        press(&mut ui, &mut app, Key::Ctrl, Key::Backquote);
        assert_eq!(shell(&app), Some(false));
        press(&mut ui, &mut app, Key::Ctrl, Key::Backquote);
        click(&mut ui, &mut app, "end shell codex");
        assert_eq!(shell(&app), None);
    }

    #[test]
    fn a_page_is_beside_its_agent_until_it_is_closed() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "project poster");
        frames(&mut ui, &mut app, 5);
        let page = place(&ui, "page poster claude").expect("a page");
        let agent = place(&ui, "open shell claude").expect("a column");
        assert!(page.width > 300.0 && page.height > 1000.0, "{page:?}");
        assert!(agent.y < page.y);
        click(&mut ui, &mut app, "close page poster claude");
        assert!(place(&ui, "page poster claude").is_none());

        click(&mut ui, &mut app, "Folders and files");
        click(&mut ui, &mut app, "plugin preview");
        assert!(app.projects[2].plugins.is_empty());
        click(&mut ui, &mut app, "plugin preview");
        assert_eq!(app.projects[2].plugins, ["preview"]);
    }

    #[test]
    fn files_for_pages_go_with_the_agent() {
        let (scratch, mut app) = two_agents("page-files");
        let folder = scratch.0.join("pages/app/two");
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::write(folder.join("a.html"), "a").expect("write");
        let mut team = app.office.team();
        team.pages_mut("app", "two").show(plugin::sample());
        drop(team);
        app.close("two");
        assert!(!folder.exists());
        assert!(app.office.team().pages("app", "two").open.is_empty());
    }

    #[test]
    fn a_new_agent_gets_the_chosen_model() {
        let (mut ui, mut app) = sample();
        let choose = |ui: &mut Ui, app: &mut Code, start: &str| {
            let list = ElementId::new(&format!("model of {start}"));
            let button = ui.rect_of(list.child(0)).expect("a list");
            click_at(ui, app, button);
            assert!(app.model_list.is_some());
            frames(ui, app, 60);
            let option = ui.rect_of(list.child(3)).expect("a model");
            click_at(ui, app, option);
            assert_eq!(app.model_list, None);
        };
        click(&mut ui, &mut app, "New agent");
        frames(&mut ui, &mut app, 5);
        choose(&mut ui, &mut app, "start claude");
        assert!(app.starting, "the menu stays open");
        click(&mut ui, &mut app, "start claude");
        click(&mut ui, &mut app, "New agent");
        click(&mut ui, &mut app, "start codex");
        let agents = &app.projects[0].agents;
        assert_eq!(
            (agents[3].model.as_str(), agents[4].model.as_str()),
            ("opus", "")
        );

        click(&mut ui, &mut app, "project website");
        frames(&mut ui, &mut app, 5);
        choose(&mut ui, &mut app, "start codex");
        click(&mut ui, &mut app, "start codex");
        assert_eq!(app.projects[1].agents[0].model, "small");
    }

    #[test]
    fn a_project_chooses_its_devices_and_agents_start_on_them() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "New agent");
        assert!(place(&ui, "start codex on mac").is_none(), "it isn't there");
        click(&mut ui, &mut app, "start claude on mac");
        let agents = &app.projects[0].agents;
        let away = agents[3].away.as_ref().expect("on a device");
        assert_eq!(
            (away.device.as_str(), agents[0].away.is_none()),
            ("mac", true)
        );

        app.page = Page::Changes;
        click(&mut ui, &mut app, "tab claude-2");
        let scene = away_agents(&app.projects[0]);
        assert_eq!(scene, ["claude-2", "claude-4"]);
        click(&mut ui, &mut app, "Folders and files");
        click(&mut ui, &mut app, "allow mac");
        click(&mut ui, &mut app, "allow windows-pc");
        assert_eq!(app.projects[0].devices, ["windows-pc"]);
        click(&mut ui, &mut app, "Settings");
        click(&mut ui, &mut app, "remove device mac");
        assert!(app.error.contains("Close them first"));
        click(&mut ui, &mut app, "update device windows-pc");
        assert!(app.note.contains("sample") && app.setup.is_none());
    }

    #[test]
    fn what_closed_agents_left_is_shown_and_deleted_after_a_question() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "Folders and files");
        click(&mut ui, &mut app, "remove leftover claude-5");
        assert!(app.note.contains("samples") && app.discarding.is_none());
        click(&mut ui, &mut app, "remove leftover claude-6");
        assert!(app.discarding.is_some() && app.note.is_empty());

        let (scratch, mut app) = two_agents("leftover");
        let tree = scratch.0.join("data/projects/app/worktrees/two/app");
        commit(&tree, "work", "x");
        app.projects[0].agents.truncate(1);
        let store = app.system.as_ref().expect("system").store.clone();
        let look = |app: &Code| tidy::survey(&store, &app.projects, &[]);
        app.survey = look(&app);
        app.tidy();
        assert!(app.job.is_none(), "the work isn't merged");
        crate::git::merge(&app.projects[0].folders[0].path, "code/two").expect("merge");
        app.survey = look(&app);
        app.tidy();
        let done = app.job.take().expect("a job").recv().expect("done");
        assert!(matches!(done, Ok(Done::Cleaned(gone)) if gone.len() == 1));
        assert!(!tree.exists());
    }

    #[test]
    fn draws_every_page_in_every_theme() {
        for preset in ThemePreset::ALL {
            let mut app = Code::new(
                None,
                Appearance {
                    preset,
                    ..Default::default()
                },
            );
            app.open().expect("samples open");
            let mut ui = Ui::new(Theme::dark());
            for tab in ["tab claude", "tab codex"] {
                app.page = Page::Changes;
                click(&mut ui, &mut app, tab);
                frames(&mut ui, &mut app, 5);
            }
            click(&mut ui, &mut app, "Folders and files");
            assert!(app.page == Page::Folders && app.details.len() == 2);
            click(&mut ui, &mut app, "Settings");
            assert!(app.page == Page::Settings);
            click(&mut ui, &mut app, "Usage");
            assert!(app.page == Page::Usage && app.usage.len() == Kind::COUNT);
            click(&mut ui, &mut app, "New project");
            click(&mut ui, &mut app, "project website");
            click(&mut ui, &mut app, "start claude");
            assert_eq!(app.projects[1].agents.len(), 1, "{preset:?}");
        }
    }

    #[test]
    fn a_program_of_the_owner_is_added_started_and_removed() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "Settings");
        for (field, text) in app.adding.iter_mut().zip(["Qwen", "qwen", "--continue"]) {
            field.set_text(text);
        }
        click(&mut ui, &mut app, "Add program");
        let own = Own {
            id: "qwen".into(),
            name: "Qwen".into(),
            command: "qwen".into(),
            resume: "--continue".into(),
        };
        assert_eq!(app.settings.own, [own]);
        assert!(app.adding.iter().all(|field| field.text.is_empty()));
        click(&mut ui, &mut app, "project website");
        click(&mut ui, &mut app, "start qwen");
        assert_eq!(app.projects[1].agents[0].kind, Kind::Own("qwen".into()));
        click(&mut ui, &mut app, "Settings");
        click(&mut ui, &mut app, "remove program qwen");
        assert!(app.settings.own.is_empty() && app.own.is_empty());
        assert_eq!(app.projects[1].agents.len(), 1);
    }

    #[test]
    fn a_chosen_folder_is_filled_in_and_cancelling_keeps_the_old() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "New project");
        click(&mut ui, &mut app, "choose folder");
        assert_eq!(app.folder.text, "/home/alex/sample");
        app.picked(Ok(None));
        assert!(app.error.is_empty());
        app.picked(Err(DialogError::Unsupported));
        assert_eq!(app.folder.text, "/home/alex/sample");
        assert!(!app.error.is_empty());
        click(&mut ui, &mut app, "Create project");
        assert_eq!(app.projects.len(), 4);
    }

    #[test]
    fn the_theme_is_chosen_only_without_one_of_the_desktop() {
        let (mut ui, mut app) = sample();
        click(&mut ui, &mut app, "Settings");
        let before = app.look;
        let list = ElementId::new("theme");
        let button = ui.rect_of(list.child(0)).expect("list");
        click_at(&mut ui, &mut app, button);
        assert_eq!(app.list, Some(0));
        frames(&mut ui, &mut app, 60);
        let option = ui.rect_of(list.child(3)).expect("option");
        click_at(&mut ui, &mut app, option);
        let chosen = ThemePreset::ALL[2];
        assert_ne!(chosen, before.preset);
        assert_eq!((app.look.preset, app.list), (chosen, None));

        let scratch = Scratch::new("theme");
        let mut open = |own_theme| {
            std::fs::write(scratch.0.join("code.conf"), app.settings.file()).expect("settings");
            let system = System {
                store: Store {
                    root: scratch.0.join("data"),
                },
                settings: scratch.0.join("code.conf"),
                socket: scratch.0.join("socket"),
                pages: scratch.0.join("pages"),
                own_theme,
                program: "/nonexistent/tess-code".into(),
            };
            let mut app = Code::new(Some(system), before);
            let look = app.look;
            click(&mut ui, &mut app, "Settings");
            (look.preset, place(&ui, "theme").is_some())
        };
        assert_eq!(open(true), (chosen, true));
        assert_eq!(open(false), (before.preset, false));
    }

    /// Frames until git is done.
    fn settle(ui: &mut Ui, app: &mut Code, done: impl Fn(&Code) -> bool) {
        for _ in 0..500 {
            frames(ui, app, 1);
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("git takes too long: {} {}", app.error, app.busy);
    }

    #[test]
    fn unsaved_work_is_asked_about_before_an_agent_or_the_app_closes() {
        let (scratch, mut app) = two_agents("unsaved");
        let mut ui = Ui::new(Theme::dark());
        let project = app.projects[0].clone();
        let tree = app
            .system
            .as_ref()
            .expect("system")
            .store
            .places(&project, "two");
        app.panes.insert(project.id.clone(), Vec::new());

        app.take_leave(Leaving::Agent("two".into()));
        settle(&mut ui, &mut app, |app| app.goodbye.is_some());
        assert!(app.goodbye.take().expect("goodbye").open.is_empty());

        commit(&tree[0], "work", "1");
        app.take_leave(Leaving::Agent("two".into()));
        settle(&mut ui, &mut app, |app| app.goodbye.is_some());
        let open = app.goodbye.take().expect("goodbye").open;
        assert_eq!(open, ["1 commit in app not merged"]);
        assert!(!app.on_close(), "it looks first");
        settle(&mut ui, &mut app, |app| app.looking.is_none());
        assert!(app.goodbye.is_none(), "a commit stays with the agent");

        std::fs::write(tree[0].join("draft"), "1").expect("write");
        assert!(!app.on_close());
        settle(&mut ui, &mut app, |app| app.goodbye.is_some());
        let open = app.goodbye.clone().expect("goodbye").open;
        assert_eq!(open, ["two: 1 file in app not committed"]);
        assert!(!app.on_close(), "the question stays");
        click(&mut ui, &mut app, "stay");
        assert!(app.goodbye.is_none() && !app.leave);
        drop(scratch);
    }

    #[test]
    fn changes_open_a_model_without_an_agent_page() {
        let (scratch, mut app) = two_agents("model-preview");
        let mut ui = Ui::new(Theme::dark());
        let dir = scratch.0.join("app");
        let triangle = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        commit(&dir, "part.obj", triangle);
        std::fs::write(dir.join("part.obj"), triangle.replace("1 0 0", "2 0 0")).expect("write");
        app.panes.insert(app.projects[0].id.clone(), Vec::new());
        app.page = Page::Changes;
        app.changes.show("one");
        let wait_for_model = |ui: &mut Ui, app: &mut Code| {
            for _ in 0..200 {
                frames(ui, app, 1);
                if place(ui, "model front changes").is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("missing model controls");
        };
        wait_for_model(&mut ui, &mut app);
        let before = ui
            .rect_of(ElementId::new("page side").child(1))
            .expect("before");
        click_at(&mut ui, &mut app, before);
        wait_for_model(&mut ui, &mut app);
        click(&mut ui, &mut app, "model top changes");
        let diff = ui.rect_of(ElementId::new("shown").child(1)).expect("diff");
        click_at(&mut ui, &mut app, diff);
        frames(&mut ui, &mut app, 3);
        assert!(place(&ui, "split").is_some());
    }

    #[test]
    fn git_runs_from_the_changes_view() {
        let (scratch, mut app) = two_agents("grant");
        let mut ui = Ui::new(Theme::dark());
        let project = app.projects[0].clone();
        let places = app
            .system
            .as_ref()
            .expect("system")
            .store
            .places(&project, "two");
        std::fs::write(places[0].join("work"), "1\n").expect("write");
        app.panes.insert(project.id, Vec::new());
        app.page = Page::Changes;
        app.changes.show("two");
        settle(&mut ui, &mut app, |app| {
            app.changes.lines(&app.checkouts(&app.projects[0]), "two").1
        });
        frames(&mut ui, &mut app, 3);
        let uncommitted = ui.rect_of(ElementId::new("change lists").child(2));
        click_at(&mut ui, &mut app, uncommitted.expect("the list"));
        app.changes.write_summary("Work");
        click(&mut ui, &mut app, "commit");
        settle(&mut ui, &mut app, |app| app.job.is_none());
        assert!(app.error.is_empty(), "{}", app.error);
        assert_eq!(
            git::git(&places[0], &["log", "-1", "--format=%s"]).as_deref(),
            Ok("Work")
        );
        let checkout = app.checkouts(&app.projects[0]).pop().expect("checkout");
        settle(&mut ui, &mut app, |app| {
            app.changes
                .state(&checkout)
                .is_some_and(|state| state.unmerged == 1)
        });
        click(&mut ui, &mut app, "deliver");
        settle(&mut ui, &mut app, |app| {
            app.job.is_none() && !app.note.is_empty()
        });
        assert!(scratch.0.join("app/work").exists());
    }

    #[test]
    fn conversations_start_anew_when_the_owner_wants_that() {
        for keep in [true, false] {
            let (scratch, app) = two_agents(if keep { "keep" } else { "anew" });
            let mut system = app.system.expect("system");
            system.store.save(&app.projects[0]).expect("save");
            let settings = Settings {
                keep_conversations: keep,
                ..Settings::default()
            };
            system.settings = scratch.0.join("code.conf");
            std::fs::write(&system.settings, settings.file()).expect("settings");
            let mut app = Code::new(Some(system), Appearance::default());
            // Their program isn't started here.
            app.projects[0].agents.iter_mut().for_each(|agent| {
                agent.kind = Kind::Own("missing".into());
            });
            app.choose(0);
            let kept = |agent: &Agent| agent.session == "s" && agent.started;
            assert!(
                app.projects[0]
                    .agents
                    .iter()
                    .all(|agent| kept(agent) == keep)
            );
        }
    }

    /// A project with a repository and the agents `one` and `two`, whose programs don't run.
    fn two_agents(name: &str) -> (Scratch, Code) {
        let scratch = Scratch::new(name);
        let repository = scratch.repository("app");
        commit(&repository, "AGENTS.md", "rules");
        let store = Store {
            root: scratch.0.join("data"),
        };
        store.create("", &repository).expect("project");
        let system = System {
            store,
            settings: scratch.0.join("code.conf"),
            socket: scratch.0.join("socket"),
            pages: scratch.0.join("pages"),
            own_theme: true,
            program: "/nonexistent/tess-code".into(),
        };
        let mut app = Code::new(Some(system), Appearance::default());
        // Not `new_agent`, which would start a program that is installed on this computer.
        let project = app.projects[0].clone();
        let system = app.system.as_ref().expect("system");
        for name in ["one", "two"] {
            app.projects[0].agents.push(Agent {
                name: name.into(),
                kind: Kind::Claude,
                session: "s".into(),
                model: String::new(),
                started: true,
                width: 0.5,
                away: None,
            });
        }
        system
            .store
            .make_worktrees(&project, "two")
            .expect("worktrees");
        (scratch, app)
    }

    /// Starts Claude Code on the device in the folder `TESS_CODE_DEVICE`, shows its screen and closes it.
    #[test]
    #[ignore = "needs a device"]
    fn a_real_agent_on_a_device() {
        let device = PathBuf::from(std::env::var_os("TESS_CODE_DEVICE").expect("a device"));
        let name = device
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name");
        let (scratch, mut app) = two_agents("real-device");
        app.look_for_programs();
        app.office
            .open_devices(device.parent().expect("a folder").into());
        let agent = &mut app.projects[0].agents[1];
        agent.started = false;
        agent.session = agent.kind.new_session();
        agent.away = Some(Away {
            device: name.into(),
            id: format!("try-{}", std::process::id()),
        });
        let show = |app: &mut Code, seconds| {
            app.panes
                .insert("app".into(), vec![Pane::new(false, Ok(None))]);
            app.start(0, 1);
            std::thread::sleep(Duration::from_secs(seconds));
            let pane = &mut app.panes.get_mut("app").expect("panes")[1];
            assert!(!pane.check() && pane.ended.is_none(), "{:?}", pane.ended);
            let screen = pane.terminal.as_ref().expect("a terminal").screen();
            let screen = screen.expect("a screen");
            let lines: Vec<String> = (0..screen.rows).map(|row| screen.line(row)).collect();
            drop(writeln!(std::io::stdout(), "{}", lines.join("\n")));
            lines.concat()
        };
        assert!(show(&mut app, 12).contains("Claude"));
        assert!(show(&mut app, 5).contains("Claude"), "it is found again");
        let member = app.office.team().member("app", "two").expect("member");
        app.panes.clear();
        assert_eq!(away::close(&app.office, &member), Ok(()));
        drop(scratch);
    }

    #[test]
    fn a_second_agent_gets_worktrees_and_leaves_none() {
        let (scratch, mut app) = two_agents("view");
        let repository = scratch.0.join("app");
        let mut ui = Ui::new(Theme::dark());
        let system = app.system.as_ref().expect("system");
        let places = system.store.places(&app.projects[0], "two");
        assert!(places[0].join("AGENTS.md").exists() && places[0] != repository);
        app.close("two");
        for _ in 0..500 {
            frames(&mut ui, &mut app, 1);
            if app.job.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.job.is_none() && app.note.is_empty(), "{}", app.note);
        assert!(!places[0].exists());
    }
}
