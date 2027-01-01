//! The list of series, and the overview an opened series starts on.

use crate::{
    Dialog, Place, Writer,
    export::BookPage,
    folds::Folds,
    master::Master,
    primary,
    series::{self, Library, Series, page_parts},
    sidebar::ICONS,
};
use g1::ui::{Cx, Element, ElementId, Visual, column, label, row};
use g1::uic::{
    Size, UiIcon, Variant, badge, current_theme, heading, lead, muted, text_field, tooltip,
    ui_icon, ui_icon_button, ui_icon_muted,
};
use std::{io, path::Path, sync::mpsc};

const STEPS: [(&str, &str); 3] = [
    (
        "Say what happens",
        "You decide the plot, the people and the facts. Write them down, or talk them through in the story chat.",
    ),
    (
        "Let the AI draft it",
        "It turns your notes into a page and keeps to what your saved pages say. You can also write every word yourself.",
    ),
    (
        "Make it yours, then save",
        "Change what you like and ask for revisions. Only pages you save become part of the series.",
    ),
];

/// A wide button with an icon, a title and what it does.
fn choice(id: &str, icon: UiIcon, title: &str, text: &str) -> Element {
    let t = current_theme();
    let mut words = column()
        .grow(1.)
        .gap(2.)
        .child(label(title).text_size(14.).medium().truncate());
    if !text.is_empty() {
        words = words.child(muted(text).text_size(12.5));
    }
    row()
        .id(ElementId::new(id))
        .padding_xy(14., 11.)
        .gap(14.)
        .align_center()
        .rounded(t.style.panel_radius.min(12.))
        .background(t.surface_fill())
        .border(t.style.border_width.max(1.), t.palette.line)
        .hover(Visual::background(t.palette.field))
        .focusable()
        .child(ui_icon(icon, 19.))
        .child(words)
        .child(ui_icon_muted(UiIcon::ChevronRight, 15.))
}

fn steps() -> Element {
    let mut list = column().gap(12.).child(heading("How it works", 3));
    for (i, (title, text)) in STEPS.iter().enumerate() {
        list = list.child(
            row()
                .gap(12.)
                .child(badge(&(i + 1).to_string(), g1::uic::Tone::Accent))
                .child(
                    column()
                        .grow(1.)
                        .gap(2.)
                        .child(label(*title).text_size(13.5).medium())
                        .child(muted(text).text_size(12.5)),
                ),
        );
    }
    list
}

fn page(content: Element) -> Element {
    column()
        .align_center()
        .padding_xy(32., 36.)
        .child(content.full_width().max_width(680.).gap(12.))
}

fn names(home: &Path) -> Vec<String> {
    let mut names = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join(".git/fiction-writer").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// How many pages were added, changed or deleted.
fn changed(old: &Library, new: &Library) -> usize {
    let gone = old.keys().filter(|key| !new.contains_key(*key)).count();
    gone + new
        .iter()
        .filter(|(key, text)| old.get(*key) != Some(text))
        .count()
}

impl Writer {
    pub(crate) fn library(&mut self, cx: &mut Cx) -> Element {
        let mut open = None;
        let names = names(&self.home);
        let mut body = column().child(heading("Fiction Writer", 1)).child(lead(
            "Write stories with an AI that follows your direction.",
        ));
        if !names.is_empty() {
            body = body.child(heading("Your series", 3));
            for name in names {
                let item = choice(&format!("series-{name}"), UiIcon::BookOpen, &name, "");
                if item.clicked() {
                    open = Some(name.clone());
                }
                let id = format!("delete-{name}");
                let delete = ui_icon_button(&id, UiIcon::Trash, Variant::Ghost, Size::Sm)
                    .id(ElementId::new(&id));
                if delete.clicked() {
                    self.deleting.clone_from(&name);
                    self.dialog = Some(Dialog::Delete);
                    cx.request_redraw();
                }
                let delete = tooltip(&format!("{id}-tip"), "Delete series", "", delete);
                body = body.child(
                    row()
                        .gap(8.)
                        .align_center()
                        .child(item.grow(1.))
                        .child(delete),
                );
            }
        }
        let field = text_field(&mut self.name).grow(1.);
        let create = primary("Create series").id("create-series");
        if create.clicked() || field.submitted() {
            open = Some(self.name.text.trim().to_owned());
        }
        let import = choice(
            "import-series",
            UiIcon::Download,
            "Import a series",
            "Continue on this device with a series that another one backs up to a Git repository.",
        );
        if import.clicked() {
            self.ask_import();
            cx.request_redraw();
        }
        body = body
            .child(heading("Start a new series", 3))
            .child(muted(
                "A series holds any number of stories that share one world and cast. A single book is a series too.",
            ))
            .child(row().gap(8.).align_center().child(field).child(create))
            .child(import)
            .child(
                muted(&format!(
                    "Everything is saved as Markdown in {}.",
                    self.home.display()
                ))
                .text_size(12.),
            )
            .child(column().height(8.))
            .child(steps());
        if let Some(name) = open {
            if name.is_empty() {
                self.fail("Give your series a name first.");
                cx.focus(self.name.id());
            } else {
                self.open(&name);
            }
            cx.request_redraw();
        }
        page(body)
    }

    pub(crate) fn open(&mut self, name: &str) {
        self.status.clear();
        match Series::open(&self.home, name) {
            Ok(series) => {
                self.name.set_text(name);
                self.origin = series::origin(&series.root);
                match Master::open(&self.store, name, &series.pages) {
                    Ok(master) => {
                        let (book, read) =
                            BookPage::open(master.read("Layout.txt").ok().as_deref());
                        self.book = book;
                        if let Err(e) = read {
                            self.fail(format!(
                                "Layout.txt has mistakes, so the book has the usual layout: {e}"
                            ));
                        }
                        if let Err(e) = master.tell_groups(&series.grouping) {
                            self.fail(format!("Cannot show the chat the groups: {e}"));
                        }
                        self.master = Some(master);
                    }
                    Err(e) => self.fail(format!("Cannot open the story chat: {e}")),
                }
                self.folds = Folds::open(&self.store, name);
                self.series = Some(series);
                self.share_art();
                self.place = Place::Home;
                self.look_for_pages = true;
            }
            Err(e) => self.fail(e),
        }
    }

    /// Downloads a series in the background.
    pub(crate) fn import(&mut self, cx: &Cx, name: String, url: String) {
        let (tx, rx) = mpsc::channel();
        let (wake, home) = (cx.waker(), self.home.clone());
        self.importing = Some((name.clone(), rx));
        std::thread::spawn(move || {
            let _ = tx.send(series::import(&home, &name, &url));
            wake.wake();
        });
    }

    pub(crate) fn poll_import(&mut self) {
        let Some((_, job)) = &self.importing else {
            return;
        };
        let result = match job.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(io::Error::other("The import stopped.")),
            Ok(result) => result,
        };
        let Some((name, _)) = self.importing.take() else {
            return;
        };
        let asking = matches!(self.dialog, Some(Dialog::Import));
        match result {
            Ok(()) => {
                if asking {
                    self.dialog = None;
                }
                self.remote.set_text("");
                if self.series.is_none() && !self.closing {
                    self.open(&name);
                }
                if !self.failed || self.status.is_empty() {
                    self.say(format!("“{name}” is on this device now."));
                }
            }
            Err(e) if asking => self.problem = format!("Cannot import the series: {e}"),
            Err(e) => self.fail(format!("Cannot import “{name}”: {e}")),
        }
    }

    /// Brings in the pages that a backup found, and sends the result back.
    pub(crate) fn pull(&mut self, cx: &Cx) {
        if !self.remember() {
            return;
        }
        let Some(series) = &mut self.series else {
            return;
        };
        let old = series.pages.clone();
        let old_art = series.art.clone();
        let both = match series.pull() {
            Ok(both) => both,
            Err(e) => {
                self.backup_error = Some(e.to_string());
                return;
            }
        };
        let (beside, both): (Vec<String>, Vec<String>) =
            both.into_iter().partition(|key| crate::art::valid(key));
        let changed =
            changed(&old, &series.pages) + old_art.symmetric_difference(&series.art).count();
        let text = series
            .drafts
            .get(&self.key)
            .map(|draft| &draft.text)
            .or_else(|| series.pages.get(&self.key));
        let gone = text.is_none() && old.contains_key(&self.key);
        let other = text.map_or("", String::as_str) != self.draft.text;
        let shared = match &mut self.master {
            Some(master) => master
                .bring(&series.pages)
                .and_then(|()| master.tell_groups(&series.grouping)),
            None => Ok(()),
        };
        self.share_art();
        if gone {
            self.load(String::new());
            if self.place == Place::Page {
                self.place = Place::Home;
            }
        } else if other {
            self.load(self.key.clone());
        }
        self.book.changed();
        if let Err(e) = shared {
            self.fail(format!("The story chat is not up to date: {e}"));
        } else if !both.is_empty() {
            let titles = both.iter().chain(&beside).collect::<Vec<_>>();
            let titles = titles
                .iter()
                .map(|key| {
                    page_parts(key).map_or_else(|| crate::art::title(key), |(_, _, title)| title)
                })
                .collect::<Vec<_>>();
            self.fail(format!(
                "Also changed on another device: {}. The series has the text from there, and yours is kept as unsaved text. Changes on the page shows the difference. Save yours to use it instead.",
                titles.join(", ")
            ));
        } else if !beside.is_empty() {
            let titles = beside.iter().map(|key| crate::art::title(key));
            self.fail(format!(
                "Also changed on another device: pictures or models. The series uses the ones from there, and yours are kept in Art as: {}.",
                titles.collect::<Vec<_>>().join(", ")
            ));
        } else if changed > 0 {
            self.say(format!(
                "Brought in {changed} {} from another device.",
                if changed == 1 { "change" } else { "changes" }
            ));
        }
        self.back_up(cx);
    }

    /// Closes the series and shows the list of them.
    pub(crate) fn leave(&mut self) {
        if !self.remember() {
            return;
        }
        self.load(String::new());
        self.reading = None;
        self.tabs.clear();
        self.formatted.clear();
        self.art.close(None);
        self.art_key.clear();
        self.name.set_text("");
        self.remote.set_text("");
        self.find.set_text("");
        self.folds = Folds::default();
        self.revealed.clear();
        self.master = None;
        self.book = BookPage::default();
        self.series = None;
        self.origin = None;
        self.backup = None;
        self.backup_again = false;
        self.behind = false;
        self.look_for_pages = false;
        self.backup_error = None;
        self.place = Place::Home;
    }

    pub(crate) fn overview(&mut self, cx: &mut Cx) -> Element {
        let Some(series) = &self.series else {
            return column();
        };
        let empty = series.pages.is_empty() && series.drafts.is_empty();
        let mut body = column().child(heading(&self.name.text, 1));
        if empty {
            body = body
                .child(lead("Your series is ready. This is how you fill it."))
                .child(steps())
                .child(column().height(8.));
        }
        let mut open = None;
        if !series.drafts.is_empty() {
            body = body.child(heading("Pick up where you left off", 3));
            for key in series.keys() {
                if !series.drafts.contains_key(key) {
                    continue;
                }
                let Some((mode, story, title)) = page_parts(key) else {
                    continue;
                };
                let item = choice(
                    &format!("resume-{key}"),
                    ICONS[mode],
                    title,
                    &series::place(mode, story),
                );
                if item.clicked() {
                    open = Some(key.clone());
                }
                body = body.child(item);
            }
        }
        body = body.child(heading("What do you want to do?", 3));
        let chat = choice(
            "do-chat",
            UiIcon::MessageSquare,
            "Talk about your story",
            "Work out ideas with an AI that knows your saved pages. It can propose pages while you talk.",
        );
        if chat.clicked() {
            self.place = Place::Chat;
            cx.request_redraw();
        }
        body = body.child(chat);
        let mut new = None;
        for (mode, title, text) in [
            (
                0,
                "Write a chapter",
                "Describe what happens and get prose, or write it yourself.",
            ),
            (
                1,
                "Describe the world",
                "Places, rules and history that every story shares.",
            ),
            (
                2,
                "Add a character",
                "Who they are, how they talk and what they want.",
            ),
            (
                3,
                "Make a plan",
                "An outline for one story or the whole series.",
            ),
        ] {
            let item = choice(&format!("do-{mode}"), ICONS[mode], title, text);
            if item.clicked() {
                new = Some(mode);
            }
            body = body.child(item);
        }
        let export = choice(
            "do-book",
            UiIcon::BookOpen,
            "Make a book",
            "Choose the page, margins and type, and export a light or dark PDF or an EPUB.",
        );
        if export.clicked() {
            self.place = Place::Book;
            cx.request_redraw();
        }
        body = body.child(export);
        if let Some(mode) = new {
            self.ask_new(mode, "");
            cx.request_redraw();
        }
        if let Some(key) = open {
            self.select(key);
            cx.request_redraw();
        }
        page(body)
    }
}
