//! The window: the list of apps, the question about a file that was opened, and the page of an app.
//! Everything that takes time runs on a thread. Without a library the apps are samples.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{
    Cx, Element, ElementId, Image, TextField, View, column, image, label, row, scroll_y, spacer,
};
use g1::uic::{
    Tone, UiIcon, badge, btn_ghost, btn_outline, btn_primary, callout, card, empty_state, heading,
    muted, ornate, select, settings_row, settings_section, switch_toggle, text_field, tr, ui_icon,
};
use tess_files::picker::{Filter, Pick, Request, pick_file};
use tess_ui::{Appearance, section_header};

use crate::apps::{App, Library};
use crate::find::{self, Found};
use crate::run::{self, NEWEST, PARTS};
use crate::{icon, work};

/// How often the list is read again, because apps end by themselves.
const REFRESH: Duration = Duration::from_secs(2);
const LOG_LINES: usize = 30;

#[derive(Debug, Clone)]
struct Entry {
    app: App,
    running: bool,
}

/// What a look at the library brings.
struct Seen {
    entries: Vec<Entry>,
    icons: HashMap<String, Image>,
    protons: Vec<String>,
    /// What the app on its page could start, and the end of its log.
    found: Vec<Found>,
    log: String,
    downloading: bool,
}

enum Page {
    List,
    /// A file that was opened.
    Open(PathBuf),
    App(Box<AppPage>),
}

struct AppPage {
    id: String,
    name: TextField,
    removing: bool,
    log: bool,
    choosing: bool,
    proton_open: bool,
    /// Whether the owner went back to the list.
    left: bool,
}

#[derive(Clone, Copy)]
enum Picking {
    Program,
    Folder,
    /// Another program for the app on its page.
    Other,
}

/// Something that takes a while, and the app it is for.
struct Job {
    id: String,
    text: String,
    done: Receiver<Result<(), String>>,
}

type Picked = (Picking, Result<Option<PathBuf>, String>);

pub(crate) struct Windows {
    library: Option<Library>,
    look: Appearance,
    entries: Vec<Entry>,
    icons: HashMap<String, Image>,
    protons: Vec<String>,
    found: Vec<Found>,
    log: String,
    downloading: bool,
    page: Page,
    job: Option<Job>,
    picking: Option<Receiver<Picked>>,
    seeing: Option<Receiver<Seen>>,
    seen: Option<Instant>,
    /// The apps that ended with an error, from the threads that ran them.
    ended: Receiver<(String, String)>,
    ends: Sender<(String, String)>,
    error: String,
}

fn sample(id: &str, name: &str, game: bool) -> App {
    App {
        id: id.into(),
        name: name.into(),
        exe: Some(format!("/home/alex/Games/{id}/{id}.exe").into()),
        proton: "GE-Proton10-25".into(),
        game,
        listed: true,
        ..App::default()
    }
}

fn button_id(action: &str, of: &str) -> ElementId {
    ElementId::new(&format!("{action} {of}"))
}

/// A switch in a row of settings. `true` once it was switched.
fn switch(id: &str, title: &str, hint: &str, on: &mut bool) -> (Element, bool) {
    let before = *on;
    let control = row()
        .id(button_id("switch", id))
        .child(switch_toggle("", on));
    (settings_row(title, hint, control), before != *on)
}

fn part_label(name: &str) -> String {
    match name {
        "Direct3D compiler" => tr!("Direct3D compiler"),
        "Microsoft fonts" => tr!("Microsoft fonts"),
        other => other.to_owned(),
    }
}

fn see(library: &Library, page: Option<&str>, mut icons: HashMap<String, Image>) -> Seen {
    let mut entries = Vec::new();
    for app in library.apps() {
        if !icons.contains_key(&app.id)
            && let Some(image) = icon::load(&library.icon(&app))
        {
            icons.insert(app.id.clone(), image);
        }
        entries.push(Entry {
            running: run::is_running(&library.prefix(&app)),
            app,
        });
    }
    let shown = page.and_then(|id| library.find(id));
    let log = shown
        .as_ref()
        .map_or_else(String::new, |app| run::log_end(library, app, LOG_LINES));
    Seen {
        entries,
        icons,
        protons: run::protons(library)
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
        found: shown.map_or_else(Vec::new, |app| {
            find::candidates(&library.prefix(&app), app.folder.as_deref())
        }),
        downloading: run::is_downloading(&log),
        log,
    }
}

impl Windows {
    pub(crate) fn new(library: Option<Library>, look: Appearance) -> Windows {
        let mut entries = Vec::new();
        let mut protons = Vec::new();
        if library.is_none() {
            entries = vec![
                Entry {
                    app: sample("hollow_star", "Hollow Star", true),
                    running: true,
                },
                Entry {
                    app: sample("paint_studio", "Paint Studio", false),
                    running: false,
                },
            ];
            protons = vec!["GE-Proton10-25".into(), "GE-Proton9-27".into()];
        }
        let (ends, ended) = mpsc::channel();
        Windows {
            library,
            look,
            entries,
            icons: HashMap::new(),
            protons,
            found: Vec::new(),
            log: String::new(),
            downloading: false,
            page: Page::List,
            job: None,
            picking: None,
            seeing: None,
            seen: None,
            ended,
            ends,
            error: String::new(),
        }
    }

    /// Asks what to do with `file`.
    pub(crate) fn open(&mut self, file: PathBuf) {
        self.error.clear();
        self.page = Page::Open(file);
    }

    /// Shows the page of an app that didn't start.
    pub(crate) fn show_failed(&mut self, id: String, error: String) {
        self.show(&id);
        self.error = error;
    }

    fn show(&mut self, id: &str) {
        let name = self
            .app(id)
            .or_else(|| self.library.as_ref()?.find(id))
            .map_or_else(String::new, |app| app.name);
        let mut field = TextField::default();
        field.set_text(name);
        self.page = Page::App(Box::new(AppPage {
            id: id.into(),
            name: field,
            removing: false,
            log: false,
            choosing: false,
            proton_open: false,
            left: false,
        }));
        self.found.clear();
        self.log.clear();
        self.error.clear();
        self.seen = None;
    }

    fn app(&self, id: &str) -> Option<App> {
        let mut entries = self.entries.iter();
        entries
            .find(|entry| entry.app.id == id)
            .map(|entry| entry.app.clone())
    }

    fn shown(&self) -> Option<&str> {
        match &self.page {
            Page::App(page) => Some(&page.id),
            _ => None,
        }
    }

    /// Keeps a changed app, in the list and on disk.
    fn keep(&mut self, app: App) {
        if let Some(library) = &self.library
            && let Err(error) = library.save(&app)
        {
            self.error = error;
            return;
        }
        match self.entries.iter_mut().find(|e| e.app.id == app.id) {
            Some(entry) => entry.app = app,
            None => self.entries.push(Entry {
                app,
                running: false,
            }),
        }
    }

    /// Adds a new app and shows its page.
    fn add(&mut self, app: App) -> Option<App> {
        let added = match &self.library {
            Some(library) => library.add(app),
            None => Ok(App {
                id: format!("sample_{}", self.entries.len()),
                ..app
            }),
        };
        match added {
            Ok(app) => {
                self.keep(app.clone());
                self.show(&app.id);
                Some(app)
            }
            Err(error) => {
                self.error = error;
                None
            }
        }
    }

    fn start(
        &mut self,
        id: &str,
        text: String,
        task: impl FnOnce(&Library) -> Result<(), String> + Send + 'static,
    ) {
        let Some(library) = self.library.clone() else {
            return;
        };
        let (send, done) = mpsc::channel();
        self.error.clear();
        self.job = Some(Job {
            id: id.into(),
            text,
            done,
        });
        std::thread::spawn(move || drop(send.send(task(&library))));
    }

    fn play(&mut self, app: App) {
        self.error.clear();
        if let Some(entry) = self.entries.iter_mut().find(|e| e.app.id == app.id) {
            entry.running = true;
        }
        // The next look comes after the program had time to start.
        self.seen = Some(Instant::now());
        self.seeing = None;
        if let Some(library) = self.library.clone() {
            let ends = self.ends.clone();
            std::thread::spawn(move || {
                if let Err(error) = work::play(&library, &app) {
                    drop(ends.send((app.id, error)));
                }
            });
        }
    }

    fn stop(&mut self, app: &App) {
        if self.library.is_none() {
            for entry in self.entries.iter_mut().filter(|e| e.app.id == app.id) {
                entry.running = false;
            }
        }
        let of = app.clone();
        self.start(
            &app.id,
            tr!("Stopping {name}…", name = app.name),
            move |library| work::stop(library, &of),
        );
    }

    fn pick(&mut self, what: Picking, folder: PathBuf) {
        if self.library.is_none() || self.picking.is_some() {
            return;
        }
        let mut request = Request {
            title: tr!("Choose a Windows program"),
            accept: tr!("Choose"),
            folder: folder.to_string_lossy().into_owned(),
            filters: vec![Filter {
                name: tr!("Windows programs"),
                globs: vec!["*.exe".into(), "*.msi".into()],
                mimes: Vec::new(),
            }],
            ..Request::default()
        };
        match what {
            Picking::Program => {}
            Picking::Folder => {
                request.pick = Pick::Folder;
                request.title = tr!("Choose the folder of the game");
                request.filters.clear();
            }
            Picking::Other => request.filters[0].globs.truncate(1),
        }
        let (send, picked) = mpsc::channel();
        self.picking = Some(picked);
        std::thread::spawn(move || drop(send.send((what, pick_file(&request)))));
    }

    fn picked(&mut self, what: Picking, path: PathBuf) {
        match what {
            Picking::Program => self.open(path),
            Picking::Folder => self.add_folder(path),
            Picking::Other => {
                let found = Found {
                    name: find::name_of(&path),
                    exe: path,
                    arguments: String::new(),
                };
                if let Some(app) = self.shown().and_then(|id| self.app(id)) {
                    self.choose(app, found);
                }
            }
        }
    }

    fn add_folder(&mut self, folder: PathBuf) {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let app = App {
            name: name.into_owned(),
            folder: Some(folder.clone()),
            game: true,
            listed: true,
            ..App::default()
        };
        // The largest of the nearest programs is nearly always the game, and its page offers the
        // others.
        let Some(found) = find::candidates(Path::new("/"), Some(&folder))
            .into_iter()
            .next()
        else {
            self.error = tr!(
                "There is no Windows program in {folder}.",
                folder = folder.display()
            );
            return;
        };
        if let Some(app) = self.add(app) {
            self.choose(app, found);
        }
    }

    fn choose(&mut self, mut app: App, found: Found) {
        if let Page::App(page) = &mut self.page {
            page.choosing = false;
        }
        self.icons.remove(&app.id);
        let id = app.id.clone();
        self.start(&id, tr!("Setting it up…"), move |library| {
            work::choose(library, &mut app, &found)
        });
    }

    fn poll(&mut self, cx: &mut Cx) {
        while let Ok((id, error)) = self.ended.try_recv() {
            self.show_failed(id, error);
            cx.request_redraw();
        }
        if let Some(job) = &self.job {
            match job.done.try_recv() {
                Err(TryRecvError::Empty) => {}
                done => {
                    let id = job.id.clone();
                    self.job = None;
                    // An installed app has the name its shortcut gave it.
                    if self.shown() == Some(&id) {
                        if self.library.as_ref().is_some_and(|l| l.find(&id).is_none()) {
                            self.page = Page::List;
                        } else {
                            let known = self.library.as_ref().and_then(|l| l.find(&id));
                            if let Some(app) = known {
                                self.keep(app);
                            }
                            self.show(&id);
                        }
                    }
                    if let Err(error) =
                        done.unwrap_or_else(|_| Err(tr!("It stopped unexpectedly.")))
                    {
                        self.error = error;
                    }
                    self.seeing = None;
                    self.seen = None;
                    cx.request_redraw();
                }
            }
        }
        let picked = self.picking.as_ref().map(Receiver::try_recv);
        match picked {
            Some(Ok((what, answer))) => {
                self.picking = None;
                match answer {
                    Ok(Some(path)) => self.picked(what, path),
                    Ok(None) => {}
                    Err(error) => self.error = error,
                }
                cx.request_redraw();
            }
            Some(Err(TryRecvError::Disconnected)) => self.picking = None,
            _ => {}
        }
        self.look_again(cx);
    }

    fn look_again(&mut self, cx: &mut Cx) {
        let Some(library) = &self.library else {
            return;
        };
        match self.seeing.as_ref().map(Receiver::try_recv) {
            Some(Ok(seen)) => {
                self.entries = seen.entries;
                self.icons = seen.icons;
                self.protons = seen.protons;
                self.found = seen.found;
                self.log = seen.log;
                self.downloading = seen.downloading;
                self.seeing = None;
                self.seen = Some(Instant::now());
                cx.request_redraw();
            }
            Some(Err(TryRecvError::Disconnected)) => self.seeing = None,
            Some(Err(TryRecvError::Empty)) => {}
            None if self.seen.is_none_or(|at| at.elapsed() >= REFRESH) => {
                self.look = Appearance::load();
                let (send, seeing) = mpsc::channel();
                let (library, icons) = (library.clone(), self.icons.clone());
                let page = self.shown().map(str::to_owned);
                self.seeing = Some(seeing);
                std::thread::spawn(move || {
                    drop(send.send(see(&library, page.as_deref(), icons)));
                });
            }
            None => {}
        }
        let waiting = self.seeing.is_some() || self.job.is_some() || self.picking.is_some();
        cx.request_redraw_after(if waiting {
            Duration::from_millis(100)
        } else {
            REFRESH
        });
    }

    fn icon(&self, app: &App, size: f32) -> Element {
        match self.icons.get(&app.id) {
            Some(picture) => image(picture).size(size, size).shrink(0.0),
            None if app.game => ui_icon(UiIcon::Gamepad2, size),
            None => ui_icon(UiIcon::AppWindow, size),
        }
    }

    /// Play or Stop, whichever fits.
    fn main_button(&mut self, app: &App, running: bool) -> Element {
        let busy = self.job.as_ref().is_some_and(|job| job.id == app.id);
        if running {
            let stop = btn_outline(&tr!("Stop"))
                .id(button_id("Stop", &app.id))
                .disabled(self.job.is_some());
            if stop.clicked() {
                self.stop(app);
            }
            return stop;
        }
        let play_label = if app.game { tr!("Play") } else { tr!("Open") };
        let play = btn_primary(&play_label)
            .id(button_id("Play", &app.id))
            .disabled(busy || app.exe.is_none());
        if play.clicked() {
            self.play(app.clone());
        }
        play
    }

    fn list(&mut self) -> Element {
        let open = btn_primary(&tr!("Open a program"));
        let folder = btn_outline(&tr!("Add a game folder"));
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        if open.clicked() {
            if self.library.is_none() {
                self.open("/home/alex/Downloads/Tool-Setup.exe".into());
            }
            self.pick(Picking::Program, home.join("Downloads"));
        } else if folder.clicked() {
            self.pick(Picking::Folder, home);
        }
        let mut body = column().padding(20.0).gap(12.0).child(
            row()
                .gap(10.0)
                .align_center()
                .child(heading(&tr!("Windows apps"), 1))
                .child(spacer())
                .child(folder)
                .child(open),
        );
        body = body.children(self.problem());
        for entry in self.entries.clone() {
            let app = &entry.app;
            let more = btn_ghost(&tr!("Settings")).id(button_id("Settings", &app.id));
            if more.clicked() {
                self.show(&app.id);
            }
            let mut line = row()
                .gap(12.0)
                .align_center()
                .child(self.icon(app, 32.0))
                .child(heading(&app.name, 3));
            if entry.running {
                line = line.child(badge(&tr!("Running"), Tone::Success));
            } else if app.exe.is_none() {
                line = line.child(badge(&tr!("Not finished"), Tone::Warning));
            }
            let main = self.main_button(app, entry.running);
            body = body.child(
                card()
                    .full_width()
                    .shrink(0.0)
                    .child(line.child(spacer()).child(more).child(main)),
            );
        }
        if self.entries.is_empty() {
            body = body.child(if self.library.is_some() && self.seen.is_none() {
                label(tr!("Looking for apps…"))
            } else {
                empty_state(
                    &tr!("No Windows apps"),
                    &tr!(
                        "Open an .exe or .msi file here or in Files. The games you have on Steam \
                         are in Steam."
                    ),
                    None,
                )
            });
        }
        body
    }

    fn problem(&self) -> Option<Element> {
        (!self.error.is_empty())
            .then(|| callout(&tr!("That didn't work"), &self.error, Tone::Danger))
    }

    fn opened(&mut self, file: &Path) -> Element {
        let installer = find::is_installer(file);
        let msi = file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("msi"));
        let install_text = tr!("Install");
        let run_text = tr!("Just run it");
        let (install, just_run) = if installer {
            (btn_primary(&install_text), btn_outline(&run_text))
        } else {
            (btn_outline(&install_text), btn_primary(&run_text))
        };
        let busy = self.job.is_some();
        let (install, just_run) = (install.disabled(busy), just_run.disabled(busy));
        let cancel = btn_ghost(&tr!("Cancel"));
        if cancel.clicked() {
            self.error.clear();
            self.page = Page::List;
        } else if install.clicked() {
            let app = App {
                name: find::name_of(file),
                listed: true,
                ..App::default()
            };
            if let Some(app) = self.add(app) {
                let file = file.to_owned();
                let text = tr!("Follow the installer in its own window.");
                self.start(&app.id.clone(), text, move |library| {
                    work::install(library, app, file)
                });
            }
        } else if just_run.clicked()
            && let Some(app) = self.add(work::portable(file))
        {
            if let Some(library) = self.library.clone() {
                let of = app.clone();
                std::thread::spawn(move || {
                    if let Some(exe) = &of.exe {
                        icon::extract(exe, &library.icon(&of));
                    }
                });
            }
            self.play(app);
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let hint = if installer {
            tr!("It looks like an installer. TessOS shows the installed app among your other apps.")
        } else {
            tr!("It looks like a program that runs as it is. Choose Install if it is an installer.")
        };
        let mut buttons = row().gap(8.0).child(install);
        if !msi {
            buttons = buttons.child(just_run);
        }
        column()
            .padding(20.0)
            .gap(12.0)
            .child(heading(&tr!("Open a Windows program"), 1))
            .children(self.problem())
            .child(
                card()
                    .full_width()
                    .shrink(0.0)
                    .gap(12.0)
                    .child(section_header(&name, &hint))
                    .child(callout(
                        &tr!("Only open what you trust"),
                        &tr!(
                            "A Windows program can read and change your files, like any other \
                             program."
                        ),
                        Tone::Warning,
                    ))
                    .child(buttons.child(cancel)),
            )
    }

    fn app_page(&mut self, page: &mut AppPage) -> Element {
        let back = btn_ghost(&tr!("All apps"));
        page.left = back.clicked();
        let top = row().child(back);
        let Some(entry) = self.entries.iter().find(|e| e.app.id == page.id).cloned() else {
            return column()
                .padding(20.0)
                .gap(12.0)
                .child(top)
                .children(self.problem())
                .child(label(tr!("Looking for the app…")));
        };
        let app = entry.app;
        let busy = self.job.is_some();
        let idle = !busy && !entry.running;
        let mut line = row()
            .gap(12.0)
            .align_center()
            .child(self.icon(&app, 48.0))
            .child(heading(&app.name, 1));
        if entry.running {
            line = line.child(badge(&tr!("Running"), Tone::Success));
        }
        let main = self.main_button(&app, entry.running);
        let mut body = column()
            .padding(20.0)
            .gap(12.0)
            .child(top)
            .child(line.child(spacer()).child(main))
            .children(self.problem());
        let starting = entry.running || busy;
        if starting && self.downloading {
            body = body.child(callout(
                &tr!("Getting Proton ready"),
                &tr!(
                    "It is downloaded once, about 1 GB, and shared by your apps. This takes a \
                     few minutes."
                ),
                Tone::Accent,
            ));
        } else if let Some(job) = self.job.as_ref().filter(|job| job.id == app.id) {
            body = body.child(callout(&tr!("Working on it"), &job.text, Tone::Accent));
        }
        if !busy && (app.exe.is_none() || page.choosing) {
            body = body.child(self.chooser(&app));
        }
        body = body
            .child(self.settings(page, &app, idle))
            .child(self.repair(page, &app, idle));
        if page.log && !self.log.is_empty() {
            body = body.child(card().full_width().shrink(0.0).child(muted(&self.log)));
        }
        if page.removing {
            body = body.child(self.confirm_remove(page, &app));
        }
        body
    }

    /// The programs an app could start.
    fn chooser(&mut self, app: &App) -> Element {
        let mut list = card()
            .full_width()
            .shrink(0.0)
            .gap(8.0)
            .child(section_header(
                &tr!("Which one is the program?"),
                &tr!("The icon and Play start the one you choose."),
            ));
        for found in self.found.clone() {
            let shown = found.exe.file_name().unwrap_or_default().to_string_lossy();
            let use_it =
                btn_outline(&tr!("Use this")).id(button_id("Use", &found.exe.to_string_lossy()));
            if use_it.clicked() {
                self.choose(app.clone(), found.clone());
            }
            list = list.child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(label(&found.name))
                    .child(muted(&shown))
                    .child(spacer())
                    .child(use_it),
            );
        }
        let other = btn_outline(&tr!("Choose another file"));
        if other.clicked()
            && let Some(library) = &self.library
        {
            let start = app
                .folder
                .clone()
                .unwrap_or_else(|| library.prefix(app).join("drive_c"));
            self.pick(Picking::Other, start);
        }
        list.child(row().child(other))
    }

    fn settings(&mut self, page: &mut AppPage, app: &App, idle: bool) -> Element {
        let mut new = app.clone();
        let rename = btn_outline(&tr!("Rename")).disabled(page.name.text.trim().is_empty());
        if rename.clicked() {
            page.name.text.trim().clone_into(&mut new.name);
        }
        let name = row()
            .gap(8.0)
            .align_center()
            .child(text_field(&mut page.name).width(220.0))
            .child(rename);
        let (listed, _) = switch(
            "Show among my apps",
            &tr!("Show among my apps"),
            &tr!("In Spotlight and the start menu."),
            &mut new.listed,
        );
        let (game, _) = switch(
            "This is a game",
            &tr!("This is a game"),
            &tr!("Gives it the whole computer: the AI leaves the graphics card while it runs."),
            &mut new.game,
        );
        let (overlay, _) = switch(
            "Show frames per second",
            &tr!("Show frames per second"),
            &tr!("Draws MangoHud over it, from the next start on."),
            &mut new.overlay,
        );
        let change = btn_outline(&tr!("Change")).disabled(!idle);
        if change.clicked() {
            page.choosing = !page.choosing;
        }
        let program = app.exe.as_ref().map_or_else(String::new, |exe| {
            exe.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        if new != *app {
            self.keep(new);
        }
        settings_section(
            &tr!("Settings"),
            "",
            vec![
                settings_row(&tr!("Name"), "", name),
                listed,
                game,
                overlay,
                settings_row(&tr!("Program"), &program, change),
            ],
        )
    }

    fn repair(&mut self, page: &mut AppPage, app: &App, idle: bool) -> Element {
        let mut names = self.protons.clone();
        if !app.proton.is_empty() && !names.contains(&app.proton) {
            names.push(app.proton.clone());
        }
        let known = names.len();
        names.extend(NEWEST.map(|family| tr!("Download the newest {family}", family = family)));
        let options: Vec<&str> = names.iter().map(String::as_str).collect();
        let current = names.iter().position(|name| *name == app.proton);
        let mut chosen = current.unwrap_or(0);
        let control = select("proton", &options, &mut chosen, &mut page.proton_open);
        if control.changed() && idle && Some(chosen) != current {
            if chosen < known {
                self.keep(App {
                    proton: names[chosen].clone(),
                    ..app.clone()
                });
            } else {
                let (of, family) = (app.clone(), NEWEST[chosen - known]);
                self.start(
                    &app.id,
                    tr!("Downloading {family}…", family = family),
                    move |library| work::update(library, of, family),
                );
            }
        }
        let mut parts = column().gap(6.0);
        for pair in PARTS.chunks(3) {
            let mut line = row().gap(6.0);
            for (name, verb) in pair {
                let part_name = part_label(name);
                let install = btn_outline(&part_name)
                    .id(button_id("part", verb))
                    .disabled(!idle);
                if install.clicked() {
                    let of = app.clone();
                    self.start(
                        &app.id,
                        tr!("Installing {name}…", name = part_name),
                        move |library| work::part(library, &of, verb),
                    );
                }
                line = line.child(install);
            }
            parts = parts.child(line);
        }
        let log_label = if page.log {
            tr!("Hide log")
        } else {
            tr!("Show log")
        };
        let log = btn_outline(&log_label)
            .id(ElementId::new("log"))
            .disabled(self.log.is_empty());
        if log.clicked() {
            page.log = !page.log;
        }
        let files = btn_outline(&tr!("Open its files"));
        if files.clicked()
            && let Some(library) = &self.library
        {
            let dir = app.folder.clone().unwrap_or_else(|| {
                let exe = app.exe.as_deref().and_then(Path::parent);
                exe.map_or_else(|| library.dir(app), Path::to_owned)
            });
            if let Err(error) = show_files(&dir) {
                self.error = error;
            }
        }
        let remove = btn_outline(&tr!("Remove")).disabled(self.job.is_some());
        if remove.clicked() {
            page.removing = true;
        }
        settings_section(
            &tr!("If it doesn't work"),
            "",
            vec![
                settings_row(
                    &tr!("Proton version"),
                    &tr!("What runs it. Another version often helps."),
                    control,
                ),
                settings_row(
                    &tr!("Parts of Windows"),
                    &tr!("Some programs miss one and don't bring it."),
                    parts,
                ),
                settings_row(
                    &tr!("Files"),
                    "",
                    row().gap(8.0).child(log).child(files).child(remove),
                ),
            ],
        )
    }

    fn confirm_remove(&mut self, page: &mut AppPage, app: &App) -> Element {
        let keep = btn_outline(&tr!("Keep it"));
        let delete = btn_primary(&tr!("Remove the app and its Windows"));
        if keep.clicked() {
            page.removing = false;
        } else if delete.clicked() {
            page.removing = false;
            if self.library.is_none() {
                self.entries.retain(|entry| entry.app.id != app.id);
            }
            let of = app.clone();
            self.start(
                &app.id,
                tr!("Removing {name}…", name = app.name),
                move |library| work::remove(library, &of),
            );
        }
        let text = if app.folder.is_some() {
            tr!(
                "Its settings and what it saved in its Windows are lost. The folder of the game \
                 stays."
            )
        } else {
            tr!("Its settings and everything it saved in its Windows are lost, saved games too.")
        };
        card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(
                &tr!("Remove {name}?", name = app.name),
                &text,
            ))
            .child(row().gap(8.0).child(keep).child(delete))
    }

    /// What a click can change, to draw another frame after it.
    fn state(&self) -> impl PartialEq + use<> {
        let page = match &self.page {
            Page::List => (0, String::new(), [false; 3]),
            Page::Open(file) => (1, file.to_string_lossy().into_owned(), [false; 3]),
            Page::App(page) => (2, page.id.clone(), [page.removing, page.log, page.choosing]),
        };
        let entries: Vec<(App, bool)> = self
            .entries
            .iter()
            .map(|entry| (entry.app.clone(), entry.running))
            .collect();
        (page, entries, self.job.is_some(), self.error.clone())
    }

    fn draw(&mut self) -> Element {
        let body = match std::mem::replace(&mut self.page, Page::List) {
            Page::List => self.list(),
            Page::Open(file) => {
                // What the buttons do may leave the page, so it is put back first.
                self.page = Page::Open(file.clone());
                self.opened(&file)
            }
            Page::App(mut page) => {
                let id = page.id.clone();
                let body = self.app_page(&mut page);
                if page.left {
                    self.error.clear();
                } else if matches!(self.page, Page::List) {
                    self.page = Page::App(page);
                }
                let gone = self.library.is_none() && self.app(&id).is_none();
                if gone {
                    self.page = Page::List;
                }
                body
            }
        };
        scroll_y("windows-apps").full_size().child(body)
    }
}

fn show_files(dir: &Path) -> Result<(), String> {
    let mut window = Command::new("tess-files")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| tr!("can't open the files: {error}", error = e))?;
    std::thread::spawn(move || drop(window.wait()));
    Ok(())
}

impl View for Windows {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        tess_ui::use_theme(cx, self.look.theme());
        let before = self.state();
        let root = ornate(|| self.draw());
        if before != self.state() {
            cx.request_redraw();
        }
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Point, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    const WINDOW: Size = Size::new(860.0, 2000.0);

    struct Zoomed<'a>(&'a mut Windows, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }
    }

    fn click(ui: &mut Ui, app: &mut Windows, id: &str) {
        let mut zoomed = Zoomed(app, 1.0);
        for _ in 0..3 {
            ui.frame(&mut zoomed, WINDOW, 1.0, 1.0 / 60.0);
        }
        let zoom = zoomed.1;
        let r = ui
            .rect_of(ElementId::new(id))
            .or_else(|| ui.rect_of(ElementId::new(id).child(1)))
            .or_else(|| ui.rect_of(ElementId::new(id).child(0)))
            .unwrap_or_else(|| panic!("missing {id}"));
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.0) * zoom,
            (r.y + r.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..2 {
            ui.frame(app, WINDOW, 1.0, 1.0 / 60.0);
        }
    }

    #[test]
    fn a_simulated_app_is_opened_changed_and_removed() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = Windows::new(None, Appearance::default());
        click(&mut ui, &mut app, "Stop hollow_star");
        assert!(!app.entries[0].running);
        click(&mut ui, &mut app, "Open a program");
        click(&mut ui, &mut app, "Just run it");
        assert_eq!(app.shown(), Some("sample_2"));
        let new = app.app("sample_2").expect("added");
        assert!(new.name == "Tool" && !new.listed && !new.game);
        assert!(app.entries[2].running);

        click(&mut ui, &mut app, "switch This is a game");
        click(&mut ui, &mut app, "switch Show among my apps");
        let new = app.app("sample_2").expect("kept");
        assert!(new.game && new.listed && !new.overlay);
        click(&mut ui, &mut app, "All apps");
        assert_eq!(app.shown(), None);

        click(&mut ui, &mut app, "Settings paint_studio");
        click(&mut ui, &mut app, "Remove");
        assert_eq!(app.entries.len(), 3, "it asks first");
        click(&mut ui, &mut app, "Remove the app and its Windows");
        assert_eq!(app.entries.len(), 2);
        assert_eq!(app.shown(), None);
    }

    #[test]
    fn a_failed_start_shows_the_app_and_why() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = Windows::new(None, Appearance::default());
        app.show_failed("paint_studio".into(), "It closed.".into());
        ui.frame(&mut app, WINDOW, 1.0, 1.0 / 60.0);
        assert_eq!(app.shown(), Some("paint_studio"));
        assert_eq!(app.error, "It closed.");
    }

    #[test]
    fn draws_in_every_theme() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(Theme::dark());
            let mut app = Windows::new(None, look);
            click(&mut ui, &mut app, "Settings hollow_star");
            click(&mut ui, &mut app, "All apps");
            click(&mut ui, &mut app, "Open a program");
        }
    }
}
