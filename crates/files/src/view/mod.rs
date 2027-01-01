//! The window: tabs of folders, what the owner does with the files in them, and the state its
//! parts draw. Anything that touches a disk or another program runs through [`Work`].

pub(crate) mod archive;
mod bars;
mod desk;
mod dialogs;
mod list;
mod menu;
mod side;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use g1::Mutex;
use g1::ui::{Color, Cx, Element, ElementId, Key, Point, TextField, View, column, div, label, row};
use g1::uic::{ToastPosition, Toasts, Tone, UicTheme, current_theme, ornate, toast_layer, tr};
use tess_ui::Appearance;

use crate::drives::Drive;
use crate::entry::{self, Entry, Kind, SortBy};
use crate::index::{self, Answer, Ask, Status};
use crate::ops::{self, Clash, Done, Op, Progress, Step};
use crate::pick::{self, Pick, Request};
use crate::places::{self, Place};
use crate::settings::Settings;
use crate::shares::{self, Share};
use crate::thumbs::Thumbs;
use crate::trash::{self, Trashed};
use crate::work::Work;
use crate::{apps, clipboard, drives, paths, search};

use archive::Browsing;

use desk::Desk;
use dialogs::Dialog;
use menu::Menu;

/// What a tab shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Where {
    Folder(PathBuf),
    /// An archive, and the folder in it that is shown.
    Archive(PathBuf, String),
    Trash,
}

/// Everything the owner can do, from a button, a menu or a key.
#[derive(Debug, Clone)]
pub(crate) enum Act {
    Open(Vec<PathBuf>),
    OpenWith(PathBuf),
    /// Opens a window of `tess-preview`.
    Show(PathBuf),
    Go(Where),
    Tab(PathBuf),
    Window(PathBuf),
    Terminal(PathBuf),
    Back,
    Forward,
    Up,
    Refresh,
    ShowTab(usize),
    CloseTab(usize),
    Cut,
    Copy,
    Paste(PathBuf),
    PasteLink(PathBuf),
    Duplicate,
    Rename,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    NewFolder,
    NewFile,
    Compress,
    /// Beside the archive.
    Extract,
    /// Into a folder the owner chooses.
    ExtractAll,
    CopyPath,
    Properties(PathBuf),
    Bookmark(PathBuf),
    SelectAll,
    Invert,
    Undo,
    Hidden,
    Grid(bool),
    Sort(SortBy),
    Preview,
    Sidebar,
    Find,
    EditPath,
    Drive(Drive),
    Eject(Drive),
    Connect,
    Disconnect(PathBuf),
    Meaning,
    /// Puts the icons of the desktop in order.
    Arrange,
    /// Moves selected desktop icons to another monitor.
    MoveToMonitor(String),
    /// Opens the settings of the desktop.
    Wallpaper,
    Menu(Menu),
    Accept,
    Cancel,
}

pub(crate) struct Tab {
    id: u64,
    pub(crate) at: Where,
    back: Vec<(Where, f32)>,
    forward: Vec<(Where, f32)>,
    entries: Vec<Entry>,
    trashed: Vec<Trashed>,
    /// What is on screen, in order.
    pub(crate) shown: Vec<Entry>,
    /// Where the files found by meaning start in `shown`.
    split: Option<usize>,
    pub(crate) selected: HashSet<PathBuf>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    pub(crate) loading: bool,
    problem: String,
    space: Option<(u64, u64)>,
    query: TextField,
    everywhere: bool,
    results: Vec<Entry>,
    related: Vec<Entry>,
    searching: bool,
    /// What the search by meaning is waiting for.
    note: String,
    stop: Arc<AtomicBool>,
    /// Files to select once the list has them.
    select: Vec<PathBuf>,
    scroll: Option<f32>,
}

impl Tab {
    fn new(id: u64, at: Where) -> Tab {
        Tab {
            id,
            at,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            trashed: Vec::new(),
            shown: Vec::new(),
            split: None,
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            loading: true,
            problem: String::new(),
            space: None,
            query: TextField::default(),
            everywhere: false,
            results: Vec::new(),
            related: Vec::new(),
            searching: false,
            note: String::new(),
            stop: Arc::default(),
            select: Vec::new(),
            scroll: Some(0.0),
        }
    }

    pub(crate) fn folder(&self) -> Option<&Path> {
        match &self.at {
            Where::Folder(path) => Some(path),
            Where::Archive(..) | Where::Trash => None,
        }
    }

    fn title(&self) -> String {
        match &self.at {
            Where::Trash => tr!("Trash"),
            Where::Folder(path) => folder_name(path),
            Where::Archive(file, inside) => folder_name(&archive::inner(file, inside)),
        }
    }

    fn finding(&self) -> bool {
        !self.query.text.trim().is_empty()
    }

    /// The selected entries, in the order of the list.
    pub(crate) fn chosen(&self) -> impl Iterator<Item = &Entry> {
        self.shown
            .iter()
            .filter(|e| self.selected.contains(&e.path))
    }

    pub(crate) fn chosen_paths(&self) -> Vec<PathBuf> {
        self.chosen().map(|e| e.path.clone()).collect()
    }
}

pub(crate) fn folder_name(path: &Path) -> String {
    if path == paths::home() {
        return tr!("Home");
    }
    path.file_name()
        .map_or(tr!("Computer"), |n| n.to_string_lossy().into_owned())
}

/// An operation under way.
struct Running {
    id: u64,
    title: String,
    progress: Arc<Progress>,
    since: Instant,
}

/// Turning the search by meaning on.
#[derive(Default)]
struct Setup {
    installing: AtomicBool,
    done: AtomicU64,
    stop: AtomicBool,
}

/// The search by meaning as the window knows it.
#[derive(Default)]
struct Meaning {
    on: bool,
    status: Option<Status>,
    setup: Option<Arc<Setup>>,
}

/// The window as another program's file picker.
pub(crate) struct Picker {
    pub(crate) request: Request,
    pub(crate) name: TextField,
    filter: usize,
    filter_open: bool,
    choices: Vec<(usize, bool)>,
}

/// Files under the mouse on their way to a folder.
struct Drag {
    files: Vec<PathBuf>,
    from: Point,
    moving: bool,
}

pub(crate) struct Files {
    pub(crate) work: Work,
    look: Appearance,
    settings: Settings,
    pub(crate) tabs: Vec<Tab>,
    tab: usize,
    next: u64,
    thumbs: Thumbs,
    places: Vec<Place>,
    bookmarks: Vec<Place>,
    drives: Vec<Drive>,
    shares: Vec<Share>,
    running: Vec<Running>,
    undo: Vec<Vec<Step>>,
    meaning: Meaning,
    browsing: Browsing,
    /// The start of the text file in the preview, with the path and time it was read for.
    peek: Option<(PathBuf, i64, String)>,
    path_field: Option<TextField>,
    dialog: Option<Dialog>,
    menu: Option<(Menu, Point)>,
    acts: Vec<Act>,
    drag: Option<Drag>,
    drop: Option<PathBuf>,
    band: Option<Point>,
    last_click: Option<(PathBuf, f64)>,
    typed: (String, f64),
    toasts: Toasts,
    pub(crate) picker: Option<Picker>,
    pub(crate) answer: pick::Answer,
    focus: Option<ElementId>,
    /// The width the list had, for layouts between frames.
    width: Cell<f32>,
    /// The tab and file to scroll to.
    show: Option<(u64, usize)>,
    title: String,
    /// The folder whose changes the watching thread looks for.
    watched: Arc<Mutex<Option<PathBuf>>>,
    started: bool,
    /// Set when this is the desktop and not a window.
    desk: Option<Desk>,
}

impl Files {
    /// The icons of the desktop, the files in `dir`.
    pub(crate) fn desktop(dir: &Path) -> Files {
        let mut app = Files::new(dir, Vec::new(), None);
        app.settings = Settings {
            grid: true,
            ..Settings::default()
        };
        app.meaning.on = false;
        app.desk = Some(Desk::load());
        app
    }

    pub(crate) fn new(start: &Path, select: Vec<PathBuf>, picker: Option<Request>) -> Files {
        let work = Work::new();
        let reply = work.reply.clone();
        let mut toasts = Toasts::default();
        toasts.position = ToastPosition::BottomRight;
        let at = if crate::archive::browsable(start) && start.is_file() {
            Where::Archive(start.to_owned(), String::new())
        } else {
            Where::Folder(start.to_owned())
        };
        let mut tab = Tab::new(0, at);
        tab.select = select;
        Files {
            work,
            look: Appearance::load(),
            settings: Settings::load(),
            tabs: vec![tab],
            tab: 0,
            next: 1,
            thumbs: Thumbs::new(move || reply.wake()),
            places: Vec::new(),
            bookmarks: Vec::new(),
            drives: Vec::new(),
            shares: Vec::new(),
            running: Vec::new(),
            undo: Vec::new(),
            meaning: Meaning {
                on: index::enabled(),
                ..Default::default()
            },
            browsing: Browsing::default(),
            peek: None,
            path_field: None,
            dialog: None,
            menu: None,
            acts: Vec::new(),
            drag: None,
            drop: None,
            band: None,
            last_click: None,
            typed: (String::new(), 0.0),
            toasts,
            picker: picker.map(|request| Picker {
                name: TextField::new(request.name.clone()),
                filter: request.filter as usize,
                filter_open: false,
                choices: request
                    .choices
                    .iter()
                    .map(|c| {
                        let at = c.options.iter().position(|(id, _)| *id == c.value);
                        let on = c.value == "true";
                        (at.unwrap_or(usize::from(on)), on)
                    })
                    .collect(),
                request,
            }),
            answer: pick::Answer::default(),
            focus: None,
            width: Cell::new(800.0),
            show: None,
            title: String::new(),
            watched: Arc::default(),
            started: false,
            desk: None,
        }
    }

    fn here(&self) -> &Tab {
        &self.tabs[self.tab]
    }

    fn here_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.tab]
    }

    /// Starts the threads that follow the drives, the theme and the open folder.
    fn start(&mut self) {
        self.started = true;
        // A test leaves the owner's clipboard alone.
        if !cfg!(test) {
            self.work
                .run(|_| crate::archive::sweep(&clipboard::get().files));
        }
        self.load_places();
        self.list(self.tab);
        let watched = Arc::clone(&self.watched);
        let desk_section = self.desk.is_some().then(tess_shell::section).flatten();
        self.work.run(move |reply| {
            let mut last: Option<(PathBuf, Vec<Entry>)> = None;
            for tick in 1u64.. {
                std::thread::sleep(Duration::from_secs(1));
                if tick % 2 == 0 {
                    let look = Appearance::load();
                    let solo = desk_section.as_deref().map(|s| desk::is_solo(Some(s)));
                    if !reply.send(move |app, _| {
                        app.look = look;
                        if let Some(solo) = solo {
                            app.set_desk_solo(solo);
                        }
                    }) {
                        return;
                    }
                }
                let Some(dir) = watched.lock().clone() else {
                    continue;
                };
                // A server is asked less often.
                if dir.starts_with(paths::runtime()) && tick % 10 != 0 {
                    continue;
                }
                let known = last.as_ref().filter(|(d, _)| *d == dir);
                if known.is_some_and(|(_, list)| list.len() > 3000) && tick % 5 != 0 {
                    continue;
                }
                let Ok(list) = entry::list(&dir) else {
                    continue;
                };
                let changed = known.is_none_or(|(_, old)| *old != list);
                last = Some((dir.clone(), list.clone()));
                if changed && !reply.send(move |app, _| app.follow(&dir, list)) {
                    return;
                }
            }
        });
        if self.desk.is_some() {
            if let Some(file) = self.desk.as_ref().and_then(|d| d.file.clone()) {
                self.work.run(move |reply| watch_desk_file(&file, reply));
            }
            if self.desk.as_ref().is_some_and(|d| d.monitor.is_some()) {
                self.work.run(watch_desk_monitors);
            }
            return;
        }
        self.work.run(|reply| {
            // Without udisks there are no drives to show.
            let _ = drives::watch(|list| reply.send(move |app, _| app.drives = list));
        });
        if self.meaning.on {
            self.work.run(|reply| {
                let _ = index::wake();
                follow_index(reply);
            });
        }
    }

    fn load_places(&self) {
        self.work.run(|reply| {
            let (own, bookmarks, shares) = (places::own(), places::bookmarks(), shares::list());
            reply.send(move |app, _| {
                app.places = own;
                app.bookmarks = bookmarks;
                app.shares = shares;
            });
        });
    }

    /// The watching thread saw `dir` change.
    fn follow(&mut self, dir: &Path, list: Vec<Entry>) {
        for n in 0..self.tabs.len() {
            if self.tabs[n].folder() == Some(dir) && !self.tabs[n].loading {
                self.tabs[n].entries = list.clone();
                self.arrange(n);
            }
        }
    }

    /// Reads what the tab shows again.
    fn list(&mut self, n: usize) {
        if matches!(self.tabs[n].at, Where::Archive(..)) {
            self.list_archive(n);
        } else {
            self.list_files(n);
        }
        if n == self.tab {
            *self.watched.lock() = self.here().folder().map(Path::to_owned);
        }
    }

    fn list_files(&mut self, n: usize) {
        let tab = &mut self.tabs[n];
        let (id, at) = (tab.id, tab.at.clone());
        self.work.run(move |reply| {
            let trashed = match &at {
                Where::Trash => trash::list(),
                Where::Folder(_) | Where::Archive(..) => Vec::new(),
            };
            let list = match &at {
                Where::Folder(dir) => entry::list(dir).map_err(|e| ops::plain(&e)),
                Where::Trash => Ok(trashed.iter().filter_map(trash_entry).collect()),
                Where::Archive(..) => return,
            };
            let space = match &at {
                Where::Folder(dir) => tess_disks::space(dir),
                Where::Archive(..) | Where::Trash => None,
            };
            reply.send(move |app, _| {
                let Some(n) = app.tabs.iter().position(|t| t.id == id && t.at == at) else {
                    return;
                };
                let tab = &mut app.tabs[n];
                tab.loading = false;
                tab.trashed = trashed;
                tab.space = space;
                match list {
                    Ok(list) => {
                        tab.entries = list;
                        tab.problem.clear();
                    }
                    Err(why) => {
                        tab.entries.clear();
                        tab.problem = why;
                    }
                }
                app.arrange(n);
            });
        });
    }

    /// Filters and sorts what the tab shows, keeping the selection.
    fn arrange(&mut self, n: usize) {
        let settings = self.settings;
        let filter = self
            .picker
            .as_ref()
            .and_then(|p| p.request.filters.get(p.filter));
        let folders_only = self
            .picker
            .as_ref()
            .is_some_and(|p| matches!(p.request.pick, Pick::Folder | Pick::SaveAll));
        let fits = |e: &Entry| {
            e.dir || !folders_only && filter.is_none_or(|filter| pick::allows(filter, e))
        };
        let desk = self.desk.as_ref();
        let tab = &mut self.tabs[n];
        let cursor = tab
            .cursor
            .and_then(|c| tab.shown.get(c))
            .map(|e| e.path.clone());
        tab.split = None;
        if tab.finding() && tab.folder().is_some() {
            let known: HashSet<&PathBuf> = tab.results.iter().map(|e| &e.path).collect();
            let related = tab.related.iter().filter(|e| !known.contains(&e.path));
            let mut shown: Vec<Entry> = tab.results.iter().filter(|e| fits(e)).cloned().collect();
            let found = shown.len();
            shown.extend(related.filter(|e| fits(e)).cloned());
            tab.split = (shown.len() > found).then_some(found);
            tab.shown = shown;
        } else {
            let words = search::words(&tab.query.text);
            tab.shown = tab
                .entries
                .iter()
                .filter(|e| settings.hidden || !e.hidden() || tab.folder().is_none())
                .filter(|e| desk.is_none_or(|d| d.owns(&e.name)))
                .filter(|e| fits(e) && search::fit(&words, &e.lower, e.kind).is_some())
                .cloned()
                .collect();
            entry::sort(&mut tab.shown, settings.sort, settings.descending);
        }
        let there: HashSet<&PathBuf> = tab.shown.iter().map(|e| &e.path).collect();
        tab.selected.retain(|p| there.contains(p));
        let wanted = std::mem::take(&mut tab.select);
        if wanted.iter().any(|p| there.contains(p)) {
            tab.selected = wanted
                .iter()
                .filter(|p| there.contains(p))
                .cloned()
                .collect();
            tab.cursor = tab
                .shown
                .iter()
                .position(|e| tab.selected.contains(&e.path));
            tab.anchor = tab.cursor;
            if let Some(at) = tab.cursor {
                self.reveal(n, at);
            }
        } else {
            tab.select = wanted;
            tab.cursor = cursor.and_then(|c| tab.shown.iter().position(|e| e.path == c));
            tab.anchor = tab.cursor;
        }
    }

    fn go(&mut self, to: Where, cx: &mut Cx) {
        if self.here().at == to {
            return self.list(self.tab);
        }
        let at = cx.scroll_offset(list::SCROLL);
        let tab = self.here_mut();
        let from = std::mem::replace(&mut tab.at, to);
        tab.back.push((from, at));
        tab.forward.clear();
        self.arrived(0.0, cx);
    }

    /// Goes one step through the history.
    fn travel(&mut self, back: bool, cx: &mut Cx) {
        let at = cx.scroll_offset(list::SCROLL);
        let tab = self.here_mut();
        let (from, to) = if back {
            (&mut tab.back, &mut tab.forward)
        } else {
            (&mut tab.forward, &mut tab.back)
        };
        if let Some((place, scroll)) = from.pop() {
            let left = std::mem::replace(&mut tab.at, place);
            // Back in the folder above, the one just left is selected.
            let select = match &left {
                Where::Folder(path) => vec![path.clone()],
                Where::Archive(file, inside) => vec![archive::inner(file, inside)],
                Where::Trash => Vec::new(),
            };
            to.push((left, at));
            self.arrived(scroll, cx);
            self.here_mut().select = select;
        }
    }

    fn arrived(&mut self, scroll: f32, cx: &mut Cx) {
        self.thumbs.clear_queue();
        self.path_field = None;
        cx.blur();
        let tab = self.here_mut();
        tab.stop.store(true, Ordering::Relaxed);
        tab.query.set_text("");
        tab.results.clear();
        tab.related.clear();
        tab.searching = false;
        tab.entries.clear();
        tab.shown.clear();
        tab.selected.clear();
        tab.select.clear();
        tab.split = None;
        tab.cursor = None;
        tab.anchor = None;
        tab.problem.clear();
        tab.loading = true;
        tab.scroll = Some(scroll);
        self.list(self.tab);
    }

    fn add_tab(&mut self, path: PathBuf) {
        self.add_tab_at(Where::Folder(path));
    }

    fn add_tab_at(&mut self, at: Where) {
        let id = self.next;
        self.next += 1;
        self.tabs.insert(self.tab + 1, Tab::new(id, at));
        self.show_tab(self.tab + 1);
    }

    fn show_tab(&mut self, n: usize) {
        self.tab = n.min(self.tabs.len() - 1);
        self.path_field = None;
        self.list(self.tab);
    }

    /// Looks for the query of the open tab, by name and by meaning.
    fn find(&mut self) {
        let hidden = self.settings.hidden;
        let on = self.meaning.on;
        let n = self.tab;
        let tab = self.here_mut();
        tab.stop.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        tab.stop = Arc::clone(&stop);
        tab.note.clear();
        tab.related.clear();
        tab.scroll = Some(0.0);
        tab.selected.clear();
        let query = tab.query.text.trim().to_owned();
        let Some(dir) = tab.folder().map(Path::to_owned) else {
            return self.arrange(n);
        };
        if query.is_empty() {
            tab.results.clear();
            tab.searching = false;
            return self.arrange(n);
        }
        tab.searching = true;
        let id = tab.id;
        let root = if tab.everywhere { paths::home() } else { dir };
        {
            let (query, root, stop) = (query.clone(), root.clone(), Arc::clone(&stop));
            self.work.run(move |reply| {
                search::by_name(&root, &query, hidden, &stop, |found, done| {
                    let stop = Arc::clone(&stop);
                    reply.send(move |app, _| {
                        if let Some(n) = app.found(id, &stop) {
                            app.tabs[n].results = found;
                            app.tabs[n].searching = !done;
                            app.arrange(n);
                        }
                    });
                });
            });
        }
        if !on || query.chars().count() < 3 {
            return;
        }
        self.work.run(move |reply| {
            // Until the owner stops typing.
            std::thread::sleep(Duration::from_millis(250));
            let ask = Ask::Search {
                query,
                under: root.to_string_lossy().into_owned(),
            };
            let mut answer = index::ask(&ask);
            if answer.is_err() {
                let _ = index::wake();
                for _ in 0..60 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let waiting = Arc::clone(&stop);
                    reply.send(move |app, _| {
                        if let Some(n) = app.found(id, &waiting) {
                            app.tabs[n].note = tr!("Loading the model");
                        }
                    });
                    std::thread::sleep(Duration::from_millis(500));
                    answer = index::ask(&ask);
                    if answer.is_ok() {
                        break;
                    }
                }
            }
            let (related, note) = match answer {
                Ok(Answer::Found(found)) => (
                    found
                        .iter()
                        .filter_map(|p| search::with_place(Path::new(p), &root))
                        .collect(),
                    String::new(),
                ),
                Ok(Answer::Failed(why)) => (Vec::new(), why),
                _ => (Vec::new(), tr!("The model doesn't answer.")),
            };
            reply.send(move |app, _| {
                if let Some(n) = app.found(id, &stop) {
                    app.tabs[n].related = related;
                    app.tabs[n].note = note;
                    app.arrange(n);
                }
            });
        });
    }

    /// The tab a search was for, unless the owner has typed on.
    fn found(&self, id: u64, stop: &AtomicBool) -> Option<usize> {
        let n = self.tabs.iter().position(|t| t.id == id)?;
        (!stop.load(Ordering::Relaxed)).then_some(n)
    }

    pub(crate) fn run_op(&mut self, op: Op) {
        self.run_op_then(op, |_, _, _| {});
    }

    /// Runs `op`, and `then` with the files it made if everything worked.
    fn run_op_then(
        &mut self,
        op: Op,
        then: impl FnOnce(&mut Files, &mut Cx, &[PathBuf]) + Send + 'static,
    ) {
        if let Op::Rename { from, name } = &op
            && self.desk.is_some()
        {
            self.keep_spot(from, name);
        }
        let id = self.next;
        self.next += 1;
        let progress = Arc::new(Progress::default());
        self.running.push(Running {
            id,
            title: op.doing(),
            progress: Arc::clone(&progress),
            since: Instant::now(),
        });
        self.work.run(move |reply| {
            let undoing = matches!(op, Op::Undo(_));
            let done = ops::run(op, &progress);
            reply.send(move |app, cx| {
                app.running.retain(|r| r.id != id);
                let made = (done.failed.is_empty() && !done.stopped).then(|| done.made.clone());
                app.finished(done, undoing);
                if let Some(made) = made {
                    then(app, cx, &made);
                }
            });
        });
    }

    fn finished(&mut self, done: Done, undoing: bool) {
        if let Some(first) = done.failed.first() {
            let more = done.failed.len() - 1;
            let text = if more > 0 {
                tr!("{first} And {more} more.", first = first, more = more)
            } else {
                first.clone()
            };
            let title = if undoing {
                tr!("Not undone")
            } else {
                tr!("Not everything worked")
            };
            self.toasts.push(title, text, Tone::Danger);
        } else if done.stopped {
            self.toasts
                .push(tr!("Stopped"), done.text.clone(), Tone::Warning);
        } else if undoing {
            self.toasts.push(tr!("Undone"), "", Tone::Success);
        }
        if !done.undo.is_empty() {
            self.undo.push(done.undo);
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
        if !done.no_trash.is_empty() {
            self.ask_delete(done.no_trash, true);
        }
        let folder = self.here().folder().map(Path::to_owned);
        if let Some(dir) = &folder
            && done.made.iter().any(|p| p.parent() == Some(dir.as_path()))
        {
            if self.desk.is_some() {
                let local: Vec<PathBuf> = done
                    .made
                    .iter()
                    .filter(|p| p.parent() == Some(dir.as_path()))
                    .cloned()
                    .collect();
                self.claim_desk(&local);
            }
            self.here_mut().select = done.made;
        }
        for n in 0..self.tabs.len() {
            self.list(n);
        }
        if self.here().finding() {
            self.find();
        }
    }

    /// Copies or moves `files` to `to`, asking first about names that are taken.
    fn transfer(&mut self, files: Vec<PathBuf>, to: PathBuf, moving: bool) {
        let files = ops::outermost(files);
        self.work.run(move |reply| {
            let taken = ops::clashes(&files, &to);
            reply.send(move |app, _| {
                if taken.is_empty() {
                    app.run_op(transfer_op(files, to, moving, Clash::Skip));
                } else {
                    app.ask_clash(files, to, moving, &taken);
                }
            });
        });
    }

    /// Pastes clipboard files; cutting and pasting files already in `~/Desktop` moves them to this
    /// monitor without rewriting them on disk.
    fn paste_files(&mut self, files: Vec<PathBuf>, to: PathBuf, cut: bool) {
        if self.desk.is_some()
            && cut
            && !files.is_empty()
            && files.iter().all(|f| f.parent() == Some(to.as_path()))
        {
            self.claim_desk(&files);
            self.here_mut().select = files;
            self.arrange(self.tab);
            return;
        }
        self.transfer(files, to, cut);
    }

    fn fail(&mut self, title: &str, why: impl Into<String>) {
        self.toasts.push(title, why, Tone::Danger);
    }

    /// Runs what can fail off the UI thread, reporting only a failure.
    fn attempt(&self, title: String, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.work.run(move |reply| {
            if let Err(why) = job() {
                reply.send(move |app, _| app.fail(&title, why));
            }
        });
    }

    fn open(&mut self, files: Vec<PathBuf>, cx: &mut Cx) {
        let (dirs, files): (Vec<Entry>, Vec<Entry>) = files
            .iter()
            .filter_map(|f| Entry::read(f).ok())
            .partition(|e| e.dir);
        if self.here().at == Where::Trash {
            self.toasts.push(
                tr!("Restore it first"),
                tr!("What is in the trash can't be opened."),
                Tone::Neutral,
            );
            return;
        }
        if self.desk.is_some() {
            for dir in dirs.iter().take(8) {
                self.act(Act::Window(dir.path.clone()), cx);
            }
            if files.is_empty() {
                return;
            }
        }
        if files.is_empty() {
            let mut dirs = dirs.into_iter().take(8);
            if let Some(first) = dirs.next() {
                let more: Vec<Entry> = dirs.collect();
                if more.is_empty() {
                    return self.go(Where::Folder(first.path), cx);
                }
                for dir in std::iter::once(first).chain(more) {
                    self.add_tab(dir.path);
                }
            }
            return;
        }
        if self.picker.is_some() {
            return self.accept(cx);
        }
        // Archives open like folders.
        if files.iter().all(|e| crate::archive::browsable(&e.path)) {
            for (n, file) in files.into_iter().take(8).enumerate() {
                let to = Where::Archive(file.path.clone(), String::new());
                if self.desk.is_some() {
                    self.act(Act::Window(file.path), cx);
                } else if n == 0 {
                    self.go(to, cx);
                } else {
                    self.add_tab_at(to);
                }
            }
            return;
        }
        let paths: Vec<PathBuf> = files.iter().map(|e| e.path.clone()).collect();
        self.work.run(move |reply| {
            let mut paths = paths;
            paths.retain(|path| {
                let Some(app) = apps::shortcut(path) else {
                    return true;
                };
                if !apps::trusted(path) {
                    let path = path.clone();
                    reply.send(move |files, _| files.ask_launch(path, app));
                } else if let Err(why) = app.launch() {
                    reply.send(move |files, _| files.fail(&tr!("It didn't start"), why));
                }
                false
            });
            let result = apps::open(&paths);
            match result {
                Ok(()) => {}
                Err(apps::Unopened::Failed(why)) => {
                    reply.send(move |app, _| app.fail(&tr!("It didn't open"), why));
                }
                Err(apps::Unopened::NoApp(path)) => {
                    reply.send(move |app, _| app.ask_program(path));
                }
            }
        });
    }

    fn act(&mut self, act: Act, cx: &mut Cx) {
        let act = match self.desk {
            Some(_) => match Files::desk_act(act) {
                Some(act) => act,
                None => return,
            },
            None => act,
        };
        let Some(act) = self.archive_act(act, cx) else {
            return;
        };
        let chosen = self.here().chosen_paths();
        let folder = self.here().folder().map(Path::to_owned);
        match act {
            Act::Open(files) => self.open(files, cx),
            Act::OpenWith(path) => self.ask_program(path),
            Act::Go(to) => self.go(to, cx),
            Act::Tab(path) => self.add_tab(path),
            Act::Window(path) => self.attempt(tr!("No window opened"), move || apps::window(&path)),
            Act::Show(path) => self.attempt(tr!("No preview opened"), move || apps::preview(&path)),
            Act::Terminal(path) => {
                self.attempt(tr!("No terminal opened"), move || {
                    apps::terminal(Some(&path), &[])
                });
            }
            Act::Back => self.travel(true, cx),
            Act::Forward => self.travel(false, cx),
            Act::Up => {
                if let Some(dir) = folder
                    && let Some(parent) = dir.parent()
                {
                    self.go(Where::Folder(parent.to_owned()), cx);
                    self.here_mut().select = vec![dir];
                }
            }
            Act::Refresh => {
                self.load_places();
                self.list(self.tab);
            }
            Act::ShowTab(n) => self.show_tab(n),
            Act::CloseTab(n) => {
                if self.tabs.len() == 1 {
                    return cx.close();
                }
                self.tabs.remove(n);
                let next = if n < self.tab { self.tab - 1 } else { self.tab };
                self.show_tab(next);
            }
            Act::Cut | Act::Copy if !chosen.is_empty() && folder.is_some() => {
                let clip = clipboard::Clip {
                    cut: matches!(act, Act::Cut),
                    files: chosen,
                };
                self.attempt(tr!("Not copied"), move || clipboard::set(&clip));
            }
            Act::Paste(to) => self.work.run(move |reply| {
                let clip = clipboard::get();
                if clip.files.is_empty() {
                    match clipboard::picture(&to) {
                        Some(made) => reply.send(move |app, _| {
                            app.claim_desk(std::slice::from_ref(&made));
                            app.here_mut().select = vec![made];
                            app.list(app.tab);
                        }),
                        None => reply.send(|app, _| {
                            let text = tr!("There are no files on the clipboard.");
                            app.toasts
                                .push(tr!("Nothing to paste"), text, Tone::Neutral);
                        }),
                    };
                    return;
                }
                if clip.cut {
                    clipboard::pasted();
                }
                reply.send(move |app, _| app.paste_files(clip.files, to, clip.cut));
            }),
            Act::PasteLink(to) => self.work.run(move |reply| {
                let from = clipboard::get().files;
                reply.send(move |app, _| app.run_op(Op::Link { from, to }));
            }),
            Act::Duplicate => {
                if let Some(to) = folder.filter(|_| !chosen.is_empty()) {
                    self.run_op(Op::Copy {
                        from: chosen,
                        to,
                        clash: Clash::KeepBoth,
                    });
                }
            }
            Act::Rename => {
                let first = self.here().chosen().next().cloned();
                if let Some(entry) = first.filter(|_| folder.is_some()) {
                    self.ask_name(&entry);
                }
            }
            Act::Trash if self.here().at == Where::Trash => self.act(Act::Delete, cx),
            Act::Trash if !chosen.is_empty() => self.run_op(Op::Trash(chosen)),
            Act::Delete if !chosen.is_empty() => self.ask_delete(chosen, false),
            Act::Restore => {
                let items = self.chosen_trash();
                if !items.is_empty() {
                    self.run_op(Op::Restore(items));
                }
            }
            Act::EmptyTrash => self.ask_empty(),
            Act::NewFolder | Act::NewFile => {
                if let Some(dir) = folder {
                    self.ask_new(dir, matches!(act, Act::NewFolder));
                }
            }
            Act::Compress => {
                if let Some(dir) = folder.filter(|_| !chosen.is_empty()) {
                    self.ask_compress(dir, chosen);
                }
            }
            Act::Extract => self.extract_chosen(false, cx),
            Act::ExtractAll => self.extract_chosen(true, cx),
            Act::CopyPath => {
                let text: Vec<String> = chosen.iter().map(|p| p.display().to_string()).collect();
                cx.set_clipboard(text.join("\n"));
            }
            Act::Properties(path) => self.ask_properties(path),
            Act::Bookmark(path) => self.work.run(move |reply| {
                let result = places::toggle_bookmark(&path);
                let list = places::bookmarks();
                reply.send(move |app, _| {
                    app.bookmarks = list;
                    if let Err(why) = result {
                        app.fail(&tr!("The bookmark wasn't kept"), why);
                    }
                });
            }),
            Act::SelectAll => {
                let tab = self.here_mut();
                tab.selected = tab.shown.iter().map(|e| e.path.clone()).collect();
            }
            Act::Invert => {
                let tab = self.here_mut();
                let all = tab.shown.iter().map(|e| e.path.clone());
                tab.selected = all.filter(|p| !tab.selected.contains(p)).collect();
            }
            Act::Undo => {
                if let Some(steps) = self.undo.pop() {
                    self.run_op(Op::Undo(steps));
                }
            }
            Act::Hidden => {
                self.change(|s| s.hidden = !s.hidden);
                if self.here().finding() {
                    self.find();
                }
            }
            Act::Grid(grid) => {
                self.change(|s| s.grid = grid);
                if let Some(at) = self.here().cursor {
                    self.reveal(self.tab, at);
                }
            }
            Act::Sort(by) => self.change(|s| {
                s.descending = s.sort == by && !s.descending;
                s.sort = by;
            }),
            Act::Preview => self.change(|s| s.preview = !s.preview),
            Act::Sidebar => self.change(|s| s.sidebar = !s.sidebar),
            Act::Find => {
                let id = self.here().query.id();
                self.here_mut().query.select_all();
                self.focus = Some(id);
            }
            Act::EditPath => {
                let text = folder.map_or(String::new(), |d| paths::short(&d));
                let mut field = TextField::new(text);
                field.select_all();
                self.focus = Some(field.id());
                self.path_field = Some(field);
            }
            Act::Drive(drive) if drive.locked => self.ask_unlock(drive),
            Act::Drive(drive) => self.work.run(move |reply| {
                let result = drives::mount(&drive);
                reply.send(move |app, cx| match result {
                    Ok(path) => app.go(Where::Folder(path), cx),
                    Err(why) => app.fail("The drive didn't open", why),
                });
            }),
            Act::Eject(drive) => {
                self.leave(drive.mount.as_deref(), cx);
                let all = self.drives.clone();
                let title = if drive.removable {
                    tr!("Ejecting")
                } else {
                    tr!("Unmounting")
                };
                let name = drive.name.clone();
                self.toasts.push(
                    tr!("{title} {name}", title = title, name = name),
                    tr!("Writing what is left."),
                    Tone::Neutral,
                );
                self.work.run(move |reply| {
                    let result = drives::eject(&drive, &all);
                    reply.send(move |app, _| match result {
                        Ok(()) if drive.removable => {
                            let text = tr!("You can unplug it now.");
                            app.toasts.push(
                                tr!("{name} is ejected", name = name),
                                text,
                                Tone::Success,
                            );
                        }
                        Ok(()) => {}
                        Err(why) => app.fail(&tr!("The drive can't be ejected"), why),
                    });
                });
            }
            Act::Connect => self.ask_connect(),
            Act::Disconnect(path) => {
                self.leave(Some(&path), cx);
                self.work.run(move |reply| {
                    let result = shares::disconnect(&path);
                    let list = shares::list();
                    reply.send(move |app, _| {
                        app.shares = list;
                        if let Err(why) = result {
                            app.fail(&tr!("It stays connected"), why);
                        }
                    });
                });
            }
            Act::Meaning => self.ask_meaning(),
            Act::Arrange => self.arrange_desk(),
            Act::MoveToMonitor(monitor) if !chosen.is_empty() => {
                self.move_to_monitor(&chosen, &monitor);
            }
            Act::Wallpaper => self.attempt(tr!("The settings didn't open"), apps::wallpaper),
            Act::Menu(menu) => self.menu = Some((menu, cx.mouse_position())),
            Act::Accept => self.accept(cx),
            Act::Cancel => cx.close(),
            // The rest needs a selection.
            _ => {}
        }
    }

    /// Moves every tab out of a place that is about to go away.
    fn leave(&mut self, place: Option<&Path>, cx: &mut Cx) {
        let Some(place) = place else { return };
        let open = self.tab;
        for n in 0..self.tabs.len() {
            if self.tabs[n].folder().is_some_and(|d| d.starts_with(place)) {
                self.tab = n;
                self.go(Where::Folder(paths::home()), cx);
            }
        }
        self.tab = open;
        *self.watched.lock() = self.here().folder().map(Path::to_owned);
    }

    fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        // A picker is used too briefly to change how the lists look.
        if self.picker.is_none() {
            let settings = self.settings;
            self.work.run(move |_| settings.save());
        }
        for n in 0..self.tabs.len() {
            self.arrange(n);
        }
    }

    fn chosen_trash(&self) -> Vec<Trashed> {
        let tab = self.here();
        tab.trashed
            .iter()
            .filter(|t| tab.selected.contains(&t.file))
            .cloned()
            .collect()
    }

    /// Answers the program that asked for a file.
    fn accept(&mut self, cx: &mut Cx) {
        let tab = self.here();
        let Some(folder) = tab.folder().map(Path::to_owned) else {
            return;
        };
        let chosen: Vec<Entry> = tab.chosen().cloned().collect();
        let Some(picker) = &self.picker else { return };
        let files = match picker.request.pick {
            Pick::Open => {
                let files: Vec<&Entry> = chosen.iter().filter(|e| !e.dir).collect();
                match (files.is_empty(), chosen.first()) {
                    (true, Some(dir)) => {
                        let path = dir.path.clone();
                        return self.go(Where::Folder(path), cx);
                    }
                    (true, None) => return,
                    _ => files.iter().map(|e| e.path.clone()).collect(),
                }
            }
            Pick::Folder if chosen.is_empty() => vec![folder],
            Pick::Folder => chosen.into_iter().map(|e| e.path).collect(),
            Pick::Save => {
                let name = picker.name.text.trim().to_owned();
                if let Some(why) = paths::bad_name(&name) {
                    return self.fail(&tr!("It can't be saved"), why);
                }
                let path = folder.join(name);
                if path.is_dir() {
                    return self.go(Where::Folder(path), cx);
                }
                if paths::exists(&path) {
                    return self.ask_overwrite(path);
                }
                vec![path]
            }
            Pick::SaveAll => {
                let names = picker.request.files.iter();
                names
                    .filter_map(|f| Path::new(f).file_name())
                    .map(|name| paths::free(&folder.join(name)))
                    .collect()
            }
        };
        self.give(files, cx);
    }

    fn give(&mut self, mut files: Vec<PathBuf>, cx: &mut Cx) {
        let Some(picker) = &self.picker else { return };
        if !picker.request.multiple && picker.request.pick != Pick::SaveAll {
            files.truncate(1);
        }
        let choices = picker.request.choices.iter().zip(&picker.choices);
        self.answer = pick::Answer {
            files: files.iter().map(|f| paths::uri(f)).collect(),
            filter: picker.filter as u64,
            choices: choices
                .map(|(choice, (at, on))| {
                    let value = choice.options.get(*at).map(|(id, _)| id.clone());
                    (choice.id.clone(), value.unwrap_or_else(|| on.to_string()))
                })
                .collect(),
        };
        cx.close();
    }

    /// Whether the keys belong to the list and not to a text field, a dialog or a menu.
    fn keys_free(&self, cx: &Cx) -> bool {
        let focused = cx.focused();
        self.dialog.is_none()
            && self.menu.is_none()
            && focused != self.here().query.id()
            && self.path_field.as_ref().is_none_or(|f| f.id() != focused)
            && self.picker.as_ref().is_none_or(|p| p.name.id() != focused)
    }

    fn keys(&mut self, cx: &mut Cx) {
        if self.dialog.is_some() {
            return;
        }
        let free = self.keys_free(cx);
        let list_keys = cx.focused().is_none() || cx.focused() == ElementId::new(list::SCROLL);
        // A space can be part of a name being typed.
        let typing = !self.typed.0.is_empty() && cx.time() - self.typed.1 < 1.0;
        for press in cx.key_presses() {
            let (ctrl, shift, alt) = (
                press.modifiers.ctrl,
                press.modifiers.shift,
                press.modifiers.alt,
            );
            if press.key == Key::Escape {
                self.escape(cx);
                continue;
            }
            let folder = self.here().folder().map(Path::to_owned);
            let first = self.here().chosen().next().map(|e| e.path.clone());
            // These work wherever the cursor is.
            let act = match press.key {
                Key::F if ctrl => Some(Act::Find),
                Key::L if ctrl => Some(Act::EditPath),
                Key::T if ctrl => Some(Act::Tab(folder.clone().unwrap_or_else(paths::home))),
                Key::W if ctrl => Some(Act::CloseTab(self.tab)),
                Key::N if ctrl && shift => Some(Act::NewFolder),
                Key::N if ctrl => Some(Act::Window(folder.clone().unwrap_or_else(paths::home))),
                Key::H if ctrl => Some(Act::Hidden),
                Key::Num1 if ctrl => Some(Act::Grid(false)),
                Key::Num2 if ctrl => Some(Act::Grid(true)),
                Key::Tab if ctrl => {
                    let n = self.tabs.len();
                    let step = if shift { n - 1 } else { 1 };
                    Some(Act::ShowTab((self.tab + step) % n))
                }
                Key::Left if alt => Some(Act::Back),
                Key::Right if alt => Some(Act::Forward),
                Key::Up if alt => Some(Act::Up),
                Key::F5 => Some(Act::Refresh),
                Key::F9 => Some(Act::Sidebar),
                _ => None,
            };
            if let Some(act) = act {
                self.acts.push(act);
                continue;
            }
            if !free {
                continue;
            }
            let act = match press.key {
                Key::A if ctrl => Some(Act::SelectAll),
                Key::I if ctrl => Some(Act::Invert),
                Key::C if ctrl && shift => Some(Act::CopyPath),
                Key::C if ctrl => Some(Act::Copy),
                Key::X if ctrl => Some(Act::Cut),
                Key::V if ctrl => folder.map(Act::Paste),
                Key::D if ctrl => Some(Act::Duplicate),
                Key::Z if ctrl => Some(Act::Undo),
                Key::Enter if alt => first.or(folder).map(Act::Properties),
                Key::F2 => Some(Act::Rename),
                Key::Delete if shift => Some(Act::Delete),
                Key::Delete => Some(Act::Trash),
                Key::Backspace => Some(Act::Up),
                // A focused button takes these itself.
                Key::Enter if list_keys => Some(Act::Open(self.here().chosen_paths())),
                Key::Space if list_keys && !press.repeat && !typing => Some(Act::Preview),
                _ => None,
            };
            match act {
                Some(act) => self.acts.push(act),
                None => self.steer(press.key, shift, ctrl, cx),
            }
        }
        if free && !cx.modifiers().ctrl && !cx.modifiers().alt {
            for text in cx.text_inputs() {
                self.jump(&text, cx.time());
            }
        }
    }

    fn escape(&mut self, cx: &mut Cx) {
        cx.blur();
        if self.menu.take().is_some()
            || self.path_field.take().is_some()
            || self.drag.take().is_some()
        {
            return;
        }
        if self.here().finding() {
            self.here_mut().query.set_text("");
            self.find();
        } else if !self.here().selected.is_empty() {
            self.here_mut().selected.clear();
        } else if self.picker.is_some() {
            cx.close();
        }
    }

    /// Selects the next file whose name starts with what was typed just now.
    fn jump(&mut self, text: &str, now: f64) {
        if text.trim().is_empty() && self.typed.0.is_empty() {
            return;
        }
        if now - self.typed.1 > 1.0 {
            self.typed.0.clear();
        }
        self.typed.0.push_str(&text.to_lowercase());
        self.typed.1 = now;
        let start = &self.typed.0;
        if let Some(at) = self
            .here()
            .shown
            .iter()
            .position(|e| e.lower.starts_with(start))
        {
            self.point_at(at, false);
        }
    }

    /// Selects one file, or everything between it and the last one clicked.
    fn point_at(&mut self, at: usize, extend: bool) {
        let n = self.tab;
        let tab = self.here_mut();
        let from = if extend { tab.anchor.unwrap_or(at) } else { at };
        let (low, high) = (from.min(at), from.max(at));
        tab.selected = tab.shown[low..=high.min(tab.shown.len() - 1)]
            .iter()
            .map(|e| e.path.clone())
            .collect();
        tab.cursor = Some(at);
        tab.anchor = Some(from);
        self.reveal(n, at);
    }

    /// The text at the start of the previewed file.
    fn read_peek(&mut self, entry: &Entry) {
        let same = |p: &(PathBuf, i64, String)| p.0 == entry.path && p.1 == entry.modified;
        if self.peek.as_ref().is_some_and(same) {
            return;
        }
        let (path, modified) = (entry.path.clone(), entry.modified);
        self.peek = Some((path.clone(), modified, String::new()));
        let readable = matches!(
            entry.kind,
            Kind::Text | Kind::Code | Kind::Sheet | Kind::Other
        );
        if entry.dir || !readable {
            return;
        }
        self.work.run(move |reply| {
            use std::io::Read;
            if !apps::is_text(&path) {
                return;
            }
            let mut bytes = Vec::new();
            let read =
                std::fs::File::open(&path).and_then(|f| f.take(3000).read_to_end(&mut bytes));
            if read.is_ok() {
                let text = String::from_utf8_lossy(&bytes).replace('\t', "    ");
                reply.send(move |app, _| {
                    if let Some(peek) = app.peek.as_mut().filter(|p| p.0 == path) {
                        peek.2 = text;
                    }
                });
            }
        });
    }

    fn overlay(&mut self, cx: &mut Cx) -> Element {
        let mut layer = div().absolute(0.0, 0.0).full_size();
        if let Some(drag) = self.drag.as_ref().filter(|d| d.moving) {
            layer = layer.child(self.dragged(drag, cx));
        }
        if let Some(menu) = self.menu_layer(cx) {
            layer = layer.child(menu);
        }
        if let Some(dialog) = self.dialog_layer(cx) {
            layer = layer.child(dialog);
        }
        if !self.toasts.is_empty() {
            layer = layer.child(toast_layer(&mut self.toasts));
        }
        layer
    }

    fn dragged(&self, drag: &Drag, cx: &Cx) -> Element {
        let t = current_theme();
        let at = cx.mouse_position();
        let items = ops::items(drag.files.len());
        let what = match (&self.drop, cx.modifiers().ctrl) {
            (Some(dir), true) => tr!(
                "Copy {items} to {folder}",
                items = items,
                folder = folder_name(dir)
            ),
            (Some(dir), false) => tr!(
                "Move {items} to {folder}",
                items = items,
                folder = folder_name(dir)
            ),
            (None, true) => tr!("Copy {items}", items = items),
            (None, false) => tr!("Move {items}", items = items),
        };
        row()
            .absolute(at.x + 14.0, at.y + 14.0)
            .padding_xy(10.0, 6.0)
            .rounded(t.style.radius)
            .background(t.palette.accent)
            .child(
                label(what)
                    .text_size(12.0)
                    .text_color(t.palette.on_accent)
                    .nowrap(),
            )
    }

    /// Follows the mouse with files held, and lets go of them over a folder.
    fn drop_files(&mut self, cx: &mut Cx) {
        let Some(drag) = &mut self.drag else { return };
        let at = cx.mouse_position();
        if (at.x - drag.from.x).hypot(at.y - drag.from.y) > 8.0 {
            drag.moving = true;
        }
        if cx.mouse_down() {
            let view = cx.viewport();
            let outside = at.x < 0.0 || at.y < 0.0 || at.x > view.width || at.y > view.height;
            if drag.moving && outside && self.desk.is_none() {
                let list: String = drag
                    .files
                    .iter()
                    .map(|f| format!("{}\r\n", paths::uri(f)))
                    .collect();
                cx.start_drag_out(list);
                self.drag = None;
                self.drop = None;
            }
            return;
        }
        let Some(drag) = self.drag.take() else { return };
        if drag.moving
            && let Some(to) = self.drop.take()
            && !drag.files.contains(&to)
        {
            self.transfer(drag.files, to, !cx.modifiers().ctrl);
        } else if drag.moving && self.desk.is_some() {
            self.drop_icons(&drag.files, drag.from, cx);
        }
    }

    /// Marks the element `id` as a place to drop files on while the mouse is over it.
    fn drop_here(&mut self, cx: &Cx, id: ElementId, dir: &Path) -> bool {
        let Some(drag) = self.drag.as_ref().filter(|d| d.moving) else {
            return false;
        };
        let over = cx
            .rect_of(id)
            .is_some_and(|r| r.contains(cx.mouse_position()));
        if over && !drag.files.iter().any(|f| dir.starts_with(f)) {
            self.drop = Some(dir.to_owned());
            return true;
        }
        false
    }

    fn main_part(&mut self, cx: &mut Cx) -> Element {
        let mut main = column().grow(1.0).full_height();
        if self.tabs.len() > 1 {
            main = main.child(self.tab_bar());
        }
        main = main.child(self.toolbar(cx));
        if self.here().finding() {
            main = main.child(self.find_bar());
        }
        let mut middle = row().grow(1.0).min_height(0.0).child(self.list_part(cx));
        if self.settings.preview && cx.viewport().width > 860.0 {
            middle = middle.child(self.preview());
        }
        main = main.child(middle);
        if self.picker.is_some() {
            main.child(self.picker_bar(cx))
        } else {
            main.child(self.status())
        }
    }
}

fn transfer_op(from: Vec<PathBuf>, to: PathBuf, moving: bool, clash: Clash) -> Op {
    if moving {
        Op::Move { from, to, clash }
    } else {
        Op::Copy { from, to, clash }
    }
}

/// A trashed file under the name it had.
fn trash_entry(item: &Trashed) -> Option<Entry> {
    let mut entry = Entry::read(&item.file).ok()?;
    entry.name = item.origin.file_name()?.to_string_lossy().into_owned();
    entry.lower = entry.name.to_lowercase();
    if !entry.dir {
        entry.kind = Kind::of(&entry.name);
    }
    entry.note = paths::short(item.origin.parent()?);
    Some(entry)
}

/// Watches `desktop-icons` for changes written by another monitor's desktop process.
fn watch_desk_file(file: &Path, reply: &crate::work::Reply) {
    let Some(folder) = file.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(folder);
    let mut last = std::fs::read_to_string(file).unwrap_or_default();
    let Ok(mut watcher) = g1::fs::Watcher::new(folder) else {
        return;
    };
    while let Ok(first) = watcher.wait() {
        let mut touched = first.path == file || first.path == folder;
        while let Ok(Some(event)) = watcher.try_next() {
            touched |= event.path == file || event.path == folder;
        }
        if !touched {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap_or_default();
        if text != last {
            last = text;
            let spots = Desk::parse(&last).spots;
            if !reply.send(move |app, _| app.reload_desk(spots)) {
                return;
            }
        }
    }
}

/// Watches connected monitors so each desktop surface agrees on which monitor is primary and
/// recovers icons from unplugged monitors.
fn watch_desk_monitors(reply: &crate::work::Reply) {
    let Ok(mut monitors) = g1::ui::Monitors::open() else {
        return;
    };
    let list = desk::order_monitors(monitors.list());
    if !reply.send(move |app, _| app.set_desk_monitors(list)) {
        return;
    }
    let mut events = Vec::new();
    while monitors
        .wait_events(&mut events, Duration::from_secs(3600))
        .is_ok()
    {
        if events.is_empty() {
            continue;
        }
        events.clear();
        let list = desk::order_monitors(monitors.list());
        if !reply.send(move |app, _| app.set_desk_monitors(list)) {
            return;
        }
    }
}

/// Follows how far the index is while files are waiting to be read.
fn follow_index(reply: &crate::work::Reply) {
    let mut missed = 0;
    while missed < 60 {
        let status = match index::ask(&Ask::Status) {
            Ok(Answer::Status(status)) => Some(status),
            _ => None,
        };
        missed = if status.is_some() { 0 } else { missed + 1 };
        let rest = match &status {
            Some(s) if s.waiting == 0 => 20,
            _ => 1,
        };
        if !reply.send(move |app, _| app.meaning.status = status) {
            return;
        }
        std::thread::sleep(Duration::from_secs(rest));
    }
}

fn selection(t: &UicTheme) -> Color {
    t.palette
        .selection
        .unwrap_or_else(|| t.palette.accent.with_alpha(0.16))
}

impl View for Files {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.started {
            self.start();
        }
        for change in self.work.take(cx) {
            change(self, cx);
            cx.request_redraw();
        }
        self.thumbs.poll();
        tess_ui::use_theme(cx, self.look.theme());
        cx.set_blur_behind(self.look.see_through());
        self.keys(cx);
        self.drop = None;

        let theme = current_theme();
        let mut frame = row().full_size();
        let desk = self.desk.is_some();
        if desk {
            frame = frame.child(self.desk_part(cx));
        }
        // The parts are themed in full, but the window has the theme's canvas instead of its
        // decorative backdrop.
        ornate(|| {
            if desk {
                return;
            }
            if self.settings.sidebar && cx.viewport().width > 620.0 {
                let line = theme.style.border_width.max(1.0);
                frame = std::mem::take(&mut frame)
                    .child(self.sidebar(cx).shrink(0.0))
                    .child(
                        div()
                            .width(line)
                            .full_height()
                            .background(theme.palette.line)
                            .shrink(0.0),
                    );
            }
            frame = std::mem::take(&mut frame).child(self.main_part(cx));
        });
        // Nothing can be moved about inside an archive.
        if self.in_archive().is_some() {
            self.drag = None;
        }
        self.drop_files(cx);
        let overlay = ornate(|| self.overlay(cx));

        let acts = std::mem::take(&mut self.acts);
        if !acts.is_empty() {
            cx.request_redraw();
        }
        for act in acts {
            self.act(act, cx);
        }
        if let Some(id) = self.focus.take() {
            cx.focus(id);
        } else if cx.focused().is_none() && self.dialog.is_none() && self.path_field.is_none() {
            // Only a focused element is told what is typed.
            cx.focus(list::SCROLL);
        }
        let title = match &self.picker {
            Some(_) => PICKER_TITLE.into(),
            None => format!("{} · Files", self.here().title()),
        };
        if title != self.title && !desk {
            cx.set_window_title(&title);
            self.title = title;
        }
        if !self.running.is_empty() || self.busy() {
            cx.request_redraw_after(Duration::from_millis(120));
        }
        let mut all = column().full_size();
        if !desk {
            all = all.background(self.look.window_fill());
        }
        all.child(frame).child(overlay)
    }
}

/// The title of a picker's window, by which `hyprland.lua` lets it float.
pub(crate) const PICKER_TITLE: &str = "Choose files · Files";
