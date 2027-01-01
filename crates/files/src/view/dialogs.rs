//! What the window asks: names, whether to replace or delete, which program, a password. Each is
//! kept in [`Dialog`] while it is open.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use g1::Mutex;
use g1::ui::{Align, Cx, Element, ElementId, Key, TextField, column, div, label, row, scroll_y};
use g1::uic::{
    Size, Tone, Variant, btn, checkbox, current_theme, dialog_card, modal_backdrop, muted,
    progress_bar, radio_group, search_input, segmented, text_field, tr,
};

use super::archive::{Plan, Then};
use super::bars::{fact, info};
use super::{Files, Setup, Where, folder_name, follow_index, selection, transfer_op};
use crate::apps::{self, App};
use crate::archive::Secret;
use crate::drives::{self, Drive};
use crate::entry::{self, Entry};
use crate::ops::{self, Clash, Format, Op, items};
use crate::shares::{self, Login};
use crate::{engine, index, paths, sys, trash};

pub(crate) enum Dialog {
    Rename {
        from: PathBuf,
        name: TextField,
        /// Kept apart, so that typing a new name leaves the kind of file alone.
        ext: Option<TextField>,
    },
    New {
        dir: PathBuf,
        folder: bool,
        name: TextField,
    },
    Compress {
        dir: PathBuf,
        files: Vec<PathBuf>,
        name: TextField,
        format: usize,
        password: TextField,
    },
    ExtractAll {
        archives: Vec<PathBuf>,
        dest: TextField,
        show: bool,
    },
    /// Of a locked archive.
    Password {
        archive: PathBuf,
        field: TextField,
        /// Taken when the password is right.
        then: Option<Box<Then>>,
        busy: bool,
        problem: String,
    },
    Clash {
        files: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
        taken: String,
        choice: usize,
        /// What is extracted rather than copied.
        extract: Option<Box<Plan>>,
    },
    Delete {
        files: Vec<PathBuf>,
        no_trash: bool,
    },
    Empty,
    /// The window is to close while it still copies or moves.
    Close,
    Overwrite(PathBuf),
    /// A shortcut that came from elsewhere, and the program it starts.
    Launch(PathBuf, App),
    Program {
        file: PathBuf,
        mime: String,
        /// Those made for this kind of file, then all others.
        apps: Vec<App>,
        fitting: usize,
        query: TextField,
        chosen: Option<String>,
        always: bool,
    },
    Properties(Box<Facts>),
    Connect {
        address: TextField,
        user: TextField,
        password: TextField,
        ask: Ask,
    },
    Unlock {
        drive: Drive,
        password: TextField,
        ask: Ask,
    },
    Meaning {
        password: TextField,
        installed: bool,
        problem: String,
    },
}

/// A question that is sent off and may come back with a problem.
#[derive(Default)]
pub(crate) struct Ask {
    busy: bool,
    problem: String,
}

pub(crate) struct Facts {
    entry: Entry,
    mime: String,
    opens: String,
    target: Option<PathBuf>,
    space: Option<(u64, u64)>,
    program: bool,
    /// Bytes and files, as far as they are counted.
    weight: Arc<Mutex<Option<(u64, u64)>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Facts {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the buttons under a dialog were told.
pub(super) struct Told {
    pub(super) yes: bool,
    pub(super) no: bool,
}

pub(super) fn buttons(word: &str, variant: Variant, ready: bool) -> (Element, Told) {
    let no = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("files-dialog-no");
    let yes = btn(word, variant, Size::Md)
        .id("files-dialog-yes")
        .disabled(!ready);
    let told = Told {
        yes: ready && yes.clicked(),
        no: no.clicked(),
    };
    (row().gap(8.0).child(no).child(yes), told)
}

pub(super) fn problem(text: &str) -> Option<Element> {
    let danger = current_theme().palette.danger;
    (!text.is_empty()).then(|| label(text).text_size(12.5).text_color(danger))
}

pub(super) fn named(title: &str, field: &mut TextField) -> (Element, bool) {
    let input = text_field(field);
    let entered = input.submitted();
    let title = muted(title).text_size(12.0);
    (column().gap(4.0).child(title).child(input), entered)
}

/// A password field with a button that shows what was typed.
pub(super) fn secret(title: &str, field: &mut TextField) -> (Element, bool) {
    let word = if field.secret {
        tr!("Show")
    } else {
        tr!("Hide")
    };
    let show = btn(&word, Variant::Outline, Size::Md).id("files-show-password");
    if show.clicked() {
        field.secret = !field.secret;
    }
    let (input, entered) = named(title, field);
    let line = row()
        .gap(8.0)
        .align(Align::End)
        .child(input.grow(1.0).min_width(0.0))
        .child(show);
    (line, entered)
}

impl Files {
    pub(super) fn show_dialog(&mut self, dialog: Dialog, focus: Option<ElementId>) {
        self.dialog = Some(dialog);
        self.menu = None;
        self.drag = None;
        self.focus = focus;
    }

    pub(super) fn ask_name(&mut self, entry: &Entry) {
        let (stem, ext) = entry.name.split_at(entry.stem_len());
        let mut name = TextField::new(stem);
        name.select_all();
        let focus = Some(name.id());
        let dialog = Dialog::Rename {
            from: entry.path.clone(),
            name,
            ext: (!ext.is_empty()).then(|| TextField::new(ext)),
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn ask_new(&mut self, dir: PathBuf, folder: bool) {
        let first = if folder { "New folder" } else { "New file.txt" };
        let free = paths::free(&dir.join(first));
        let mut name = TextField::new(free.file_name().unwrap_or_default().to_string_lossy());
        name.select_all();
        let focus = Some(name.id());
        self.show_dialog(Dialog::New { dir, folder, name }, focus);
    }

    pub(super) fn ask_compress(&mut self, dir: PathBuf, files: Vec<PathBuf>) {
        let first = match files.as_slice() {
            [one] => {
                let name = one.file_name().unwrap_or_default().to_string_lossy();
                if one.is_dir() {
                    name.into_owned()
                } else {
                    paths::split_name(&name).0.to_owned()
                }
            }
            _ => folder_name(&dir),
        };
        let mut name = TextField::new(first);
        name.select_all();
        let focus = Some(name.id());
        let dialog = Dialog::Compress {
            dir,
            files,
            name,
            format: 0,
            password: TextField::default().with_secret(),
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn ask_clash(
        &mut self,
        files: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
        taken: &[PathBuf],
    ) {
        let name = |p: &PathBuf| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.into_owned()
        };
        let taken = match taken {
            [one] => tr!(
                "{name} is already in {folder}.",
                name = name(one),
                folder = folder_name(&to)
            ),
            many => tr!(
                "{name} and {n} more are already in {folder}.",
                name = many.first().map(name).unwrap_or_default(),
                n = many.len() - 1,
                folder = folder_name(&to)
            ),
        };
        let dialog = Dialog::Clash {
            files,
            to,
            moving,
            taken,
            choice: 0,
            extract: None,
        };
        self.show_dialog(dialog, None);
    }

    pub(super) fn ask_extract_clash(&mut self, plan: Plan, to: &Path, taken: &[PathBuf]) {
        self.ask_clash(Vec::new(), to.to_owned(), false, taken);
        if let Some(Dialog::Clash { extract, .. }) = &mut self.dialog {
            *extract = Some(Box::new(plan));
        }
    }

    pub(super) fn ask_delete(&mut self, files: Vec<PathBuf>, no_trash: bool) {
        self.show_dialog(Dialog::Delete { files, no_trash }, None);
    }

    pub(super) fn ask_empty(&mut self) {
        self.show_dialog(Dialog::Empty, None);
    }

    pub(super) fn ask_overwrite(&mut self, path: PathBuf) {
        self.show_dialog(Dialog::Overwrite(path), None);
    }

    pub(super) fn ask_launch(&mut self, path: PathBuf, app: App) {
        self.show_dialog(Dialog::Launch(path, app), None);
    }

    pub(super) fn ask_program(&mut self, file: PathBuf) {
        self.work.run(move |reply| {
            let mime = apps::mime(&file);
            let mut list = apps::for_mime(&mime);
            let fitting = list.len();
            let mut others = apps::pickable();
            others.retain(|a| !list.iter().any(|b| b.id == a.id));
            others.sort_by_key(|a| a.name.to_lowercase());
            list.extend(others);
            reply.send(move |app, _| {
                let query = TextField::default();
                let focus = Some(query.id());
                let dialog = Dialog::Program {
                    file,
                    mime,
                    chosen: list.first().filter(|_| fitting > 0).map(|a| a.id.clone()),
                    apps: list,
                    fitting,
                    query,
                    always: false,
                };
                app.show_dialog(dialog, focus);
            });
        });
    }

    pub(super) fn ask_properties(&mut self, path: PathBuf) {
        self.work.run(move |reply| {
            let entry = match Entry::read(&path) {
                Ok(entry) => entry,
                Err(why) => {
                    let why = ops::plain(&why);
                    reply.send(move |app, _| app.fail(&tr!("It can't be read"), why));
                    return;
                }
            };
            let mime = apps::mime(&path);
            let weight = Arc::new(Mutex::new(None));
            let stop = Arc::new(AtomicBool::new(false));
            let facts = Facts {
                opens: apps::for_mime(&mime)
                    .first()
                    .map_or(tr!("No program"), |a| a.name.clone()),
                target: std::fs::read_link(&path).ok(),
                space: entry.dir.then(|| tess_disks::space(&path)).flatten(),
                program: entry.mode & 0o100 != 0,
                weight: Arc::clone(&weight),
                stop: Arc::clone(&stop),
                mime,
                entry,
            };
            let dir = facts.entry.dir;
            reply.send(move |app, _| app.show_dialog(Dialog::Properties(Box::new(facts)), None));
            if dir {
                let counted = ops::weigh(&path, &stop);
                *weight.lock() = Some(counted);
                reply.wake();
            }
        });
    }

    pub(super) fn ask_connect(&mut self) {
        let address = TextField::default().with_placeholder("smb://nas/photos");
        let focus = Some(address.id());
        let dialog = Dialog::Connect {
            address,
            user: TextField::default().with_placeholder(tr!("Empty to connect as a guest")),
            password: TextField::default().with_secret(),
            ask: Ask::default(),
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn ask_unlock(&mut self, drive: Drive) {
        let password = TextField::default().with_secret();
        let focus = Some(password.id());
        let dialog = Dialog::Unlock {
            drive,
            password,
            ask: Ask::default(),
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn ask_meaning(&mut self) {
        let password = TextField::default().with_secret();
        let installed = engine::installed();
        let focus = (!installed && !self.meaning.on).then(|| password.id());
        let dialog = Dialog::Meaning {
            password,
            installed,
            problem: String::new(),
        };
        self.show_dialog(dialog, focus);
    }

    pub(super) fn dialog_layer(&mut self, cx: &mut Cx) -> Option<Element> {
        let mut dialog = self.dialog.take()?;
        let mut open = true;
        let card = self.card(&mut dialog, &mut open, cx);
        let layer = modal_backdrop(card.id("files-dialog"), &mut open);
        if open {
            // An answer may have led to the next question.
            self.dialog.get_or_insert(dialog);
        } else {
            cx.blur();
            cx.request_redraw();
        }
        Some(layer)
    }

    fn card(&mut self, dialog: &mut Dialog, open: &mut bool, cx: &mut Cx) -> Element {
        match dialog {
            Dialog::Rename { from, name, ext } => {
                let (field, mut entered) = named(&tr!("Name"), name);
                let mut fields = row().gap(8.0).child(field.grow(1.0).min_width(0.0));
                let mut full = name.text.trim().to_owned();
                if let Some(ext) = ext {
                    let (field, also) = named(&tr!("Ending"), ext);
                    entered |= also;
                    fields = fields.child(field.width(96.0).shrink(0.0));
                    full.push_str(ext.text.trim());
                }
                let bad = paths::bad_name(&full);
                let (footer, told) = buttons(&tr!("Rename"), Variant::Primary, bad.is_none());
                if told.yes || entered && bad.is_none() {
                    *open = false;
                    if from.file_name() != Some(full.as_ref()) {
                        self.run_op(Op::Rename {
                            from: from.clone(),
                            name: full,
                        });
                    }
                }
                *open &= !told.no;
                let body = column()
                    .gap(8.0)
                    .child(fields)
                    .children(bad.as_deref().and_then(problem));
                dialog_card(&tr!("Rename"), "", body, footer)
            }
            Dialog::New { dir, folder, name } => {
                let (field, entered) = named(&tr!("Name"), name);
                let path = dir.join(name.text.trim());
                let bad = paths::bad_name(name.text.trim())
                    .or_else(|| paths::exists(&path).then_some(tr!("This name is taken.")));
                let (footer, told) = buttons(&tr!("Create"), Variant::Primary, bad.is_none());
                if told.yes || entered && bad.is_none() {
                    *open = false;
                    self.run_op(if *folder {
                        Op::NewFolder(path)
                    } else {
                        Op::NewFile(path)
                    });
                }
                *open &= !told.no;
                let title = if *folder {
                    tr!("New folder")
                } else {
                    tr!("New file")
                };
                let text = tr!("In {folder}", folder = paths::short(dir));
                let body = column()
                    .gap(8.0)
                    .child(field)
                    .children(bad.as_deref().and_then(problem));
                dialog_card(&title, &text, body, footer)
            }
            Dialog::Compress {
                dir,
                files,
                name,
                format,
                password,
            } => {
                let (field, entered) = named(&tr!("Name"), name);
                let kinds = segmented("files-format", &Format::ALL.map(Format::ext), *format);
                *format = kinds.selected().unwrap_or(*format);
                let chosen = Format::ALL[*format];
                let lock = chosen
                    .locks()
                    .then(|| secret(&tr!("Password (optional)"), password));
                let full = format!("{}{}", name.text.trim(), chosen.ext());
                let path = dir.join(&full);
                let empty = name.text.trim().is_empty();
                let bad = paths::bad_name(if empty { "" } else { &full })
                    .or_else(|| paths::exists(&path).then_some(tr!("This name is taken.")));
                let (footer, told) = buttons(&tr!("Compress"), Variant::Primary, bad.is_none());
                let also = lock.as_ref().is_some_and(|l| l.1);
                if told.yes || (entered || also) && bad.is_none() {
                    *open = false;
                    let locked = chosen.locks() && !password.text.is_empty();
                    self.run_op(Op::Compress {
                        from: files.clone(),
                        to: path,
                        password: locked.then(|| Secret(password.text.clone())),
                    });
                }
                *open &= !told.no;
                let body = column()
                    .gap(10.0)
                    .child(field)
                    .child(kinds)
                    .children(lock.map(|l| l.0))
                    .children(bad.as_deref().and_then(problem));
                let text = tr!("Packs {items} into one file.", items = items(files.len()));
                dialog_card(&tr!("Compress"), &text, body, footer)
            }
            Dialog::Clash {
                files,
                to,
                moving,
                taken,
                choice,
                extract,
            } => {
                let options = [
                    tr!("Keep both, with a number in the new name"),
                    tr!("Replace files and merge folders"),
                    tr!("Skip those"),
                ];
                let body = radio_group(
                    "files-clash",
                    &options.each_ref().map(String::as_str),
                    choice,
                );
                let word = match (&extract, *moving) {
                    (Some(_), _) => tr!("Extract"),
                    (None, true) => tr!("Move"),
                    (None, false) => tr!("Copy"),
                };
                let (footer, told) = buttons(&word, Variant::Primary, true);
                if told.yes {
                    *open = false;
                    let clash = [Clash::KeepBoth, Clash::Replace, Clash::Skip][(*choice).min(2)];
                    match extract.take() {
                        Some(plan) => self.run_extract(*plan, clash),
                        None => {
                            self.run_op(transfer_op(files.clone(), to.clone(), *moving, clash));
                        }
                    }
                }
                *open &= !told.no;
                dialog_card(&tr!("Some names are taken"), taken, body, footer)
            }
            Dialog::Delete { files, no_trash } => {
                let what = match files.as_slice() {
                    [one] => folder_name(one),
                    many => items(many.len()),
                };
                let text = if *no_trash {
                    tr!("This drive has no trash, so it can't be brought back.")
                } else {
                    tr!("It can't be brought back.")
                };
                let (footer, told) = buttons(&tr!("Delete forever"), Variant::Danger, true);
                if told.yes {
                    *open = false;
                    let mut trashed = self.here().trashed.clone();
                    trashed.retain(|t| files.contains(&t.file));
                    self.run_op(if self.here().at == Where::Trash && !trashed.is_empty() {
                        Op::Erase(trashed)
                    } else {
                        Op::Delete(files.clone())
                    });
                }
                *open &= !told.no;
                dialog_card(
                    &tr!("Delete {what} forever?", what = what),
                    &text,
                    div(),
                    footer,
                )
            }
            Dialog::Empty => {
                let (footer, told) = buttons(&tr!("Empty the trash"), Variant::Danger, true);
                if told.yes {
                    *open = false;
                    self.work.run(|reply| {
                        let all = trash::list();
                        reply.send(move |app, _| {
                            if !all.is_empty() {
                                app.run_op(Op::Erase(all));
                            }
                        });
                    });
                }
                *open &= !told.no;
                let text = tr!("Everything in it is deleted and can't be brought back.");
                dialog_card(&tr!("Empty the trash?"), &text, div(), footer)
            }
            Dialog::Close => {
                let (answers, told) = buttons(&tr!("Close when done"), Variant::Primary, true);
                let stop =
                    btn(&tr!("Stop and close"), Variant::Danger, Size::Md).id("files-dialog-stop");
                if stop.clicked() {
                    for work in &self.running {
                        work.progress.stop.store(true, Ordering::Relaxed);
                    }
                }
                self.closing = told.yes || stop.clicked();
                if told.no {
                    self.answer = Default::default();
                }
                *open = !(self.closing || told.no || self.running.is_empty());
                let doing: Vec<&str> = self.running.iter().map(|r| r.title.as_str()).collect();
                let text = tr!(
                    "{doing}. This stops when the window closes, and what is done so far stays.",
                    doing = doing.join(", ")
                );
                let footer = row().gap(8.0).child(stop).child(answers);
                dialog_card(&tr!("Close while this is under way?"), &text, div(), footer)
            }
            Dialog::Overwrite(path) => {
                let (footer, told) = buttons(&tr!("Replace"), Variant::Danger, true);
                if told.yes {
                    *open = false;
                    self.give(vec![path.clone()], cx);
                }
                *open &= !told.no;
                let title = tr!("Replace {name}?", name = folder_name(path));
                let text = tr!("A file with this name exists. What is in it is lost.");
                dialog_card(&title, &text, div(), footer)
            }
            Dialog::Launch(path, app) => {
                let (footer, told) = buttons(&tr!("Trust and start"), Variant::Primary, true);
                if told.yes {
                    *open = false;
                    let (path, app) = (path.clone(), app.clone());
                    self.attempt(tr!("It didn't start"), move || {
                        apps::trust(&path)?;
                        app.launch()
                    });
                }
                *open &= !told.no;
                let title = tr!("Start {name}?", name = app.name);
                let text = tr!("This shortcut may come from a download. It runs this command:");
                let command = label(app.command()).text_size(12.5);
                dialog_card(&title, &text, command, footer)
            }
            Dialog::Program { .. } => self.program_card(dialog, open),
            Dialog::ExtractAll { .. } => self.extract_card(dialog, open, cx),
            Dialog::Password { .. } => self.password_card(dialog, open),
            Dialog::Properties(facts) => {
                let close = btn(&tr!("Close"), Variant::Primary, Size::Md).id("files-dialog-yes");
                let enter = cx.key_presses().iter().any(|k| k.key == Key::Enter);
                *open &= !(close.clicked() || enter);
                let body = self.facts(facts);
                dialog_card(&facts.entry.name, &facts.entry.kind.title(), body, close)
            }
            Dialog::Connect {
                address,
                user,
                password,
                ask,
            } => {
                let (first, a) = named(&tr!("Address"), address);
                let (second, b) = named(&tr!("User"), user);
                let (third, c) = named(&tr!("Password"), password);
                let word = if ask.busy {
                    tr!("Connecting")
                } else {
                    tr!("Connect")
                };
                let (footer, told) = buttons(&word, Variant::Primary, !ask.busy);
                if (told.yes || a || b || c) && !ask.busy {
                    match shares::address(&address.text) {
                        Err(why) => ask.problem = why,
                        Ok(address) => {
                            ask.busy = true;
                            ask.problem.clear();
                            let login = Login {
                                user: user.text.trim().to_owned(),
                                password: password.text.clone(),
                            };
                            self.connect(address, login);
                        }
                    }
                }
                *open &= !told.no;
                let body = column()
                    .gap(10.0)
                    .child(first)
                    .child(second)
                    .child(third)
                    .children(problem(&ask.problem));
                let text = tr!("A Windows share, or a server over SFTP, FTP, WebDAV or NFS.");
                dialog_card(&tr!("Connect to a server"), &text, body, footer)
            }
            Dialog::Unlock {
                drive,
                password,
                ask,
            } => {
                let (field, entered) = named(&tr!("Passphrase"), password);
                let ready = !ask.busy && !password.text.is_empty();
                let word = if ask.busy {
                    tr!("Unlocking")
                } else {
                    tr!("Unlock")
                };
                let (footer, told) = buttons(&word, Variant::Primary, ready);
                if told.yes || entered && ready {
                    ask.busy = true;
                    ask.problem.clear();
                    let (drive, passphrase) = (drive.clone(), password.text.clone());
                    self.work.run(move |reply| {
                        let result = drives::unlock(&drive, &passphrase);
                        reply.send(move |app, cx| app.answered(result, cx));
                    });
                }
                *open &= !told.no;
                let body = column()
                    .gap(8.0)
                    .child(field)
                    .children(problem(&ask.problem));
                let title = tr!("Unlock {name}", name = drive.name);
                dialog_card(&title, &tr!("This drive is encrypted."), body, footer)
            }
            Dialog::Meaning {
                password,
                installed,
                problem: why,
            } => self.meaning_card(password, *installed, why, open),
        }
    }

    fn connect(&self, address: String, login: Login) {
        self.work.run(move |reply| {
            let result = shares::connect(&address, &login);
            let list = shares::list();
            reply.send(move |app, cx| {
                app.shares = list;
                app.answered(result, cx);
            });
        });
    }

    /// A drive or server opened, or the open dialog says why not.
    fn answered(&mut self, result: Result<PathBuf, String>, cx: &mut Cx) {
        match (result, &mut self.dialog) {
            (Ok(path), dialog) => {
                if matches!(dialog, Some(Dialog::Connect { .. } | Dialog::Unlock { .. })) {
                    *dialog = None;
                    self.go(Where::Folder(path), cx);
                }
            }
            (Err(why), Some(Dialog::Connect { ask, .. } | Dialog::Unlock { ask, .. })) => {
                ask.busy = false;
                ask.problem = why;
            }
            (Err(why), _) => self.fail(&tr!("It didn't open"), why),
        }
    }

    fn program_card(&mut self, dialog: &mut Dialog, open: &mut bool) -> Element {
        let Dialog::Program {
            file,
            mime,
            apps,
            fitting,
            query,
            chosen,
            always,
        } = dialog
        else {
            return div();
        };
        let t = current_theme();
        let search = search_input("files-program", query, "");
        let entered = search.submitted();
        let words = query.text.trim().to_lowercase();
        let mut list = scroll_y("files-programs").height(260.0).gap(2.0);
        let shown: Vec<(usize, &App)> = apps
            .iter()
            .enumerate()
            .filter(|(_, a)| a.name.to_lowercase().contains(&words))
            .collect();
        if search.changed() {
            *chosen = shown.first().map(|(_, a)| a.id.clone());
        }
        let mut twice = false;
        for (n, app) in &shown {
            let on = chosen.as_deref() == Some(app.id.as_str());
            let mut line = row()
                .id(ElementId::new(&format!("files-program-{}", app.id)))
                .height(t.dense(32.0))
                .padding_xy(10.0, 0.0)
                .gap(8.0)
                .align_center()
                .shrink(0.0)
                .rounded(t.style.radius.min(8.0))
                .hover(g1::ui::Visual::background(t.palette.field))
                .interactive()
                .child(
                    label(&app.name)
                        .text_size(13.0)
                        .text_color(t.palette.text)
                        .truncate()
                        .min_width(0.0)
                        .grow(1.0),
                );
            if *n < *fitting {
                let note = if *n == 0 { tr!("Default") } else { tr!("Fits") };
                line = line.child(muted(&note).text_size(11.5));
            }
            if on {
                line = line.background(selection(&t));
            }
            if line.clicked() {
                twice = on;
                *chosen = Some(app.id.clone());
            }
            list = list.child(line);
        }
        if shown.is_empty() {
            list = list.child(
                row()
                    .padding(12.0)
                    .child(muted(&tr!("No program has this name."))),
            );
        }
        let app = apps
            .iter()
            .find(|a| Some(&a.id) == chosen.as_ref())
            .cloned();
        let (footer, told) = buttons(&tr!("Open"), Variant::Primary, app.is_some());
        if (told.yes || entered || twice)
            && let Some(app) = app
        {
            *open = false;
            let (file, mime, always) = (file.clone(), mime.clone(), *always);
            self.attempt(tr!("It didn't open"), move || {
                if always {
                    apps::set_default(&[mime.as_str()], &app)?;
                }
                app.open(&[file])
            });
        }
        *open &= !told.no;
        let body = column().gap(10.0).child(search).child(list).child(checkbox(
            &tr!("Always use it for this kind of file"),
            always,
        ));
        dialog_card(&tr!("Open with"), &folder_name(file), body, footer)
    }

    fn facts(&mut self, facts: &mut Facts) -> Element {
        let entry = &facts.entry;
        let place = entry.path.parent().unwrap_or(Path::new("/"));
        let mut body = column()
            .gap(2.0)
            .child(fact(&tr!("In"), &paths::short(place)));
        if let Some(target) = &facts.target {
            body = body.child(fact(&tr!("Links to"), &paths::short(target)));
        }
        if entry.dir {
            let weight = *facts.weight.lock();
            let text = match weight {
                Some((bytes, files)) => {
                    tr!(
                        "{size} in {items}",
                        size = entry::size_text(bytes),
                        items = items(files as usize)
                    )
                }
                None => tr!("Counting"),
            };
            body = body.child(fact(&tr!("Holds"), &text));
        } else {
            let text = tr!(
                "{size} ({bytes} bytes)",
                size = entry::size_text(entry.size),
                bytes = entry.size
            );
            body = body
                .child(fact(&tr!("Size"), &text))
                .child(fact(&tr!("Type"), &facts.mime))
                .child(fact(&tr!("Opens with"), &facts.opens));
        }
        let when = sys::local(entry.modified);
        body = body
            .child(fact(
                &tr!("Modified"),
                &format!(
                    "{}-{:02}-{:02} {:02}:{:02}:{:02}",
                    when.year, when.month, when.day, when.hour, when.minute, when.second
                ),
            ))
            .child(fact(&tr!("Access"), &entry::mode_text(entry.mode)));
        if let Some((free, total)) = facts.space {
            let text = tr!(
                "{free} free of {total}",
                free = entry::size_text(free),
                total = entry::size_text(total)
            );
            body = body.child(fact(&tr!("Drive"), &text));
        }
        if !entry.dir {
            let run = checkbox(&tr!("Can run as a program"), &mut facts.program);
            if run.changed() {
                let (path, on, mode) = (entry.path.clone(), facts.program, entry.mode);
                self.attempt(tr!("Its access stays the same"), move || {
                    use std::os::unix::fs::PermissionsExt;
                    // Whoever can read it can also run it.
                    let bits = (mode & 0o444) >> 2;
                    let mode = if on { mode | bits } else { mode & !0o111 };
                    let access = std::fs::Permissions::from_mode(mode & 0o7777);
                    std::fs::set_permissions(&path, access).map_err(|e| ops::plain(&e))
                });
            }
            body = body.child(row().padding_xy(0.0, 6.0).child(run));
        }
        body
    }

    fn meaning_card(
        &mut self,
        password: &mut TextField,
        installed: bool,
        why: &mut String,
        open: &mut bool,
    ) -> Element {
        let title = tr!("Search by meaning");
        if let Some(setup) = self.meaning.setup.clone() {
            let close = btn(&tr!("Close"), Variant::Outline, Size::Md).id("files-dialog-no");
            let stop = btn(&tr!("Stop"), Variant::Danger, Size::Md).id("files-dialog-stop");
            if stop.clicked() {
                setup.stop.store(true, Ordering::Relaxed);
            }
            *open &= !close.clicked();
            let done = setup.done.load(Ordering::Relaxed);
            let body = if setup.installing.load(Ordering::Relaxed) {
                column()
                    .gap(8.0)
                    .child(muted(&tr!("Installing llama.cpp")))
                    .child(g1::ui::progress(None))
            } else {
                let far = done as f32 / engine::SIZE as f32;
                let text = tr!(
                    "{done} of {total}",
                    done = entry::size_text(done),
                    total = entry::size_text(engine::SIZE)
                );
                column()
                    .gap(8.0)
                    .child(progress_bar(far, Tone::Accent))
                    .child(muted(&text))
            };
            let footer = row().gap(8.0).child(close).child(stop);
            return dialog_card(&title, &tr!("Getting the model."), body, footer);
        }
        if self.meaning.on {
            return self.meaning_on(&title, open);
        }
        let mut body = column()
            .gap(10.0)
            .child(info(
                "It reads the names and text of the files in your home folder. Files that look like \
                 they hold keys or passwords are known by name only.",
            ))
            .child(info(
                "It runs on the processor and uses about 0.5 GB of memory. Nothing leaves this \
                 computer.",
            ));
        let mut entered = false;
        if !installed {
            let (field, enter) = named(&tr!("Your password, to install llama.cpp"), password);
            entered = enter;
            body = body.child(field);
        }
        body = body.children(problem(why));
        let ready = installed || !password.text.is_empty();
        let word = if engine::model().is_some() {
            tr!("Turn on")
        } else {
            tr!("Download {size}", size = entry::size_text(engine::SIZE))
        };
        let (footer, told) = buttons(&word, Variant::Primary, ready);
        *open &= !told.no;
        if ready && (told.yes || entered) {
            why.clear();
            let secret = std::mem::take(&mut password.text);
            self.set_up_meaning((!installed).then_some(secret));
        }
        let text = "Finds files by what they are about, with a small AI model: \"holiday plans\" \
                    also finds a list of hotels.";
        dialog_card(&title, text, body, footer)
    }

    fn set_up_meaning(&mut self, password: Option<String>) {
        let setup = Arc::new(Setup::default());
        setup
            .installing
            .store(password.is_some(), Ordering::Relaxed);
        self.meaning.setup = Some(Arc::clone(&setup));
        self.work.run(move |reply| {
            let get = || {
                if let Some(password) = password {
                    tess_store::pacman::install_official_with_sudo(&password, "llama-cpp")?;
                    setup.installing.store(false, Ordering::Relaxed);
                }
                engine::download(&setup.done, &setup.stop)?;
                index::turn_on()
            };
            let result = get();
            let on = result.is_ok();
            reply.send(move |app, _| {
                app.meaning.setup = None;
                match (result, &mut app.dialog) {
                    (Ok(()), _) => {
                        app.meaning.on = true;
                        let text = tr!("It gets better while it reads your files.");
                        app.toasts
                            .push(tr!("Search by meaning is on"), text, Tone::Success);
                    }
                    (
                        Err(why),
                        Some(Dialog::Meaning {
                            problem, installed, ..
                        }),
                    ) => {
                        *problem = why;
                        *installed = engine::installed();
                    }
                    (Err(why), _) => app.fail("Search by meaning stays off", why),
                }
            });
            if on {
                follow_index(reply);
            }
        });
    }

    fn meaning_on(&mut self, title: &str, open: &mut bool) -> Element {
        let status = match &self.meaning.status {
            None => tr!("The model is starting."),
            Some(s) if !s.problem.is_empty() => s.problem.clone(),
            Some(s) if !s.ready => tr!("Looking through your files."),
            Some(s) if s.waiting > 0 => {
                tr!(
                    "Knows {known} files, {waiting} to go.",
                    known = s.known,
                    waiting = s.waiting
                )
            }
            Some(s) => tr!("Knows all {n} files.", n = s.known),
        };
        let close = btn(&tr!("Close"), Variant::Primary, Size::Md).id("files-dialog-yes");
        let off = btn(&tr!("Turn off"), Variant::Outline, Size::Md).id("files-dialog-off");
        let forget =
            btn(&tr!("Turn off and delete"), Variant::Danger, Size::Md).id("files-dialog-forget");
        if off.clicked() || forget.clicked() {
            let delete = forget.clicked();
            self.meaning.on = false;
            self.meaning.status = None;
            self.attempt(tr!("Not everything was removed"), move || {
                index::turn_off(delete)
            });
            *open = false;
        }
        *open &= !close.clicked();
        let body = info(&tr!(
            "Turning it off and deleting also removes the model and what it learned."
        ));
        let footer = row().gap(8.0).child(forget).child(off).child(close);
        dialog_card(title, &status, body, footer)
    }
}
