//! The list of series, and the overview an opened series starts on.

use crate::{
    Dialog, Place, Writer,
    export::BookPage,
    master::Master,
    primary,
    series::{self, Series, page_parts},
    sidebar::ICONS,
};
use g1::ui::{Cx, Element, ElementId, Visual, column, label, row};
use g1::uic::{
    Size, UiIcon, Variant, badge, current_theme, heading, lead, muted, text_field, tooltip,
    ui_icon, ui_icon_button, ui_icon_muted,
};
use std::path::Path;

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
        body = body
            .child(heading("Start a new series", 3))
            .child(muted(
                "A series holds any number of stories that share one world and cast. A single book is a series too.",
            ))
            .child(row().gap(8.).align_center().child(field).child(create))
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
                        self.master = Some(master);
                    }
                    Err(e) => self.fail(format!("Cannot open the story chat: {e}")),
                }
                self.series = Some(series);
                self.place = Place::Home;
            }
            Err(e) => self.fail(e),
        }
    }

    /// Closes the series and shows the list of them.
    pub(crate) fn leave(&mut self) {
        if !self.remember() {
            return;
        }
        self.load(String::new());
        self.name.set_text("");
        self.remote.set_text("");
        self.find.set_text("");
        self.folded.clear();
        self.master = None;
        self.book = BookPage::default();
        self.series = None;
        self.origin = None;
        self.backup = None;
        self.backup_again = false;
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
