//! The Syncthing page, there while the plugin `syncthing` is installed. It does over Syncthing's
//! REST API what its web interface does: folders, devices, offers of other devices, old versions and
//! every setting. It reads the state again every three seconds while it is shown.

mod api;
mod device;
mod folder;
mod form;
mod info;
mod options;
pub(crate) mod state;

use crate::words::in_language;
use g1::uic::tr;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use g1::http::Method;
use g1::llm::JsonValue;
use g1::ui::{Cx, Element, column, label, row, spacer};
use g1::uic::{
    Size, Tone, UiIcon, Variant, badge, btn, callout, current_theme, heading, muted, overline,
    settings_row, settings_section, ui_icon_button,
};

use crate::json::{at, flag, items_mut, list, members, number, put, strings, text};
use api::{Api, Error, encode};
use device::DeviceEditor;
use folder::{Editing, FolderEditor, Ignores};
use form::id;
use info::{About, Info};
use options::{AdvancedEditor, OptionsEditor};
use state::{State, amount, bytes, device_label, duration, folder_label, share, short, when};

use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(3);
/// How long Syncthing may take to answer after it was started.
const STARTING: Duration = Duration::from_secs(30);
const SERVICE: &str = "syncthing.service";

type Edit = Box<dyn FnOnce(&mut JsonValue) + Send>;

/// One part of a change, in the order they run.
enum Step {
    /// Changes the configuration as it is by then, so what others changed stays.
    Config(Edit),
    /// A `POST`.
    Call(String, Option<JsonValue>),
    /// A `DELETE`.
    Delete(String),
    /// Writes the ignore patterns of a folder; unless `instead`, only where it has none.
    Ignores {
        folder: String,
        lines: JsonValue,
        instead: bool,
    },
    Restore {
        folder: String,
        files: JsonValue,
    },
    /// `systemctl --user` with the service.
    Service(&'static [&'static str]),
    /// Saves what the makers of Syncthing need to help.
    Bundle,
}

impl Step {
    fn config(edit: impl FnOnce(&mut JsonValue) + Send + 'static) -> Step {
        Step::Config(Box::new(edit))
    }

    fn post(path: impl Into<String>) -> Step {
        Step::Call(path.into(), None)
    }
}

/// A question before something that can't be taken back.
struct Question {
    title: String,
    about: String,
    yes: String,
    doing: String,
    steps: Vec<Step>,
}

/// Something the owner asked for on any of the screens.
enum Go {
    Run(String, Vec<Step>),
    Ask(Question),
    Info(About),
    /// Opens a folder on a tab.
    Folder(String, usize),
    /// Adds the folder of an offer: its id and the device that offers it.
    Offered(String, String),
    NewFolder,
    FolderDefaults,
    Device(String),
    /// Adds a device, by its id and name if it asked itself.
    NewDevice(String, String),
    DeviceDefaults,
    Options(usize),
    Advanced,
    /// Opens the web interface, or another page.
    Web(Option<String>),
}

impl Go {
    fn run(doing: &str, steps: Vec<Step>) -> Go {
        Go::Run(doing.into(), steps)
    }

    fn edit(doing: &str, edit: impl FnOnce(&mut JsonValue) + Send + 'static) -> Go {
        Go::run(doing, vec![Step::config(edit)])
    }
}

/// What an editor wants from the page.
enum Asked {
    Save,
    Close,
    Remove,
    Go(Go),
}

enum Screen {
    Home,
    Folder(Box<FolderEditor>),
    Device(Box<DeviceEditor>),
    Options(Box<OptionsEditor>),
    Advanced(Box<AdvancedEditor>),
    Info(Box<Info>),
    Ask(Question),
}

/// The buttons below an editor. Removing asks once more, through `removing`.
fn footer(
    problem: Option<String>,
    removable: bool,
    removing: &mut bool,
) -> (Element, Option<Asked>) {
    let mut asked = None;
    let mut bar = row().gap(8.0).align_center();
    if *removing {
        let yes = btn(&tr!("Remove"), Variant::Danger, Size::Md).id("st-remove-yes");
        let no = btn(&tr!("Keep"), Variant::Outline, Size::Md).id("st-remove-no");
        if yes.clicked() {
            asked = Some(Asked::Remove);
        }
        if no.clicked() {
            *removing = false;
        }
        return (bar.child(yes).child(no), asked);
    }
    let save = btn(&tr!("Save"), Variant::Primary, Size::Md)
        .id("st-save")
        .disabled(problem.is_some());
    let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("st-cancel");
    if save.clicked() && problem.is_none() {
        asked = Some(Asked::Save);
    }
    if cancel.clicked() {
        asked = Some(Asked::Close);
    }
    bar = bar.child(save).child(cancel);
    if let Some(problem) = problem {
        bar = bar.child(muted(&problem).shrink(1.0));
    }
    if removable {
        let remove = btn(&tr!("Remove"), Variant::Ghost, Size::Md).id("st-remove");
        if remove.clicked() {
            *removing = true;
        }
        bar = bar.child(spacer()).child(remove);
    }
    (bar, asked)
}

/// Runs the steps and returns what to tell the owner, which may be nothing.
fn run(home: &Path, steps: Vec<Step>) -> Result<String, String> {
    let mut told = String::new();
    for step in steps {
        if let Step::Service(arguments) = step {
            service(arguments)?;
            continue;
        }
        let api = Api::open(home).map_err(Error::text)?;
        told = step.run(&api, home).map_err(Error::text)?;
    }
    Ok(told)
}

fn service(arguments: &[&str]) -> Result<(), String> {
    let out = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .arg(SERVICE)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run systemctl: {e}", e = e))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

impl Step {
    fn run(self, api: &Api, home: &Path) -> Result<String, Error> {
        match self {
            Step::Config(edit) => {
                let mut config = api.get("/rest/config")?;
                edit(&mut config);
                api.send(Method::Put, "/rest/config", Some(&config))?;
            }
            Step::Call(path, body) => drop(api.send(Method::Post, &path, body.as_ref())?),
            Step::Delete(path) => drop(api.send(Method::Delete, &path, None)?),
            Step::Ignores {
                folder,
                lines,
                instead,
            } => {
                let path = format!("/rest/db/ignores?folder={}", encode(&folder));
                if instead || list(&api.get(&path)?, "ignore").is_empty() {
                    let body = JsonValue::object([("ignore", lines)]);
                    api.send(Method::Post, &path, Some(&body))?;
                }
            }
            Step::Restore { folder, files } => {
                let path = format!("/rest/folder/versions?folder={}", encode(&folder));
                let answer = api.send(Method::Post, &path, Some(&files))?;
                let failed =
                    JsonValue::parse(&String::from_utf8_lossy(&answer)).unwrap_or_default();
                let failed: Vec<String> = members(&failed)
                    .iter()
                    .map(|(file, why)| format!("{file}: {}", why.as_str().unwrap_or("failed")))
                    .collect();
                if !failed.is_empty() {
                    return Err(Error::Refused(failed.join("\n")));
                }
                return Ok(tr!("The versions are back in the folder."));
            }
            Step::Bundle => {
                let bundle = api.send(Method::Get, "/rest/debug/support", None)?;
                let file = save_bundle(home, &bundle).map_err(Error::Refused)?;
                return Ok(tr!(
                    "Saved as {file}. It has the names of your devices and folders, so look at who you send it to.",
                    file = file.display()
                ));
            }
            Step::Service(_) => {}
        }
        Ok(String::new())
    }
}

fn save_bundle(home: &Path, bundle: &[u8]) -> Result<PathBuf, String> {
    use std::io::{ErrorKind, Write};
    let dir = home.join("Downloads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for i in 1.. {
        let file = dir.join(format!("syncthing-support-{i}.zip"));
        match std::fs::File::create_new(&file) {
            Ok(mut out) => {
                out.write_all(bundle).map_err(|e| e.to_string())?;
                return Ok(file);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(tr!("can't write {file}: {e}", file = file.display(), e = e)),
        }
    }
    unreachable!("one of the names is free")
}

pub(crate) struct SyncthingPage {
    state: Option<State>,
    trouble: Option<Error>,
    reading: Option<Receiver<Result<State, Error>>>,
    read_at: Option<Instant>,
    action: Option<Receiver<Result<String, String>>>,
    /// What the running action does.
    doing: String,
    /// Whether the screen closes when the action worked.
    closes: bool,
    notice: Option<(Tone, String)>,
    screen: Screen,
    /// The folders and devices whose details are shown.
    open: HashSet<String>,
    ignores: Option<Receiver<Result<JsonValue, String>>>,
    info: Option<Receiver<Result<info::Read, String>>>,
    /// When Syncthing was told to start.
    started: Option<Instant>,
}

impl SyncthingPage {
    pub(crate) fn new() -> SyncthingPage {
        SyncthingPage {
            state: None,
            trouble: None,
            reading: None,
            read_at: None,
            action: None,
            doing: String::new(),
            closes: false,
            notice: None,
            screen: Screen::Home,
            open: HashSet::new(),
            ignores: None,
            info: None,
            started: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.state.get_or_insert_with(state::sample);
            return;
        };
        if self.reading.is_none() {
            self.read_at = Some(Instant::now());
            let old = self.state.clone();
            self.reading = Some(work.spawn(move || State::read(&Api::open(&home)?, old)));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(read) = self.reading.poll() {
            match read {
                Ok(state) => {
                    self.state = Some(state);
                    self.trouble = None;
                }
                Err(error) => self.trouble = Some(error),
            }
        }
        if let Some(outcome) = self.action.poll() {
            self.doing.clear();
            match outcome {
                Ok(told) => {
                    self.notice = (!told.is_empty()).then_some((Tone::Success, told));
                    if self.closes {
                        self.screen = Screen::Home;
                    }
                }
                Err(error) => {
                    self.started = None;
                    self.notice = Some((Tone::Danger, error));
                }
            }
            // What is being read may be from before the change.
            self.reading = None;
            self.refresh(work);
        }
        if let Some(answer) = self.ignores.poll()
            && let Screen::Folder(editor) = &mut self.screen
        {
            editor.take_ignores(answer);
        }
        if let Some(read) = self.info.poll()
            && let Screen::Info(info) = &mut self.screen
        {
            info.take(read);
        }
    }

    /// Runs `steps`, saying `doing` meanwhile.
    fn start(&mut self, work: &Work, doing: String, steps: Vec<Step>, closes: bool) {
        if self.action.is_some() {
            return;
        }
        self.notice = None;
        self.closes = closes;
        let Some(home) = work.home.clone() else {
            if let Some(state) = &mut self.state {
                simulate(state, steps);
            }
            if closes {
                self.screen = Screen::Home;
            }
            return;
        };
        self.doing = doing;
        self.action = Some(work.spawn(move || run(&home, steps)));
    }

    fn act(&mut self, work: &Work, go: Go) {
        let state = self.state.clone().unwrap_or_default();
        let defaults = |path: &str| {
            at(&state.config, path)
                .cloned()
                .unwrap_or(JsonValue::Object(Vec::new()))
        };
        let folder =
            |folder, editing| Screen::Folder(Box::new(FolderEditor::new(folder, editing, &state)));
        let device =
            |device, editing| Screen::Device(Box::new(DeviceEditor::new(device, editing, &state)));
        self.screen = match go {
            Go::Run(doing, steps) => {
                let restarts = steps.iter().any(|step| match step {
                    Step::Service(_) => true,
                    Step::Call(path, _) => path.ends_with("/restart"),
                    _ => false,
                });
                self.started = restarts.then(Instant::now);
                let closes = matches!(self.screen, Screen::Ask(_));
                self.start(work, doing, steps, closes);
                return;
            }
            Go::Web(page) => {
                if let Some(home) = work.home.clone() {
                    drop(work.spawn(move || {
                        let page = page.or_else(|| Some(Api::open(&home).ok()?.base));
                        page.map(|page| Command::new("xdg-open").arg(page).status())
                    }));
                }
                return;
            }
            Go::Ask(question) => Screen::Ask(question),
            Go::Info(about) => Screen::Info(Box::new(Info::new(about))),
            Go::Folder(id, tab) => {
                let Some(found) = state.folder(&id) else {
                    return;
                };
                let mut editor = FolderEditor::new(found.clone(), Editing::Existing, &state);
                editor.tab = tab;
                Screen::Folder(Box::new(editor))
            }
            Go::NewFolder => {
                let mut new = defaults("defaults.folder");
                match options::random(10) {
                    Ok(id) => put(&mut new, "id", format!("{}-{}", &id[..5], &id[5..]).into()),
                    Err(error) => self.notice = Some((Tone::Danger, error)),
                }
                folder(new, Editing::New)
            }
            Go::Offered(id, from) => {
                let offer = state
                    .pending_folders
                    .get(&id)
                    .and_then(|f| f.get("offeredBy"));
                let offer = offer
                    .and_then(|by| by.get(&from))
                    .cloned()
                    .unwrap_or_default();
                let (known, editing) = match state.folder(&id) {
                    Some(known) => (known.clone(), Editing::Existing),
                    None => {
                        let mut new = defaults("defaults.folder");
                        put(&mut new, "id", id.into());
                        put(&mut new, "label", text(&offer, "label").into());
                        (new, Editing::New)
                    }
                };
                let mut editor = FolderEditor::new(known, editing, &state);
                if editing == Editing::New && flag(&offer, "receiveEncrypted") {
                    editor.set_type("receiveencrypted");
                }
                editor.offer_to(&from, flag(&offer, "remoteEncrypted"));
                Screen::Folder(Box::new(editor))
            }
            Go::FolderDefaults => folder(defaults("defaults.folder"), Editing::Defaults),
            Go::Device(id) => {
                let Some(found) = state.device(&id) else {
                    return;
                };
                device(found.clone(), Editing::Existing)
            }
            Go::NewDevice(id, name) => {
                let mut new = defaults("defaults.device");
                put(&mut new, "deviceID", id.into());
                put(&mut new, "name", name.into());
                device(new, Editing::New)
            }
            Go::DeviceDefaults => device(defaults("defaults.device"), Editing::Defaults),
            Go::Options(tab) => {
                let mut editor = OptionsEditor::new(&state);
                editor.tab = tab;
                Screen::Options(Box::new(editor))
            }
            Go::Advanced => Screen::Advanced(Box::new(AdvancedEditor::new(&state))),
        };
        self.notice = None;
    }

    /// Reads what the screen shows beyond the state.
    fn load(&mut self, work: &Work, state: &State) {
        match &mut self.screen {
            Screen::Folder(editor)
                if matches!(editor.ignores, Ignores::Wanted) && self.ignores.is_none() =>
            {
                let path = format!("/rest/db/ignores?folder={}", encode(editor.id()));
                match work.home.clone() {
                    None => editor.take_ignores(Ok(JsonValue::Null)),
                    Some(home) => {
                        self.ignores = Some(work.spawn(move || {
                            let api = Api::open(&home).map_err(Error::text)?;
                            api.get(&path).map_err(Error::text)
                        }));
                    }
                }
            }
            // After an action, so that the list shows what it did.
            Screen::Info(info) if info.stale && self.action.is_none() => {
                info.stale = false;
                let query = info.query(state);
                match work.home.clone() {
                    None => info.take(Ok(info::Read::default())),
                    Some(home) => {
                        self.info = Some(work.spawn(move || {
                            let api = Api::open(&home).map_err(Error::text)?;
                            info::read(&api, &query).map_err(Error::text)
                        }));
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.refresh(work);
        }
        cx.request_redraw_after(EVERY);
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
        if let Some(trouble) = self.trouble.clone() {
            return page.child(self.stopped(work, trouble));
        }
        let Some(state) = self.state.clone() else {
            return page.child(muted(&tr!("Reading Syncthing…")));
        };
        self.load(work, &state);
        if matches!(self.screen, Screen::Home) {
            let mut go = None;
            page = page.child(self.home(&state, &mut go));
            if let Some(go) = go {
                self.act(work, go);
                cx.request_redraw();
            }
            return page;
        }
        page.child(self.screen(cx, work, &state))
    }

    fn stopped(&mut self, work: &Work, trouble: Error) -> Element {
        let error = match trouble {
            Error::Refused(said) => {
                return callout(&tr!("Syncthing can't be used"), &said, Tone::Danger);
            }
            Error::Down => {
                tr!(
                    "It keeps your folders the same on all your devices while it runs, and starts with the computer from then on."
                )
            }
        };
        if self.started.is_some_and(|at| at.elapsed() < STARTING) {
            return muted(&tr!("Starting Syncthing…"));
        }
        let start = btn(&tr!("Start Syncthing"), Variant::Primary, Size::Md).id("st-start");
        if start.clicked() {
            let steps = vec![Step::Service(&["enable", "--now"])];
            self.act(work, Go::run("Starting Syncthing…", steps));
        }
        column()
            .gap(16.0)
            .child(callout(
                &tr!("Syncthing isn't running"),
                &error,
                Tone::Neutral,
            ))
            .child(row().child(start))
    }

    /// An editor or list, with the way back.
    fn screen(&mut self, cx: &mut Cx, work: &Work, state: &State) -> Element {
        let mut asked = None;
        let (title, body) = match &mut self.screen {
            Screen::Home => return column(),
            Screen::Folder(editor) => {
                let (body, wants) = editor.render(cx, state, work.simulated());
                asked = wants;
                (editor.title(), body)
            }
            Screen::Device(editor) => {
                let (body, wants) = editor.render(state);
                asked = wants;
                (editor.title(), body)
            }
            Screen::Options(editor) => {
                let (body, wants) = editor.render(state);
                asked = wants;
                (tr!("Syncthing settings"), body)
            }
            Screen::Advanced(editor) => {
                let (body, wants) = editor.render();
                asked = wants;
                (tr!("All settings"), body)
            }
            Screen::Info(info) => {
                let (body, go) = info.render(cx, state);
                asked = go.map(Asked::Go);
                (info.title(state), body)
            }
            Screen::Ask(question) => {
                let yes = btn(&question.yes, Variant::Danger, Size::Md).id("st-yes");
                let no = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("st-no");
                if yes.clicked() {
                    let steps = std::mem::take(&mut question.steps);
                    asked = Some(Asked::Go(Go::run(&question.doing, steps)));
                }
                if no.clicked() {
                    asked = Some(Asked::Close);
                }
                let body = column()
                    .gap(16.0)
                    .child(label(question.about.clone()).line_height(1.4))
                    .child(row().gap(8.0).child(yes).child(no));
                (question.title.clone(), body)
            }
        };
        let back = ui_icon_button("st-back", UiIcon::ArrowLeft, Variant::Ghost, Size::Sm);
        if back.clicked() {
            asked = Some(Asked::Close);
        }
        if let Some(asked) = asked {
            self.answer(work, state, asked);
            cx.request_redraw();
        }
        column()
            .gap(20.0)
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(back)
                    .child(heading(&title, 2)),
            )
            .child(body)
    }

    fn answer(&mut self, work: &Work, state: &State, asked: Asked) {
        let (doing, steps) = match asked {
            Asked::Close => {
                self.screen = Screen::Home;
                self.notice = None;
                return;
            }
            Asked::Go(go) => return self.act(work, go),
            Asked::Save => {
                let steps = match &self.screen {
                    Screen::Folder(editor) => editor.steps(state),
                    Screen::Device(editor) => editor.steps(),
                    Screen::Options(editor) => editor.steps(),
                    Screen::Advanced(editor) => editor.steps(),
                    Screen::Home | Screen::Info(_) | Screen::Ask(_) => return,
                };
                (tr!("Saving…"), steps)
            }
            Asked::Remove => {
                let step = match &self.screen {
                    Screen::Folder(editor) => {
                        let id = editor.id().to_owned();
                        Step::config(move |config| {
                            items_mut(config, "folders").retain(|f| text(f, "id") != id);
                        })
                    }
                    Screen::Device(editor) => {
                        let id = editor.id().to_owned();
                        Step::config(move |config| {
                            items_mut(config, "devices").retain(|d| text(d, "deviceID") != id);
                            for folder in items_mut(config, "folders") {
                                share(folder, &id, false, "");
                            }
                        })
                    }
                    _ => return,
                };
                (tr!("Removing…"), vec![step])
            }
        };
        self.start(work, doing, steps, true);
    }

    fn home(&mut self, state: &State, go: &mut Option<Go>) -> Element {
        let mut page = column().gap(24.0);
        for notice in notices(state, go) {
            page = page.child(notice);
        }
        if state.others().is_empty() || list(&state.config, "folders").is_empty() {
            page = page.child(guide(state, go));
        }
        page.child(self.folders(state, go))
            .child(self.devices(state, go))
            .child(this_device(state, go))
            .child(more(go))
    }

    /// The row that opens and closes the details of `key`.
    fn head(&mut self, key: &str, title: &str, hint: &str, state: Element) -> (Element, bool) {
        let open = self.open.contains(key);
        let glyph = if open {
            UiIcon::ChevronUp
        } else {
            UiIcon::ChevronDown
        };
        let toggle = ui_icon_button(
            &format!("st-details {key}"),
            glyph,
            Variant::Ghost,
            Size::Sm,
        );
        if toggle.clicked() {
            if open {
                self.open.remove(key);
            } else {
                self.open.insert(key.into());
            }
        }
        let control = row().gap(8.0).align_center().child(state).child(toggle);
        (settings_row(title, hint, control), open)
    }

    fn folders(&mut self, state: &State, go: &mut Option<Go>) -> Element {
        let folders = state.sorted_folders();
        let mut rows = Vec::new();
        let mut group = "";
        for folder in &folders {
            let own = text(folder, "id");
            if text(folder, "group") != group {
                group = text(folder, "group");
                rows.push(row().padding_xy(16.0, 8.0).child(overline(group)));
            }
            let (word, tone) = state.folder_status(folder);
            let mut said = word.to_owned();
            if let Some(percent) = state.folder_percent(own) {
                said = format!("{word} {percent:.0}%");
            }
            let key = format!("folder {own}");
            let path = text(folder, "path");
            let (head, open) = self.head(&key, &folder_label(folder), path, badge(&said, tone));
            rows.push(head);
            if open {
                rows.push(folder_details(state, folder, go));
            }
        }
        if rows.is_empty() {
            rows.push(settings_row(
                &tr!("No folders"),
                &tr!("Add the first one to sync."),
                muted(""),
            ));
        }
        let mut bar = row().gap(8.0);
        let mut button = |name: &str, text: &str, shown: bool, what: fn() -> Go| {
            if !shown {
                return;
            }
            let button = btn(text, Variant::Outline, Size::Sm).id(name);
            if button.clicked() {
                *go = Some(what());
            }
            bar = std::mem::take(&mut bar).child(button);
        };
        let paused = |on: bool| folders.iter().any(|folder| flag(folder, "paused") == on);
        button("st-add-folder", &tr!("Add folder"), true, || Go::NewFolder);
        button("st-rescan-all", &tr!("Rescan all"), paused(false), || {
            Go::run("Scanning…", vec![Step::post("/rest/db/scan")])
        });
        button("st-pause-folders", &tr!("Pause all"), paused(false), || {
            Go::edit(&tr!("Pausing…"), |config| {
                pause_all(config, "folders", true)
            })
        });
        button(
            "st-resume-folders",
            &tr!("Resume all"),
            paused(true),
            || {
                Go::edit(&tr!("Resuming…"), |config| {
                    pause_all(config, "folders", false)
                })
            },
        );
        column()
            .gap(12.0)
            .child(settings_section(&tr!("Folders"), "", rows))
            .child(bar)
    }

    fn devices(&mut self, state: &State, go: &mut Option<Go>) -> Element {
        let devices = state.others();
        let mut rows = Vec::new();
        let mut group = "";
        for device in &devices {
            let own = text(device, "deviceID");
            if text(device, "group") != group {
                group = text(device, "group");
                rows.push(row().padding_xy(16.0, 8.0).child(overline(group)));
            }
            let (word, tone) = state.device_status(device);
            let mut said = word.to_owned();
            if word == tr!("Syncing") {
                said = format!("{word} {:.0}%", state.completed(own).percent);
            }
            let hint = if state.connected(own) {
                rate_text(state, own)
            } else {
                match state.last_seen(own) {
                    Some(seen) => tr!("Last seen {now}", now = when(seen, state.now())),
                    None => tr!("Never seen"),
                }
            };
            let key = format!("device {own}");
            let (head, open) = self.head(&key, &device_label(device), &hint, badge(&said, tone));
            rows.push(head);
            if open {
                rows.push(device_details(state, device, go));
            }
        }
        if rows.is_empty() {
            let hint = tr!("Add the computer or phone to sync with.");
            rows.push(settings_row(&tr!("No other devices"), &hint, muted("")));
        }
        let add = btn(&tr!("Add device"), Variant::Outline, Size::Sm).id("st-add-device");
        if add.clicked() {
            *go = Some(Go::NewDevice(String::new(), String::new()));
        }
        let mut bar = row().gap(8.0).child(add);
        for (pause, name, title) in [
            (true, "st-pause-devices", tr!("Pause all")),
            (false, "st-resume-devices", tr!("Resume all")),
        ] {
            if !devices.iter().any(|device| flag(device, "paused") != pause) {
                continue;
            }
            let button = btn(&title, Variant::Outline, Size::Sm).id(name);
            if button.clicked() {
                *go = Some(Go::edit(&tr!("Changing the devices…"), move |config| {
                    pause_all(config, "devices", pause);
                }));
            }
            bar = bar.child(button);
        }
        column()
            .gap(12.0)
            .child(settings_section(&tr!("Other devices"), "", rows))
            .child(bar)
    }

    #[cfg(test)]
    pub(crate) fn config(&self) -> &JsonValue {
        &self.state.as_ref().expect("read").config
    }

    #[cfg(test)]
    pub(crate) fn at_home(&self) -> bool {
        matches!(self.screen, Screen::Home)
    }

    /// The folder and device of the first offer, as the ids of its buttons have them.
    #[cfg(test)]
    pub(crate) fn offer(&self) -> String {
        let state = self.state.as_ref().expect("read");
        let (folder, offer) = &members(&state.pending_folders)[0];
        let by = members(offer.get("offeredBy").expect("devices"));
        format!("{folder} {}", by[0].0)
    }

    /// Types into the open form.
    #[cfg(test)]
    pub(crate) fn fill(&mut self, path: &str, value: &str) {
        match &mut self.screen {
            Screen::Folder(editor) => editor.form.set(path, value.into()),
            Screen::Device(editor) => editor.form.set(path, value.into()),
            _ => panic!("no form is open"),
        }
    }

    /// Opens the screen or tab with that number; false after the last one.
    #[cfg(test)]
    pub(crate) fn open_screen(&mut self, work: &Work, number: usize) -> bool {
        let state = state::sample();
        let folder = || "photo-album".to_owned();
        let device = || text(state.others()[0], "deviceID").to_owned();
        self.open.extend([
            format!("folder {}", folder()),
            format!("device {}", device()),
        ]);
        let mut screens = vec![
            (Go::NewFolder, 5),
            (Go::Folder(folder(), 0), 5),
            (Go::FolderDefaults, 5),
            (Go::NewDevice(String::new(), String::new()), 3),
            (Go::Device(device()), 3),
            (Go::DeviceDefaults, 3),
            (Go::Options(0), 5),
            (Go::Advanced, 1),
        ];
        screens.extend(
            [
                About::Need(folder()),
                About::Failed(folder()),
                About::Changed(folder()),
                About::RemoteNeed(device()),
                About::Versions(folder()),
                About::Recent,
                About::Log,
                About::Report,
                About::Listeners,
                About::Identity(device()),
            ]
            .map(|about| (Go::Info(about), 1)),
        );
        let mut left = number;
        for (go, tabs) in screens {
            if left >= tabs {
                left -= tabs;
                continue;
            }
            self.act(work, go);
            match &mut self.screen {
                Screen::Folder(editor) => editor.tab = left,
                Screen::Device(editor) => editor.tab = left,
                Screen::Options(editor) => editor.tab = left,
                _ => {}
            }
            return true;
        }
        self.screen = Screen::Home;
        false
    }
}

/// What the steps would do, on the sample.
fn simulate(state: &mut State, steps: Vec<Step>) {
    for step in steps {
        if let Step::Config(edit) = step {
            edit(&mut state.config);
        }
    }
    let known = |id: &str| state.device(id).is_some();
    let ignored = strings_of(&state.config, "remoteIgnoredDevices", "deviceID");
    let devices: Vec<(String, JsonValue)> = members(&state.pending_devices)
        .iter()
        .filter(|(id, _)| !known(id) && !ignored.contains(id))
        .cloned()
        .collect();
    let ignored = |folder: &str, device: &str| {
        let folders = state
            .device(device)
            .map(|device| list(device, "ignoredFolders"));
        state::find(folders.unwrap_or_default(), "id", folder).is_some()
    };
    let folders: Vec<(String, JsonValue)> = members(&state.pending_folders)
        .iter()
        .filter(|(id, offer)| {
            let by = offer.get("offeredBy").map(members).unwrap_or_default();
            state.folder(id).is_none() && !by.iter().all(|(device, _)| ignored(id, device))
        })
        .cloned()
        .collect();
    state.pending_devices = JsonValue::Object(devices);
    state.pending_folders = JsonValue::Object(folders);
}

fn strings_of(value: &JsonValue, path: &str, key: &str) -> Vec<String> {
    list(value, path)
        .iter()
        .map(|item| text(item, key).to_owned())
        .collect()
}

fn pause_all(config: &mut JsonValue, what: &str, paused: bool) {
    for item in items_mut(config, what) {
        put(item, "paused", paused.into());
    }
}

/// Changes the one of `what` whose `key` is `id`.
fn change(
    config: &mut JsonValue,
    what: &str,
    key: &str,
    id: &str,
    edit: impl FnOnce(&mut JsonValue),
) {
    if let Some(item) = items_mut(config, what)
        .iter_mut()
        .find(|item| text(item, key) == id)
    {
        edit(item);
    }
}

fn pause(what: &'static str, key: &'static str, id: &str, paused: bool) -> Go {
    let id = id.to_owned();
    Go::edit(
        &if paused {
            tr!("Pausing…")
        } else {
            tr!("Resuming…")
        },
        move |config| {
            change(config, what, key, &id, |item| {
                put(item, "paused", paused.into())
            });
        },
    )
}

fn rate_text(state: &State, device: &str) -> String {
    let (down, up) = state.rates.get(device).copied().unwrap_or_default();
    tr!(
        "{down}/s down, {up}/s up",
        down = bytes(down),
        up = bytes(up)
    )
}

/// A name and value among details.
fn fact(name: &str, value: &str) -> Element {
    row()
        .gap(12.0)
        .child(muted(name).width(140.0).shrink(0.0))
        .child(label(value).text_size(13.0).grow(1.0))
}

/// A fact with a button that shows more of it.
fn fact_more(name: &str, value: &str, button: &str, goes: Go, go: &mut Option<Go>) -> Element {
    let show = btn(&tr!("Show"), Variant::Ghost, Size::Sm).id(button);
    if show.clicked() {
        *go = Some(goes);
    }
    fact(name, value).align_center().child(show.shrink(0.0))
}

fn details(facts: Vec<Element>, buttons: Vec<Element>) -> Element {
    column()
        .padding(16.0)
        .gap(8.0)
        .background(current_theme().palette.field)
        .children(facts)
        .child(row().gap(8.0).children(buttons))
}

fn yes(on: bool) -> String {
    if on { tr!("Yes") } else { tr!("No") }
}

fn folder_details(state: &State, folder: &JsonValue, go: &mut Option<Go>) -> Element {
    let own = text(folder, "id");
    let key = |what: &str| id(what, own);
    let button_id = |what: &str| format!("st-{what} {own}");
    let kind = text(folder, "type");
    let mut facts = vec![fact(&tr!("Folder ID"), own)];
    let empty = JsonValue::Null;
    let model = state.folders.get(own).unwrap_or(&empty);
    let count = |name: &str| number(model, name);
    for error in ["invalid", "error"] {
        if !text(model, error).is_empty() {
            facts.push(fact(&tr!("Error"), text(model, error)));
        }
    }
    let watch_error = text(model, "watchError");
    if !flag(folder, "paused") && !model.is_null() {
        for (name, part) in [
            (tr!("On all devices"), "global"),
            (tr!("On this device"), "local"),
        ] {
            let count = |what: &str| number(model, &format!("{part}{what}"));
            let mut value = tr!(
                "{count} files, {count2} folders, {count3}",
                count = format!("{:.0}", count("Files")),
                count2 = format!("{:.0}", count("Directories")),
                count3 = bytes(count("Bytes"))
            );
            if part == "local" && flag(model, "ignorePatterns") {
                value.push_str(", fewer by ignore patterns");
            }
            facts.push(fact(&name, &value));
        }
        if let Some(scan) = state.scans.get(own).filter(|scan| scan.rate > 0.0) {
            let left = duration((scan.total - scan.current) / scan.rate);
            facts.push(fact(
                &tr!("Scan"),
                &tr!(
                    "{left} left, {rate}/s",
                    left = left,
                    rate = bytes(scan.rate)
                ),
            ));
        }
        if count("needTotalItems") > 0.0 {
            let value = amount(count("needTotalItems"), count("needBytes"));
            let goes = Go::Info(About::Need(own.into()));
            facts.push(fact_more(
                &tr!("Still to get"),
                &value,
                &button_id("need"),
                goes,
                go,
            ));
        }
        if count("errors") > 0.0 {
            let value = format!("{:.0}", count("errors"));
            let goes = Go::Info(About::Failed(own.into()));
            facts.push(fact_more(
                &tr!("Failed items"),
                &value,
                &button_id("failed"),
                goes,
                go,
            ));
        }
        if kind.starts_with("receive") && count("receiveOnlyTotalItems") > 0.0 {
            let value = amount(
                count("receiveOnlyTotalItems"),
                count("receiveOnlyChangedBytes"),
            );
            let goes = Go::Info(About::Changed(own.into()));
            facts.push(fact_more(
                &tr!("Changed here"),
                &value,
                &button_id("changed"),
                goes,
                go,
            ));
        }
    }
    let types = [
        ("sendonly", tr!("Send only")),
        ("receiveonly", tr!("Receive only")),
        ("receiveencrypted", tr!("Receive encrypted")),
    ];
    let found = types.iter().find(|(name, _)| *name == kind);
    facts.push(fact(
        &tr!("Type"),
        found.map_or(&tr!("Send & receive"), |(_, name)| name),
    ));
    let every = number(folder, "rescanIntervalS");
    let scans = if every > 0.0 {
        tr!("Every {every}", every = duration(every))
    } else {
        tr!("Never")
    };
    let watching = match (flag(folder, "fsWatcherEnabled"), watch_error) {
        (false, _) => tr!(", not watched"),
        (true, "") => tr!(", and watched for changes"),
        (true, error) => tr!(", watching failed: {error}", error = error),
    };
    facts.push(fact(&tr!("Scans"), &format!("{scans}{watching}")));
    if flag(folder, "ignorePerms") {
        facts.push(fact(&tr!("Permissions"), &tr!("Ignored")));
    }
    let versioning = text(folder, "versioning.type");
    if !versioning.is_empty() {
        let param = |name: &str| {
            let value = text(folder, &format!("versioning.params.{name}"));
            value.parse::<f64>().unwrap_or(0.0)
        };
        let clean = match param("cleanoutDays") {
            0.0 => tr!("kept forever"),
            days => tr!("kept {days} days", days = format!("{days:.0}")),
        };
        facts.push(fact(
            &tr!("Old versions"),
            &match versioning {
                "trashcan" => tr!("Trash can, {clean}", clean = clean),
                "simple" => tr!(
                    "Simple, {param} per file, {clean}",
                    param = format!("{:.0}", param("keep")),
                    clean = clean
                ),
                "staggered" if param("maxAge") > 0.0 => {
                    tr!("Staggered, kept {param}", param = duration(param("maxAge")))
                }
                "staggered" => tr!("Staggered, kept forever"),
                _ => tr!(
                    "External, {folder}",
                    folder = text(folder, "versioning.params.command")
                ),
            },
        ));
    }
    let shared: Vec<String> = list(folder, "devices")
        .iter()
        .map(|share| text(share, "deviceID"))
        .filter(|device| *device != state.me())
        .map(|device| {
            let mut notes = Vec::new();
            if state.encrypted_for(folder, device) {
                notes.push(tr!("encrypted"));
            }
            notes.extend(
                Some(in_language(state.remote_hint(device, own))).filter(|hint| !hint.is_empty()),
            );
            let name = state.device_name(device);
            if notes.is_empty() {
                name
            } else {
                format!("{name} ({})", notes.join(", "))
            }
        })
        .collect();
    facts.push(fact(
        &tr!("Shared with"),
        &if shared.is_empty() {
            tr!("Nobody yet")
        } else {
            shared.join(", ")
        },
    ));
    if let Some(stats) = state.folder_stats.get(own) {
        let scan = text(stats, "lastScan");
        if !scan.is_empty() && !scan.starts_with("0001") && !scan.starts_with("1970") {
            facts.push(fact(&tr!("Last scan"), &when(scan, state.now())));
        }
        let file = text(stats, "lastFile.filename");
        if !file.is_empty() && !matches!(kind, "sendonly" | "receiveencrypted") {
            let what = if flag(stats, "lastFile.deleted") {
                tr!("Deleted")
            } else {
                tr!("Updated")
            };
            let time = when(text(stats, "lastFile.at"), state.now());
            facts.push(fact(&tr!("Last change"), &format!("{what} {file}, {time}")));
        }
    }

    let mut buttons = Vec::new();
    let mut button = |name: &str, title: &str, goes: Go| {
        let button = btn(title, Variant::Outline, Size::Sm).id(key(name));
        if button.clicked() {
            *go = Some(goes);
        }
        buttons.push(button);
    };
    let paused = flag(folder, "paused");
    button("edit-folder", &tr!("Edit"), Go::Folder(own.into(), 0));
    let title = if paused { tr!("Resume") } else { tr!("Pause") };
    button("pause-folder", &title, pause("folders", "id", own, !paused));
    if !paused {
        let path = format!("/rest/db/scan?folder={}", encode(own));
        button(
            "rescan",
            &tr!("Rescan"),
            Go::run("Scanning…", vec![Step::post(path)]),
        );
    }
    if !versioning.is_empty() && versioning != "external" {
        button(
            "versions",
            &tr!("Versions"),
            Go::Info(About::Versions(own.into())),
        );
    }
    let word = state.folder_status(folder).0;
    let call = |what: &str| {
        vec![Step::post(format!(
            "/rest/db/{what}?folder={}",
            encode(own)
        ))]
    };
    if kind == "sendonly" && word == tr!("Out of sync") {
        button(
            "override",
            &tr!("Override"),
            Go::Ask(Question {
                title: tr!("Override the changes?"),
                about: tr!(
                    "The other devices have changed this folder. Overriding puts the files of this device on all of them, and deletes the ones that aren't here."
                ),
                yes: tr!("Override"),
                doing: tr!("Overriding…"),
                steps: call("override"),
            }),
        );
    }
    if count("receiveOnlyTotalItems") > 0.0 && !paused {
        if kind == "receiveonly" {
            button(
                "revert",
                &tr!("Revert"),
                Go::Ask(Question {
                    title: tr!("Undo the changes made here?"),
                    about: tr!(
                        "The folder becomes what the other devices have. Files that were changed here are replaced, and the ones that were added here are deleted."
                    ),
                    yes: tr!("Undo them"),
                    doing: tr!("Reverting…"),
                    steps: call("revert"),
                }),
            );
        } else if kind == "receiveencrypted" {
            button(
                "revert",
                &tr!("Delete unexpected"),
                Go::Ask(Question {
                    title: tr!("Delete the unexpected files?"),
                    about: tr!(
                        "Files that no other device sent are in this encrypted folder. They are deleted for good."
                    ),
                    yes: tr!("Delete them"),
                    doing: tr!("Deleting…"),
                    steps: call("revert"),
                }),
            );
        }
    }
    details(facts, buttons)
}

fn device_details(state: &State, device: &JsonValue, go: &mut Option<Go>) -> Element {
    let own = text(device, "deviceID");
    let mut facts = vec![fact_more(
        "ID",
        short(own),
        &format!("st-id {own}"),
        Go::Info(About::Identity(own.into())),
        go,
    )];
    let done = state.completed(own);
    if done.items > 0.0 {
        let value = amount(done.items, done.bytes);
        let goes = Go::Info(About::RemoteNeed(own.into()));
        facts.push(fact_more(
            &tr!("Still to send"),
            &value,
            &format!("st-remote {own}"),
            goes,
            go,
        ));
    }
    let limit = |name: &str| match number(device, name) {
        0.0 => String::new(),
        limit => tr!(", at most {rate}/s", rate = bytes(limit * 1024.0)),
    };
    let connection = state.connection(own).filter(|c| flag(c, "connected"));
    if let Some(connection) = connection {
        let (down, up) = state.rates.get(own).copied().unwrap_or_default();
        for (name, rate, total, limited) in [
            (tr!("Download"), down, "inBytesTotal", "maxRecvKbps"),
            (tr!("Upload"), up, "outBytesTotal", "maxSendKbps"),
        ] {
            let total = bytes(number(connection, total));
            let value = tr!(
                "{rate}/s, {total} in all{limited}",
                rate = bytes(rate),
                total = total,
                limited = limit(limited)
            );
            facts.push(fact(&name, &value));
        }
        let how = text(connection, "type");
        let how = match how.split('-').next().unwrap_or(how) {
            "relay" => tr!("Through a relay, which may be slow"),
            "quic" => tr!("Directly with QUIC"),
            _ => tr!("Directly with TCP"),
        };
        let place = if flag(connection, "isLocal") {
            tr!("local network")
        } else {
            tr!("internet")
        };
        let more = list(connection, "secondary").len();
        let several = if more > 0 {
            tr!(", {n} connections", n = more + 1)
        } else {
            String::new()
        };
        facts.push(fact(
            &tr!("Connection"),
            &format!("{how}, {place}{several}"),
        ));
        facts.push(fact(&tr!("Address"), text(connection, "address")));
        facts.push(fact(&tr!("Version"), text(connection, "clientVersion")));
        let port = number(device, "remoteGUIPort");
        if port > 0.0
            && !text(connection, "type").starts_with("relay")
            && let Some((host, _)) = text(connection, "address").rsplit_once(':')
        {
            // The zone of a local address means nothing to a browser.
            let host = match host.split_once('%') {
                Some((host, _)) => format!("{host}]"),
                None => host.to_owned(),
            };
            let page = format!("http://{host}:{port:.0}");
            let goes = Go::Web(Some(page.clone()));
            facts.push(fact_more(
                &tr!("Its web page"),
                &page,
                &format!("st-gui {own}"),
                goes,
                go,
            ));
        }
    } else {
        let mut addresses = strings(device, "addresses");
        let found = state.discovery.get(own);
        addresses.extend(
            found
                .map(|found| strings(found, "addresses"))
                .unwrap_or_default(),
        );
        for address in addresses {
            let dialed = state
                .status
                .get("lastDialStatus")
                .and_then(|all| all.get(&address));
            let error = dialed.map_or("", |dialed| text(dialed, "error"));
            let value = if error.is_empty() || flag(device, "paused") {
                address
            } else {
                format!("{address}: {error}")
            };
            facts.push(fact(&tr!("Address"), &value));
        }
    }
    let networks = strings(device, "allowedNetworks");
    if !networks.is_empty() {
        facts.push(fact(&tr!("Allowed networks"), &networks.join(", ")));
    }
    let compression = match text(device, "compression") {
        "always" => tr!("Everything"),
        "never" => tr!("Nothing"),
        _ => tr!("Only metadata"),
    };
    facts.push(fact(&tr!("Compression"), &compression));
    for (name, key) in [
        (tr!("Introducer"), "introducer"),
        (tr!("Accepts folders"), "autoAcceptFolders"),
        (tr!("Untrusted"), "untrusted"),
    ] {
        if flag(device, key) {
            facts.push(fact(&name, &yes(true)));
        }
    }
    let by = text(device, "introducedBy");
    if !by.is_empty() {
        facts.push(fact(&tr!("Introduced by"), &state.device_name(by)));
    }
    let folders: Vec<String> = state
        .folders_of(own)
        .into_iter()
        .map(|folder| {
            let name = folder_label(folder);
            match state.remote_hint(own, text(folder, "id")) {
                "" if state.encrypted_for(folder, own) => tr!("{name} (encrypted)", name = name),
                "" => name,
                hint => format!("{name} ({})", in_language(hint)),
            }
        })
        .collect();
    facts.push(fact(
        &tr!("Folders"),
        &if folders.is_empty() {
            tr!("None shared yet")
        } else {
            folders.join(", ")
        },
    ));
    let paused = flag(device, "paused");
    let edit = btn(&tr!("Edit"), Variant::Outline, Size::Sm).id(id("edit-device", own));
    if edit.clicked() {
        *go = Some(Go::Device(own.into()));
    }
    let title = if paused { tr!("Resume") } else { tr!("Pause") };
    let toggle = btn(&title, Variant::Outline, Size::Sm).id(id("pause-device", own));
    if toggle.clicked() {
        *go = Some(pause("devices", "deviceID", own, !paused));
    }
    details(facts, vec![edit, toggle])
}

fn this_device(state: &State, go: &mut Option<Go>) -> Element {
    let own = state.me();
    let (down, up) = state.rates.get("").copied().unwrap_or_default();
    let total = |name: &str| bytes(number(&state.connections, &format!("total.{name}")));
    let limit = |name: &str| match number(&state.config, &format!("options.{name}")) {
        0.0 => String::new(),
        limit => tr!(", at most {rate}/s", rate = bytes(limit * 1024.0)),
    };
    let local = |name: &str| -> f64 { state.folders.values().map(|f| number(f, name)).sum() };
    let works = |path: &str| {
        let all = at(&state.status, path).map(members).unwrap_or_default();
        let good = all.iter().filter(|(_, one)| text(one, "error").is_empty());
        (good.count(), all.len())
    };
    let (listens, listeners) = works("connectionServiceStatus");
    let (finds, finders) = works("discoveryStatus");
    let facts = vec![
        fact_more(
            "ID",
            short(own),
            "st-own-id",
            Go::Info(About::Identity(own.into())),
            go,
        ),
        fact(
            &tr!("Download"),
            &tr!(
                "{down}/s, {total} in all{limit}",
                down = bytes(down),
                total = total("inBytesTotal"),
                limit = limit("maxRecvKbps")
            ),
        ),
        fact(
            &tr!("Upload"),
            &tr!(
                "{up}/s, {total} in all{limit}",
                up = bytes(up),
                total = total("outBytesTotal"),
                limit = limit("maxSendKbps")
            ),
        ),
        fact(
            &tr!("All folders"),
            &tr!(
                "{local} files, {local2} folders, {local3}",
                local = format!("{:.0}", local("localFiles")),
                local2 = format!("{:.0}", local("localDirectories")),
                local3 = bytes(local("localBytes"))
            ),
        ),
        fact_more(
            &tr!("Connections"),
            &tr!(
                "{listens} of {listeners} listeners and {finds} of {finders} ways to find devices work",
                listens = listens,
                listeners = listeners,
                finds = finds,
                finders = finders
            ),
            "st-listeners",
            Go::Info(About::Listeners),
            go,
        ),
        fact(
            &tr!("Running for"),
            &duration(number(&state.status, "uptime")),
        ),
        fact(&tr!("Version"), text(&state.version, "version")),
    ];
    let edit = btn(&tr!("Edit"), Variant::Outline, Size::Sm).id("st-edit-own");
    if edit.clicked() {
        *go = Some(Go::Device(own.into()));
    }
    let title = tr!("This device: {own}", own = state.device_name(own));
    settings_section(&title, "", vec![details(facts, vec![edit])])
}

/// Everything else, below the lists.
fn more(go: &mut Option<Go>) -> Element {
    let mut entry = |name: &str, title: &str, hint: &str, button: &str, goes: Go| {
        let open = btn(button, Variant::Outline, Size::Sm).id(name);
        if open.clicked() {
            *go = Some(goes);
        }
        settings_row(title, hint, open)
    };
    let rows = vec![
        entry(
            "st-options",
            &tr!("Settings"),
            &tr!("The name of this device, limits, connections, the web page and what you ignore."),
            &tr!("Open"),
            Go::Options(0),
        ),
        entry(
            "st-all-options",
            &tr!("All settings"),
            &tr!("Every setting Syncthing has, by its own name."),
            &tr!("Open"),
            Go::Advanced,
        ),
        entry(
            "st-recent",
            &tr!("Recent changes"),
            &tr!("The files that changed."),
            &tr!("Open"),
            Go::Info(About::Recent),
        ),
        entry(
            "st-open-log",
            &tr!("Log"),
            &tr!("What Syncthing has done."),
            &tr!("Open"),
            Go::Info(About::Log),
        ),
        entry(
            "st-web",
            &tr!("Web page"),
            &tr!("Syncthing's own interface."),
            &tr!("Open"),
            Go::Web(None),
        ),
        entry(
            "st-bundle",
            &tr!("Support bundle"),
            &tr!("A file for the makers of Syncthing, when you ask them for help."),
            &tr!("Save"),
            Go::run("Making the bundle…", vec![Step::Bundle]),
        ),
        entry(
            "st-restart",
            &tr!("Restart"),
            &tr!("Starts Syncthing again."),
            &tr!("Restart"),
            Go::Ask(Question {
                title: tr!("Restart Syncthing?"),
                about: tr!("Syncing goes on after a few seconds."),
                yes: tr!("Restart"),
                doing: tr!("Restarting…"),
                steps: vec![Step::post("/rest/system/restart")],
            }),
        ),
        entry(
            "st-stop",
            &tr!("Shut down"),
            &tr!("Until the next login, or until you start it here."),
            &tr!("Shut down"),
            Go::Ask(Question {
                title: tr!("Shut Syncthing down?"),
                about: tr!("Your folders are not synced until it runs again."),
                yes: tr!("Shut down"),
                doing: tr!("Shutting down…"),
                steps: vec![Step::post("/rest/system/shutdown")],
            }),
        ),
    ];
    settings_section(&tr!("More"), "", rows)
}

/// The way from nothing to a folder that syncs.
fn guide(state: &State, go: &mut Option<Go>) -> Element {
    let device = !state.others().is_empty();
    let mut button = |name: &str, title: &str, variant: Variant, goes: Go| {
        let button = btn(title, variant, Size::Sm).id(name);
        if button.clicked() {
            *go = Some(goes);
        }
        button
    };
    let page = "https://syncthing.net/downloads/".to_owned();
    let get = button(
        "st-guide-get",
        &tr!("Downloads"),
        Variant::Outline,
        Go::Web(Some(page)),
    );
    let own = Go::Info(About::Identity(state.me().into()));
    let show = button("st-guide-id", &tr!("Show ID"), Variant::Outline, own);
    let variant = if device {
        Variant::Outline
    } else {
        Variant::Primary
    };
    let new = Go::NewDevice(String::new(), String::new());
    let add = button("st-guide-device", &tr!("Add device"), variant, new);
    let variant = if device {
        Variant::Primary
    } else {
        Variant::Outline
    };
    let folder = button(
        "st-guide-folder",
        &tr!("Add folder"),
        variant,
        Go::NewFolder,
    );
    let mut connect = row().gap(8.0).align_center();
    if device {
        connect = connect.child(badge(&tr!("Done"), Tone::Success));
    }
    settings_section(
        &tr!("Set up Syncthing"),
        &tr!("It keeps folders the same on your devices, without a cloud in between."),
        vec![
            settings_row(
                &tr!("1. Get Syncthing on the other device"),
                &tr!("Your other computers, or a phone. On TessOS it is this plugin."),
                get,
            ),
            settings_row(
                &tr!("2. Connect the two"),
                &tr!(
                    "Enter this device's ID there and its ID here. When it asks first, you only have to accept it on this page."
                ),
                connect.child(show).child(add),
            ),
            settings_row(
                &tr!("3. Choose a folder"),
                &tr!("And share it with the other device, which is asked whether it wants it."),
                folder,
            ),
        ],
    )
}

/// What needs an answer, above everything else.
fn notices(state: &State, go: &mut Option<Go>) -> Vec<Element> {
    let mut notices = Vec::new();
    let mut notice = |title: &str, about: &str, tone: Tone, buttons: Vec<(String, &str, Go)>| {
        let mut bar = row().gap(8.0);
        for (i, (name, title, goes)) in buttons.into_iter().enumerate() {
            let variant = if i == 0 {
                Variant::Primary
            } else {
                Variant::Outline
            };
            let button = btn(title, variant, Size::Sm).id(name.as_str());
            if button.clicked() {
                *go = Some(goes);
            }
            bar = bar.child(button);
        }
        notices.push(
            column()
                .gap(10.0)
                .child(callout(title, about, tone))
                .child(bar),
        );
    };
    if state.open_to_all() {
        notice(
            &tr!("Everyone on the network can change Syncthing"),
            &tr!(
                "Its web page can be reached from other computers and has no password, so they can read and change your files."
            ),
            Tone::Danger,
            vec![(
                "st-set-password".into(),
                &tr!("Set a password"),
                Go::Options(1),
            )],
        );
    }
    if state.restart_needed {
        let steps = vec![Step::post("/rest/system/restart")];
        notice(
            &tr!("Restart needed"),
            &tr!("Some of the changes count once Syncthing starts again."),
            Tone::Warning,
            vec![(
                "st-restart-now".into(),
                &tr!("Restart"),
                Go::run("Restarting…", steps),
            )],
        );
    }
    for (device, offer) in members(&state.pending_devices) {
        let name = match text(offer, "name") {
            "" => short(device),
            name => name,
        };
        let about = tr!(
            "{device}, at {offer}, {now}. Accept it only if it is yours or you know whose it is.",
            device = device,
            offer = text(offer, "address"),
            now = when(text(offer, "time"), state.now())
        );
        let mut ignored = offer.clone();
        put(&mut ignored, "deviceID", device.as_str().into());
        put(&mut ignored, "time", state.now().into());
        let dismiss = format!("/rest/cluster/pending/devices?device={}", encode(device));
        notice(
            &tr!("{name} wants to connect", name = name),
            &about,
            Tone::Accent,
            vec![
                (
                    format!("st-accept {device}"),
                    &tr!("Add device"),
                    Go::NewDevice(device.clone(), text(offer, "name").into()),
                ),
                (
                    format!("st-later {device}"),
                    &tr!("Not now"),
                    Go::run("Dismissing…", vec![Step::Delete(dismiss)]),
                ),
                (
                    format!("st-ignore {device}"),
                    &tr!("Always ignore"),
                    Go::edit(&tr!("Ignoring it…"), move |config| {
                        items_mut(config, "remoteIgnoredDevices").push(ignored);
                    }),
                ),
            ],
        );
    }
    for (folder, pending) in members(&state.pending_folders) {
        for (device, offer) in pending.get("offeredBy").map(members).unwrap_or_default() {
            let label = match text(offer, "label") {
                "" => folder.clone(),
                label => label.to_owned(),
            };
            let from = state.device_name(device);
            let known = state.folder(folder);
            // A folder that is here already needs no choices, unless it has to be encrypted.
            let accept = match known {
                Some(known)
                    if text(known, "type") == "receiveencrypted"
                        || !flag(offer, "remoteEncrypted") =>
                {
                    let (folder, device) = (folder.clone(), device.clone());
                    Go::edit(&tr!("Sharing…"), move |config| {
                        change(config, "folders", "id", &folder, |f| {
                            share(f, &device, true, "")
                        });
                    })
                }
                _ => Go::Offered(folder.clone(), device.clone()),
            };
            let ignored = JsonValue::object([
                ("id", folder.as_str().into()),
                ("label", text(offer, "label").into()),
                ("time", state.now().into()),
            ]);
            let by = device.clone();
            let dismiss = format!(
                "/rest/cluster/pending/folders?folder={}&device={}",
                encode(folder),
                encode(device)
            );
            let key = format!("{folder} {device}");
            notice(
                &tr!("{from} wants to share {label}", from = from, label = label),
                &if known.is_some() {
                    tr!("You have this folder. Sharing it with that device syncs the two.")
                } else {
                    tr!("Adding it gets its files here, in a folder you choose.")
                },
                Tone::Accent,
                vec![
                    (
                        format!("st-accept {key}"),
                        &if known.is_some() {
                            tr!("Share")
                        } else {
                            tr!("Add folder")
                        },
                        accept,
                    ),
                    (
                        format!("st-later {key}"),
                        &tr!("Not now"),
                        Go::run("Dismissing…", vec![Step::Delete(dismiss)]),
                    ),
                    (
                        format!("st-ignore {key}"),
                        &tr!("Always ignore"),
                        Go::edit(&tr!("Ignoring it…"), move |config| {
                            change(config, "devices", "deviceID", &by, |device| {
                                items_mut(device, "ignoredFolders").push(ignored);
                            });
                        }),
                    ),
                ],
            );
        }
    }
    if !state.errors.is_empty() {
        let mut said: Vec<String> = state
            .errors
            .iter()
            .map(|error| {
                format!(
                    "{}: {}",
                    when(text(error, "when"), state.now()),
                    text(error, "message")
                )
            })
            .collect();
        for device in list(&state.config, "devices") {
            let own = text(device, "deviceID");
            for line in &mut said {
                *line = line.replace(own, &device_label(device));
            }
        }
        let steps = vec![Step::post("/rest/system/error/clear")];
        notice(
            &tr!("Syncthing has a problem"),
            &said.join("\n"),
            Tone::Danger,
            vec![("st-clear-errors".into(), "OK", Go::run("Clearing…", steps))],
        );
    }
    let unwatched: Vec<String> = list(&state.config, "folders")
        .iter()
        .filter(|folder| flag(folder, "fsWatcherEnabled") && !flag(folder, "paused"))
        .filter_map(|folder| {
            let error = text(state.folders.get(text(folder, "id"))?, "watchError");
            (!error.is_empty()).then(|| format!("{}: {error}", folder_label(folder)))
        })
        .collect();
    if !unwatched.is_empty() {
        notice(
            &tr!("Some folders can't be watched for changes"),
            &format!(
                "{}\nSyncthing tries again every minute.",
                unwatched.join("\n")
            ),
            Tone::Warning,
            Vec::new(),
        );
    }
    let has_login = state.has_login();
    for own in strings(&state.config, "options.unackedNotificationIDs") {
        let seen = |also: Option<bool>| {
            let own = own.clone();
            Go::edit(&tr!("Saving…"), move |config| {
                items_mut(config, "options.unackedNotificationIDs")
                    .retain(|id| id.as_str() != Some(&own));
                if let Some(report) = also {
                    put(config, "options.crashReportingEnabled", report.into());
                }
            })
        };
        let key = |what: &str| format!("st-{what} {own}");
        match own.as_str() {
            "authenticationUserAndPassword" if has_login => {}
            "authenticationUserAndPassword" => notice(
                &tr!("The web page has no password"),
                &tr!(
                    "Other people who use this computer can open it and reach your files through it."
                ),
                Tone::Neutral,
                vec![
                    (key("act"), &tr!("Set a password"), Go::Options(1)),
                    (key("seen"), &tr!("Leave it"), seen(None)),
                ],
            ),
            "crashAutoEnabled" => notice(
                &tr!("Syncthing reports crashes to its makers"),
                &tr!("Without your files or their names."),
                Tone::Neutral,
                vec![
                    (key("seen"), "OK", seen(None)),
                    (key("act"), &tr!("Turn it off"), seen(Some(false))),
                ],
            ),
            "crashAutoDisabled" => notice(
                &tr!("Syncthing can report crashes to its makers"),
                &tr!("It is off, because usage reporting is."),
                Tone::Neutral,
                vec![
                    (key("seen"), "OK", seen(None)),
                    (key("act"), &tr!("Turn it on"), seen(Some(true))),
                ],
            ),
            _ => notice(
                &tr!("Syncthing has a message"),
                &tr!("Its web page shows it."),
                Tone::Neutral,
                vec![
                    (key("act"), &tr!("Open the web page"), Go::Web(None)),
                    (key("seen"), "OK", seen(None)),
                ],
            ),
        }
    }
    // Asked once syncing is set up, and again when more is reported.
    let latest = number(&state.status, "urVersionMax");
    let accepted = number(&state.config, "options.urAccepted");
    let undecided = accepted == 0.0 && !state.others().is_empty();
    let grown =
        accepted > 0.0 && accepted < latest && number(&state.config, "options.urSeen") < latest;
    if undecided || grown {
        let answer = |on: bool| {
            Go::edit(&tr!("Saving…"), move |config| {
                if on {
                    put(config, "options.urAccepted", latest.into());
                } else if number(config, "options.urAccepted") == 0.0 {
                    put(config, "options.urAccepted", JsonValue::Number(-1.0));
                }
                put(config, "options.urSeen", latest.into());
            })
        };
        notice(
            &tr!("Tell the makers of Syncthing how you use it?"),
            &tr!("Once a day, without names. It shows them which systems and features matter."),
            Tone::Neutral,
            vec![
                ("st-usage-no".into(), &tr!("No"), answer(false)),
                ("st-usage-yes".into(), &tr!("Yes"), answer(true)),
                (
                    "st-usage-show".into(),
                    &tr!("Show the report"),
                    Go::Info(About::Report),
                ),
            ],
        );
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_changes_only_the_one_that_was_meant() {
        let mut state = state::sample();
        let Go::Run(_, steps) = pause("folders", "id", "photo-album", true) else {
            panic!("a change");
        };
        simulate(&mut state, steps);
        assert!(flag(state.folder("photo-album").expect("folder"), "paused"));
        assert!(!flag(
            state.folder("abcde-fghij").expect("folder"),
            "paused"
        ));
        pause_all(&mut state.config, "folders", false);
        assert!(!flag(
            state.folder("photo-album").expect("folder"),
            "paused"
        ));
    }

    #[test]
    fn support_bundles_never_replace_each_other() {
        let home = std::env::temp_dir().join(format!("tess-settings-st-{}", std::process::id()));
        let first = save_bundle(&home, b"one").expect("saved");
        let second = save_bundle(&home, b"two").expect("saved");
        assert_ne!(first, second);
        assert_eq!(std::fs::read(first).expect("there"), b"one");
        std::fs::remove_dir_all(home).expect("remove scratch");
    }
}
