//! Archives in the window: looking into one like into a folder, taking files out, the questions of
//! *Extract all* and of a password.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use g1::ui::{Align, Cx, Element, TextField, column, row};
use g1::uic::{Size, Variant, btn, checkbox, dialog_card, tr};
use tess_files::picker::{self, Pick, Request};

use super::dialogs::{Dialog, buttons, named, problem, secret};
use super::{Act, Files, Running, Where, menu::Menu};
use crate::archive::{self, Listing, Problem, Secret, Type};
use crate::clipboard;
use crate::entry::{Entry, Kind};
use crate::ops::{self, Clash, Op, Progress, Unpack};
use crate::{apps, paths};

/// What the window knows of the archives it looked into.
#[derive(Default)]
pub(crate) struct Browsing {
    /// With the size and time of the archive they were read at.
    listings: HashMap<PathBuf, (u64, i64, Arc<Listing>)>,
    /// Passwords that were right, kept while the window is open.
    passwords: HashMap<PathBuf, Secret>,
}

/// What files are taken out for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Use {
    Open,
    Preview,
    Copy,
    /// To be dragged out with the mouse.
    Drag,
}

/// Archives to extract, which are gone through one by one for their passwords.
pub(crate) struct Plan {
    /// Still to look at.
    archives: Vec<PathBuf>,
    ready: Vec<Unpack>,
    /// The folder chosen in *Extract all*.
    to: Option<PathBuf>,
    /// Whether there is more than one, and each gets a folder of its own.
    each: bool,
    /// Names in the chosen folders that are taken.
    taken: Vec<PathBuf>,
    show: bool,
}

impl Plan {
    fn new(archives: Vec<PathBuf>, to: Option<PathBuf>, show: bool) -> Plan {
        Plan {
            each: archives.len() > 1,
            archives,
            ready: Vec::new(),
            to,
            taken: Vec::new(),
            show,
        }
    }
}

/// What waits for an archive to be read.
pub(crate) enum Then {
    /// The tab shows what is inside.
    Show(u64),
    Take(Vec<String>, Use),
    Extract(Plan),
}

/// A line of a menu: its id, text, keys and what it does.
pub(super) type MenuLine = (&'static str, String, &'static str, Act);

/// The path an entry of an archive goes by in the lists. No file has it.
pub(crate) fn inner(archive: &Path, inside: &str) -> PathBuf {
    if inside.is_empty() {
        archive.to_owned()
    } else {
        archive.join(inside)
    }
}

fn entries(archive: &Path, inside: &str, listing: &Listing) -> Vec<Entry> {
    listing
        .children(inside)
        .map(|item| {
            let path = inner(archive, &item.path);
            let name = item.path.rsplit('/').next().unwrap_or_default().to_owned();
            Entry {
                lower: name.to_lowercase(),
                kind: if item.dir {
                    Kind::Folder
                } else {
                    Kind::of(&name)
                },
                path,
                name,
                dir: item.dir,
                link: item.link,
                size: if item.dir { 0 } else { item.size },
                modified: item.modified,
                mode: 0,
                note: String::new(),
                title: String::new(),
            }
        })
        .collect()
}

fn stamp(path: &Path) -> (u64, i64) {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map_or((0, 0), |m| (m.len(), m.mtime()))
}

/// Reads the archive, unless what is known of it still fits.
fn read(
    archive: &Path,
    password: Option<&Secret>,
    known: Option<(u64, i64, Arc<Listing>)>,
) -> Result<(u64, i64, Arc<Listing>), Problem> {
    let (size, modified) = stamp(archive);
    if let Some(known) = known.filter(|k| (k.0, k.1) == (size, modified)) {
        return Ok(known);
    }
    // A single compressed file holds just itself.
    let listing = match archive::kind(archive) {
        Some(Type::Single(_)) => Listing::default(),
        _ => archive::list(archive, password)?,
    };
    Ok((size, modified, Arc::new(listing)))
}

impl Files {
    /// The open archive and the folder in it.
    pub(super) fn in_archive(&self) -> Option<(PathBuf, String)> {
        match &self.here().at {
            Where::Archive(archive, inside) => Some((archive.clone(), inside.clone())),
            _ => None,
        }
    }

    /// Reads what an archive's tab shows.
    pub(super) fn list_archive(&mut self, n: usize) {
        let id = self.tabs[n].id;
        if let Where::Archive(archive, _) = &self.tabs[n].at {
            let archive = archive.clone();
            self.unlocked(archive, Then::Show(id));
        }
    }

    /// Reads the archive off the UI thread and goes on with `then`, after asking for the password
    /// where one is needed.
    fn unlocked(&mut self, archive: PathBuf, then: Then) {
        let password = self.browsing.passwords.get(&archive).cloned();
        let known = self.browsing.listings.get(&archive).cloned();
        self.work.run(move |reply| {
            let result = read(&archive, password.as_ref(), known);
            reply.send(move |app, cx| match result {
                Ok(read) => {
                    // The password was right for what the archive held before.
                    let known = app.browsing.listings.get(&archive);
                    let changed = known.is_some_and(|k| (k.0, k.1) != (read.0, read.1));
                    if changed && app.browsing.passwords.remove(&archive).is_some() {
                        app.browsing.listings.remove(&archive);
                        return app.unlocked(archive, then);
                    }
                    let needs = read.2.locked() && password.is_none();
                    if needs && !matches!(then, Then::Show(_)) {
                        app.put_back(&then);
                        app.ask_password(archive, then, String::new());
                    } else {
                        app.proceed(archive, read, then, cx);
                    }
                }
                Err(why @ (Problem::Locked | Problem::Wrong)) => {
                    app.browsing.passwords.remove(&archive);
                    app.unreadable(&then, why.text());
                    app.put_back(&then);
                    let said = (why == Problem::Wrong).then(|| why.text());
                    app.ask_password(archive, then, said.unwrap_or_default());
                }
                Err(why) => {
                    app.put_back(&then);
                    if !app.unreadable(&then, why.text()) {
                        app.fail(&tr!("It can't be extracted"), why.text());
                    }
                }
            });
        });
    }

    /// Says in the tab that was to show the archive why it doesn't.
    fn unreadable(&mut self, then: &Then, why: String) -> bool {
        let Then::Show(id) = then else { return false };
        if let Some(n) = self.tabs.iter().position(|t| t.id == *id) {
            let tab = &mut self.tabs[n];
            tab.loading = false;
            tab.entries.clear();
            tab.problem = why;
            self.arrange(n);
        }
        true
    }

    fn proceed(
        &mut self,
        archive: PathBuf,
        read: (u64, i64, Arc<Listing>),
        then: Then,
        cx: &mut Cx,
    ) {
        let listing = Arc::clone(&read.2);
        self.browsing.listings.insert(archive.clone(), read);
        match then {
            Then::Show(id) => {
                let Some(n) = self.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                let tab = &mut self.tabs[n];
                let Where::Archive(shown, inside) = &tab.at else {
                    return;
                };
                if *shown != archive {
                    return;
                }
                tab.entries = entries(&archive, inside, &listing);
                tab.loading = false;
                tab.problem.clear();
                tab.trashed.clear();
                tab.space = None;
                self.arrange(n);
            }
            // Let go of before it was known what is inside, such as to type the password.
            Then::Take(_, Use::Drag) if !self.taking() => {}
            Then::Take(names, what) => self.take(archive, names, what),
            Then::Extract(mut plan) => {
                let to = plan.to.as_ref().map(|to| {
                    if plan.each {
                        to.join(archive::stem(&archive))
                    } else {
                        to.clone()
                    }
                });
                if let Some(to) = to.as_ref().filter(|to| to.is_dir()) {
                    let mut names: Vec<String> =
                        listing.children("").map(|i| i.path.clone()).collect();
                    if matches!(archive::kind(&archive), Some(Type::Single(_))) {
                        names.push(archive::stem(&archive));
                    }
                    let taken = names.iter().map(|name| to.join(name));
                    plan.taken.extend(taken.filter(|p| paths::exists(p)));
                }
                plan.ready.push(Unpack {
                    password: self.browsing.passwords.get(&archive).cloned(),
                    archive,
                    to,
                });
                self.extract(plan, cx);
            }
        }
    }

    /// Looks at the next archive of the plan, or carries it out.
    fn extract(&mut self, mut plan: Plan, _cx: &mut Cx) {
        if !plan.archives.is_empty() {
            let next = plan.archives.remove(0);
            return self.unlocked(next, Then::Extract(plan));
        }
        if plan.taken.is_empty() {
            self.run_extract(plan, Clash::KeepBoth);
        } else {
            let to = plan.to.clone().unwrap_or_default();
            let taken = std::mem::take(&mut plan.taken);
            self.ask_extract_clash(plan, &to, &taken);
        }
    }

    pub(super) fn run_extract(&mut self, plan: Plan, clash: Clash) {
        let shown = plan.to.clone().filter(|_| plan.show);
        let op = Op::Extract(plan.ready, clash);
        self.run_op_then(op, move |app, cx, made| {
            let Some(folder) = shown else { return };
            if app.desk.is_some() {
                return app.act(Act::Window(folder), cx);
            }
            app.go(Where::Folder(folder.clone()), cx);
            let inside = made.iter().filter(|p| p.parent() == Some(&folder));
            app.here_mut().select = inside.cloned().collect();
        });
    }

    /// Unpacks entries to a private place and does `what` with them.
    fn take(&mut self, archive: PathBuf, names: Vec<String>, what: Use) {
        let password = self.browsing.passwords.get(&archive).cloned();
        let id = self.next;
        self.next += 1;
        let progress = Arc::new(Progress::default());
        let items = ops::items(names.len());
        self.running.push(Running {
            id,
            title: match what {
                Use::Copy => tr!("Copying {items}", items = items),
                Use::Drag => tr!("Taking out {items}", items = items),
                _ => tr!("Opening {items}", items = items),
            },
            progress: Arc::clone(&progress),
            since: Instant::now(),
        });
        if what == Use::Drag {
            self.unpacking(Arc::clone(&progress));
        }
        self.work.run(move |reply| {
            let result = archive::unpack_temp(&archive, &names, password.as_ref(), &progress);
            let result = result.and_then(|files| {
                if what == Use::Copy {
                    let clip = clipboard::Clip {
                        cut: false,
                        files: files.clone(),
                    };
                    clipboard::set(&clip).map_err(Problem::Failed)?;
                } else if what != Use::Drag {
                    // Changes would be lost, and a shortcut must not start unasked.
                    for file in files.iter().filter(|f| f.is_file()) {
                        use std::os::unix::fs::PermissionsExt;
                        let access = std::fs::Permissions::from_mode(0o400);
                        let _ = std::fs::set_permissions(file, access);
                    }
                }
                Ok(files)
            });
            reply.send(move |app, cx| {
                app.running.retain(|r| r.id != id);
                match result {
                    Ok(files) => match what {
                        Use::Open => app.open(files, cx),
                        Use::Preview => {
                            for file in files {
                                app.attempt(tr!("No preview opened"), move || apps::preview(&file));
                            }
                        }
                        Use::Copy => {}
                        Use::Drag => app.unpacked(files, &progress),
                    },
                    Err(Problem::Stopped) => {
                        app.drag.take_if(|d| d.waits());
                    }
                    Err(why) => app.fail(&tr!("It couldn't be taken out"), why.text()),
                }
            });
        });
    }

    /// Lets go of files that can't be dragged out of the archive.
    fn put_back(&mut self, then: &Then) {
        if matches!(then, Then::Take(_, Use::Drag)) {
            self.drag = None;
            self.landing = None;
        }
    }

    /// Starts to unpack files that the mouse drags out of the open archive.
    pub(super) fn take_out(&mut self, files: &[PathBuf]) {
        if let Some((archive, _)) = self.in_archive() {
            let names = self.names(files);
            self.unlocked(archive, Then::Take(names, Use::Drag));
        }
    }

    /// The names in the archive of `paths` as the list has them.
    fn names(&self, paths: &[PathBuf]) -> Vec<String> {
        let Some((archive, _)) = self.in_archive() else {
            return Vec::new();
        };
        paths
            .iter()
            .filter_map(|p| Some(p.strip_prefix(&archive).ok()?.to_str()?.to_owned()))
            .collect()
    }

    /// Takes an act while an archive is open, where nothing can be changed, and gives back the
    /// acts that work as anywhere else.
    pub(super) fn archive_act(&mut self, act: Act, cx: &mut Cx) -> Option<Act> {
        let Some((archive, inside)) = self.in_archive() else {
            return Some(act);
        };
        let chosen = self.names(&self.here().chosen_paths());
        match act {
            Act::Open(files) => {
                let dir = |p: &PathBuf| self.here().entries.iter().any(|e| e.dir && e.path == *p);
                let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(dir);
                if !files.is_empty() {
                    let names = self.names(&files);
                    self.unlocked(archive, Then::Take(names, Use::Open));
                } else if let Some(name) = self.names(&dirs).into_iter().next() {
                    self.go(Where::Archive(archive, name), cx);
                }
            }
            Act::Show(path) => {
                let names = self.names(&[path]);
                self.unlocked(archive, Then::Take(names, Use::Preview));
            }
            Act::Copy if !chosen.is_empty() => {
                self.unlocked(archive, Then::Take(chosen, Use::Copy));
            }
            Act::Extract => self.extract(Plan::new(vec![archive], None, false), cx),
            Act::ExtractAll => self.ask_extract(vec![archive]),
            Act::Up => {
                let left = inner(&archive, &inside);
                let to = if inside.is_empty() {
                    let folder = archive.parent().unwrap_or(Path::new("/"));
                    Where::Folder(folder.to_owned())
                } else {
                    let above = inside.rsplit_once('/').map_or("", |(above, _)| above);
                    Where::Archive(archive.clone(), above.to_owned())
                };
                self.go(to, cx);
                self.here_mut().select = vec![left];
            }
            Act::Copy
            | Act::Cut
            | Act::Paste(_)
            | Act::PasteLink(_)
            | Act::Duplicate
            | Act::Rename
            | Act::Trash
            | Act::Delete
            | Act::Restore
            | Act::NewFolder
            | Act::NewFile
            | Act::Compress
            | Act::Properties(_)
            | Act::OpenWith(_)
            | Act::Tab(_)
            | Act::Terminal(_)
            | Act::Bookmark(_)
            | Act::CopyPath => {}
            act => return Some(act),
        }
        None
    }

    /// *Extract all* and *Extract here* of the selected archives.
    pub(super) fn extract_chosen(&mut self, all: bool, cx: &mut Cx) {
        let chosen = self.here().chosen_paths();
        if chosen.is_empty() {
            return;
        }
        if all {
            self.ask_extract(chosen);
        } else {
            self.extract(Plan::new(chosen, None, false), cx);
        }
    }

    /// Whether *Extract all* fits what the window shows.
    pub(super) fn offers_extract(&self) -> bool {
        if self.picker.is_some() {
            return false;
        }
        let tab = self.here();
        match tab.at {
            Where::Archive(..) => !tab.loading && tab.problem.is_empty(),
            Where::Folder(_) => {
                tab.chosen().next().is_some() && tab.chosen().all(|e| e.kind == Kind::Archive)
            }
            Where::Trash => false,
        }
    }

    pub(super) fn extract_button(&mut self) -> Option<Element> {
        if !self.offers_extract() {
            return None;
        }
        let button = btn(&tr!("Extract all"), Variant::Outline, Size::Sm)
            .id("files-extract-all")
            .shrink(0.0);
        if button.clicked() {
            self.acts.push(Act::ExtractAll);
        }
        Some(button)
    }

    /// The menus inside an archive, with `None` between groups.
    pub(super) fn archive_menu(&self, menu: &Menu) -> Option<Vec<Option<MenuLine>>> {
        self.in_archive()?;
        let extract = Some(("extract-all", tr!("Extract all…"), "", Act::ExtractAll));
        match menu {
            Menu::Files => {
                let paths = self.here().chosen_paths();
                let first = self.here().chosen().next()?;
                let mut lines = vec![Some((
                    "open",
                    tr!("Open"),
                    "Enter",
                    Act::Open(paths.clone()),
                ))];
                if paths.len() == 1
                    && !first.dir
                    && tess_preview::kind::Kind::of(&first.name).is_some()
                {
                    let show = Act::Show(first.path.clone());
                    lines.push(Some(("show", tr!("Open in Preview"), "", show)));
                }
                lines.extend([
                    None,
                    Some(("copy", tr!("Copy"), "Ctrl+C", Act::Copy)),
                    None,
                    extract,
                ]);
                Some(lines)
            }
            Menu::Folder => Some(vec![
                Some((
                    "select-all",
                    tr!("Select everything"),
                    "Ctrl+A",
                    Act::SelectAll,
                )),
                Some(("invert", tr!("Invert the selection"), "Ctrl+I", Act::Invert)),
                None,
                extract,
            ]),
            _ => None,
        }
    }

    pub(super) fn ask_password(&mut self, archive: PathBuf, then: Then, why: String) {
        let field = TextField::default().with_secret();
        let focus = Some(field.id());
        let dialog = Dialog::Password {
            archive,
            field,
            then: Some(Box::new(then)),
            busy: false,
            problem: why,
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn password_card(&mut self, dialog: &mut Dialog, open: &mut bool) -> Element {
        let Dialog::Password {
            archive,
            field,
            then,
            busy,
            problem: why,
        } = dialog
        else {
            return column();
        };
        let (input, entered) = secret(&tr!("Password"), field);
        let ready = !*busy && !field.text.is_empty();
        let word = if *busy { tr!("Checking") } else { tr!("Open") };
        let (footer, told) = buttons(&word, Variant::Primary, ready);
        if told.yes || entered && ready {
            *busy = true;
            why.clear();
            self.try_password(archive.clone(), Secret(field.text.clone()));
        }
        *open &= !told.no && then.is_some();
        let body = column().gap(8.0).child(input).children(problem(why));
        let name = archive.file_name().unwrap_or_default().to_string_lossy();
        let title = tr!("Password for {name}", name = name);
        dialog_card(&title, &tr!("This archive is locked."), body, footer)
    }

    fn try_password(&self, archive: PathBuf, password: Secret) {
        self.work.run(move |reply| {
            let result = read(&archive, Some(&password), None).and_then(|read| {
                archive::check(&archive, &read.2, &password)?;
                Ok(read)
            });
            reply.send(move |app, cx| {
                let Some(Dialog::Password {
                    archive: asked,
                    then,
                    busy,
                    problem,
                    ..
                }) = &mut app.dialog
                else {
                    return;
                };
                if *asked != archive {
                    return;
                }
                match result {
                    Ok(read) => {
                        let then = then.take();
                        app.dialog = None;
                        cx.blur();
                        app.browsing.passwords.insert(archive.clone(), password);
                        if let Some(then) = then {
                            app.proceed(archive, read, *then, cx);
                        }
                    }
                    Err(why) => {
                        *busy = false;
                        *problem = why.text();
                    }
                }
            });
        });
    }

    pub(super) fn ask_extract(&mut self, archives: Vec<PathBuf>) {
        let Some(first) = archives.first() else {
            return;
        };
        // One that was itself taken out of an archive lies where nothing is kept.
        let beside = match first.parent() {
            Some(folder) if !archive::is_temp(first) => folder.to_owned(),
            _ => paths::home(),
        };
        let to = if archives.len() > 1 {
            beside
        } else {
            let to = beside.join(archive::stem(first));
            if to.is_file() { paths::free(&to) } else { to }
        };
        let dest = TextField::new(paths::short(&to));
        let focus = Some(dest.id());
        let dialog = Dialog::ExtractAll {
            archives,
            dest,
            show: true,
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn extract_card(
        &mut self,
        dialog: &mut Dialog,
        open: &mut bool,
        cx: &mut Cx,
    ) -> Element {
        let Dialog::ExtractAll {
            archives,
            dest,
            show,
        } = dialog
        else {
            return column();
        };
        let (field, entered) = named(&tr!("Extract to"), dest);
        let browse = btn(&tr!("Browse…"), Variant::Outline, Size::Md).id("files-extract-browse");
        let from = archives
            .first()
            .and_then(|a| a.parent())
            .map_or_else(paths::home, Path::to_owned);
        let text = dest.text.trim().to_owned();
        let to = paths::typed(&text, &from);
        if browse.clicked() {
            self.browse_for(&to);
        }
        let bad = text
            .is_empty()
            .then(|| tr!("Enter a folder."))
            .or_else(|| to.is_file().then(|| tr!("A file has that name.")));
        let (footer, told) = buttons(&tr!("Extract"), Variant::Primary, bad.is_none());
        if told.yes || entered && bad.is_none() {
            *open = false;
            let plan = Plan::new(archives.clone(), Some(to), *show);
            self.extract(plan, cx);
        }
        *open &= !told.no;
        let body = column()
            .gap(10.0)
            .child(
                row()
                    .gap(8.0)
                    .align(Align::End)
                    .child(field.grow(1.0).min_width(0.0))
                    .child(browse),
            )
            .child(checkbox(&tr!("Show the extracted files when done"), show))
            .children(bad.as_deref().and_then(problem));
        let count = archives.len();
        let text = if count > 1 {
            tr!("Each goes into a folder of its own in it.")
        } else {
            String::new()
        };
        dialog_card(&tr!("Extract all"), &text, body, footer)
    }

    /// Lets the owner choose a folder in a picker.
    fn browse_for(&self, at: &Path) {
        let folder = at.ancestors().find(|p| p.is_dir());
        let request = Request {
            pick: Pick::Folder,
            title: tr!("Extract to"),
            folder: folder.map_or_else(String::new, |f| f.display().to_string()),
            ..Request::default()
        };
        self.work.run(move |reply| {
            let picked = picker::pick_file(&request);
            reply.send(move |app, _| match picked {
                Ok(Some(folder)) => {
                    if let Some(Dialog::ExtractAll { dest, .. }) = &mut app.dialog {
                        dest.set_text(paths::short(&folder));
                    }
                }
                Ok(None) => {}
                Err(why) => app.fail(&tr!("It didn't open"), why),
            });
        });
    }
}
