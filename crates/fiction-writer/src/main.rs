//! Fiction Writer keeps the director's working draft separate from approved series pages.

mod agents;
mod art;
mod book;
mod changes;
mod dialogs;
mod diff;
mod epub;
mod export;
mod folds;
mod gallery;
mod groups;
mod home;
mod layout;
mod links;
mod master;
mod models;
mod numbers;
mod pdf;
mod permission;
mod pinned;
mod progress;
mod series;
mod sidebar;
mod studio;
mod tabs;
mod working;

use agents::{PROVIDERS, Task};
use g1::doc::{Document, DocumentView, Look};
use g1::ui::{
    AppOptions, Color, Cx, Element, Key, LinuxOptions, TextField, View, WindowOptions, column,
    label, row, scroll_y, spacer,
};
use g1::uic::{
    Size, TextArea, Tone, Variant, accordion, app_shell, badge, banner, btn, checkbox,
    current_theme, field, heading, markdown, muted, ornate, segmented, text_area, tone_surface,
    tone_text,
};
use progress::Progress;
use series::{Series, page_parts};
use std::{
    collections::BTreeMap,
    fmt::Display,
    io::{self, Write},
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Instant,
};
use tess_code::models::Making;
use tess_ui::Appearance;

use g1::llm::{DeJson, SerJson};
#[derive(SerJson, DeJson, Clone, PartialEq)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Draft {
    pub text: String,
    pub direction: String,
}

/// How the editor shows a page.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
enum Shown {
    /// Formatted.
    Read,
    #[default]
    Edit,
    /// What differs from the saved page.
    Changes,
}

#[derive(Clone, Copy, PartialEq)]
enum DocumentLook {
    /// What differs, as Markdown text.
    Changes,
    /// The one version there is, formatted.
    Page,
}

/// The changes of a page, and what they were made from.
struct Compared {
    look: DocumentLook,
    saved: String,
    text: String,
    css: String,
    added: usize,
    removed: usize,
    view: DocumentView,
}

impl Compared {
    /// Makes the comparison again if something it shows is different.
    fn update(
        slot: &mut Option<Self>,
        saved: &str,
        text: &str,
        css: String,
        look: DocumentLook,
        document: &dyn Fn(&str) -> Document,
    ) {
        let same = |c: &Self| c.saved == saved && c.text == text && c.css == css && c.look == look;
        if slot.as_ref().is_some_and(same) {
            return;
        }
        let (document, added, removed) = match look {
            DocumentLook::Changes => {
                let changes = diff::compare(saved, text);
                let document = Document::html(&changes.html(&css));
                (document, changes.added, changes.removed)
            }
            DocumentLook::Page => {
                let page = if text.is_empty() { saved } else { text };
                let words = |text: &str| text.split_whitespace().count();
                (document(page), words(text), words(saved))
            }
        };
        let view = match slot.take() {
            Some(mut old) if old.look == look => {
                old.view.update_document(document);
                old.view
            }
            _ => {
                let mut view = DocumentView::new(document);
                if look == DocumentLook::Page {
                    view.look = Look::Reader;
                }
                view
            }
        };
        *slot = Some(Compared {
            look,
            saved: saved.to_owned(),
            text: text.to_owned(),
            css,
            added,
            removed,
            view,
        });
    }
}

/// What the window shows of an open series.
#[derive(Default, Clone, Copy, PartialEq)]
enum Place {
    #[default]
    Home,
    Chat,
    Page,
    Book,
    Art,
}

#[derive(Clone, Copy)]
enum Dialog {
    New,
    Backup,
    Import,
    Discard,
    Delete,
    Rename,
    DeletePage,
    Picture,
    Changes(changes::Batch),
}

#[derive(Default)]
struct Writer {
    home: PathBuf,
    store: PathBuf,
    look: Appearance,
    series: Option<Series>,
    master: Option<master::Master>,
    place: Place,
    /// Whether the story chat stays beside the other pages.
    pinned: bool,
    /// Whether the pinned side shows what to ask about the page, not the chat.
    ask_beside: bool,
    name: TextField,
    find: TextField,
    book: export::BookPage,
    /// The picture or model that shows in Art, and its path in the series.
    art: tess_code::PreviewTabs,
    art_key: String,
    adding: gallery::Adding,
    folds: folds::Folds,
    /// The page that the sidebar last made visible.
    revealed: String,
    /// Whether the sidebar still has to scroll to it.
    scroll_to_page: bool,

    dialog: Option<Dialog>,
    focus_dialog: bool,
    problem: String,
    /// The series the delete dialog asks about.
    deleting: String,
    /// The page that the rename and delete dialogs ask about, or the file of the chat with changes.
    changing: String,
    changes: Vec<changes::Change>,
    menu: Option<(changes::Menu, g1::ui::Point)>,
    mode: usize,
    story: TextField,
    title: TextField,
    /// The title the new page dialog filled in.
    suggested: String,

    key: String,
    draft: TextArea,
    shown: Shown,
    /// The open pages and files of the chat, in the order of their tabs.
    tabs: Vec<tabs::Tab>,
    /// The tab that showed in the last frame, and whether the strip still has to scroll to it.
    front: Option<tabs::Tab>,
    scroll_to_front: bool,
    /// The page that shows in place of the edited one, to read only.
    reading: Option<String>,
    /// The formatted pages of the open tabs, and the text each was made from.
    formatted: BTreeMap<String, tabs::Formatted>,
    compared: Option<Compared>,
    /// What the story chat wants pages of the series to say, or nothing for one to delete.
    wants: BTreeMap<String, Option<String>>,
    /// The one of them that shows beside the chat.
    asked: Option<String>,
    reviewed: Option<Compared>,
    direction: TextArea,
    previous: Option<String>,
    feedback: String,
    editor: usize,
    writer: usize,
    models: models::Models,
    choose_ai: bool,
    /// Whether a new session looks for mistakes once a chapter is written.
    check: bool,
    /// What the writer was asked for, while it writes a chapter to check.
    to_check: Option<String>,
    /// Whether the checked chapter is a proposal beside the chat, not the text of the page.
    check_in_chat: bool,

    status: String,
    failed: bool,
    job: Option<Receiver<io::Result<String>>>,
    action: Action,
    progress: Progress,
    started: Option<Instant>,
    /// How far down the live text was when it last followed the AI.
    followed: f32,
    cancel: g1::llm::Cancel,

    origin: Option<String>,
    remote: TextField,
    /// Sends the pages, and says whether another device saved some to bring in.
    backup: Option<Receiver<io::Result<bool>>>,
    backup_again: bool,
    /// Whether there are pages to bring in, which waits for the AI to finish.
    behind: bool,
    /// Whether the series was just opened and other devices may have saved pages.
    look_for_pages: bool,
    /// The name of the series that is downloading.
    importing: Option<(String, Receiver<io::Result<()>>)>,
    backup_error: Option<String>,
    closing: bool,
}

#[derive(Default, Clone, Copy)]
enum Action {
    #[default]
    Draft,
    Chapter,
    Review,
    Check,
}

/// Turns the check after a chapter on or off.
fn check_toggle(on: &mut bool) -> Element {
    column()
        .id("check-after")
        .gap(4.)
        .child(row().child(checkbox("Check for mistakes afterwards", on)))
        .child(
            muted("A new session of the same AI looks for continuity errors and characters who act unlike themselves. It costs extra usage and changes nothing.")
                .text_size(12.),
        )
}

/// What to tell the AI, by the kind of page.
const EXAMPLES: [&str; 4] = [
    "Such as: Mara enters the bar. The bartender calls her by her sister’s name. She throws the first punch. End there. Past tense.",
    "Such as: Planet ABC is dark and full of monsters. Leave the reason for the darkness open.",
    "Such as: Mara, 34, a retired boxer. Dry humour, hates being pitied. Looks for her sister.",
    "Such as: Three acts. The sisters meet at the end of the second. The ending is still open.",
];

fn button(text: &str) -> Element {
    btn(text, Variant::Outline, Size::Sm)
}
fn primary(text: &str) -> Element {
    btn(text, Variant::Primary, Size::Sm)
}

fn document_panel(id: &str, height: f32) -> Element {
    let theme = current_theme();
    column()
        .id(id)
        .full_width()
        .height(height)
        .rounded(theme.style.panel_radius.min(12.))
        .background(theme.surface_fill())
        .backdrop_blur(theme.surface_blur())
        .clip()
}

/// The look of the changes in the colors of the theme.
fn changes_css(cx: &Cx) -> String {
    let theme = current_theme();
    let [page, text, muted, line] = [
        cx.theme().background,
        cx.theme().text,
        cx.theme().text_muted,
        theme.palette.accent,
    ]
    .map(Color::to_hex);
    let [(added, on_added), (removed, on_removed)] = [Tone::Success, Tone::Danger].map(|tone| {
        (
            tone_text(&theme, tone).to_hex(),
            tone_surface(&theme, tone).to_hex(),
        )
    });
    format!(
        "html {{ background: {page}; color: {text}; font: 16px/1.6 system-ui }}
        body {{ max-width: 720px; margin: 0 auto; padding: 24px }}
        p {{ margin: 0 0 1em; padding-left: 13px; border-left: 3px solid transparent; white-space: pre-wrap; overflow-wrap: anywhere }}
        .changed {{ border-left-color: {line} }}
        .fold {{ color: {muted}; font-size: 13px; text-align: center }}
        ins {{ color: {added}; background: {on_added} }}
        del {{ color: {removed}; background: {on_removed} }}"
    )
}

impl Writer {
    fn say(&mut self, text: impl Display) {
        self.status = text.to_string();
        self.failed = false;
    }

    fn fail(&mut self, text: impl Display) {
        self.status = text.to_string();
        self.failed = true;
    }

    fn remember(&mut self) -> bool {
        let draft = (self.dirty() || !self.direction.text.is_empty()).then(|| Draft {
            text: self.draft.text.clone(),
            direction: self.direction.text.clone(),
        });
        if let Some(series) = &mut self.series
            && let Err(e) = series.remember(&self.key, draft)
        {
            self.fail(format!("Cannot keep the draft: {e}"));
            return false;
        }
        true
    }

    fn select(&mut self, key: String) {
        if self.remember() {
            self.load(key);
            self.reading = None;
            self.revealed.clear();
            self.place = Place::Page;
        }
    }

    fn load(&mut self, key: String) {
        let Some(series) = &self.series else { return };
        let saved = series.pages.get(&key).map_or("", String::as_str);
        if let Some(draft) = series.drafts.get(&key) {
            self.draft.set_text(&draft.text);
            self.direction.set_text(&draft.direction);
        } else {
            self.draft.set_text(saved);
            self.direction.set_text("");
        }
        self.shown = if !saved.is_empty() && self.draft.text == saved {
            Shown::Read
        } else {
            Shown::Edit
        };
        self.compared = None;
        self.key = key;
        self.previous = None;
        self.feedback.clear();
        self.status.clear();
    }

    fn dirty(&self) -> bool {
        self.series
            .as_ref()
            .and_then(|s| s.pages.get(&self.key))
            .map_or("", String::as_str)
            != self.draft.text
    }

    fn start(&mut self, cx: &Cx, action: Action, task: Task) {
        let (tx, rx) = mpsc::channel();
        let wake = cx.waker();
        self.job = Some(rx);
        self.to_check = match action {
            Action::Chapter | Action::Draft if self.check => {
                let chapter = page_parts(&task.key).is_some_and(|(mode, ..)| mode == 0);
                chapter.then(|| task.direction.clone())
            }
            _ => None,
        };
        self.action = action;
        self.progress = Progress::new(cx.waker());
        self.started = Some(Instant::now());
        self.followed = 0.;
        self.status.clear();
        let (cancel, progress) = (self.cancel.clone(), self.progress.clone());
        std::thread::spawn(move || {
            let _ = tx.send(task.run(&cancel, &progress));
            wake.wake();
        });
    }

    /// Exchanges the saved pages with the owner's repository, if there is one.
    fn back_up(&mut self, cx: &Cx) {
        let Some(series) = &self.series else { return };
        if self.origin.is_none() {
            return;
        }
        if self.backup.is_some() {
            self.backup_again = true;
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (wake, root) = (cx.waker(), series.root.clone());
        self.backup = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(series::sync(&root));
            wake.wake();
        });
    }

    fn poll(&mut self, cx: &Cx) {
        if let Some(backup) = &self.backup {
            let result = match backup.try_recv() {
                Err(TryRecvError::Empty) => None,
                Err(_) => Some(Err(io::Error::other("The backup stopped."))),
                Ok(result) => Some(result),
            };
            if let Some(result) = result {
                self.backup = None;
                let again = std::mem::take(&mut self.backup_again);
                self.behind = matches!(result, Ok(true));
                self.backup_error = result.err().map(|e| e.to_string());
                if again && !self.behind {
                    self.back_up(cx);
                }
            }
        }
        if std::mem::take(&mut self.look_for_pages) {
            self.back_up(cx);
        }
        self.poll_import();
        if self.behind && self.job.is_none() {
            self.behind = false;
            self.pull(cx);
        }
        let Some(job) = &self.job else { return };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(_) => Err(io::Error::other("The worker stopped.")),
        };
        self.job = None;
        if self.cancel.is_cancelled() {
            self.cancel = g1::llm::Cancel::default();
            self.to_check = None;
            self.say(if matches!(self.action, Action::Check) {
                "Stopped the check. The chapter is as it was written."
            } else {
                "Stopped. Your text is unchanged."
            });
            return;
        }
        match result {
            Err(e) if matches!(self.action, Action::Check) => {
                self.fail(format!(
                    "The chapter is written, but the check stopped: {e}"
                ));
            }
            Err(e) => {
                self.to_check = None;
                self.fail(e);
            }
            Ok(answer) => {
                if let Some(task) = self.take_answer(answer) {
                    self.start(cx, Action::Check, task);
                }
            }
        }
    }

    /// The check of a chapter that was just written, in a session of its own.
    fn checked(&self, text: String, direction: String) -> Option<Task> {
        let series = self.series.as_ref()?;
        let mut pages = series.pages.clone();
        pages.insert(self.key.clone(), text.clone());
        Some(Task {
            editor: self.editor,
            writer: self.writer,
            picks: self.picks(),
            key: self.key.clone(),
            draft: text,
            direction,
            review: false,
            check: true,
            from_master: false,
            pages,
            prelude: series.prelude.clone(),
        })
    }

    /// Shows what a check found beside the chapter.
    fn take_check(&mut self, report: &str) {
        if agents::no_mistakes(report) {
            self.say("The chapter is written, and the check found no mistakes.");
        } else if self.check_in_chat
            && let Some(master) = &mut self.master
        {
            match master.check(&self.key, report) {
                Ok(()) => self.say("The check found something. See the check below the chapter, or under From the story chat."),
                Err(e) => self.fail(format!("Cannot show what the check found: {e}")),
            }
        } else {
            if !self.feedback.is_empty() {
                self.feedback += "\n\n";
            }
            self.feedback += report;
            self.say("The check found something. It is below your notes on the right.");
        }
    }

    /// Puts what the AI wrote where it belongs, and shows its notes beside the page, not in it. Returns
    /// the check to start, when the owner wants one.
    fn take_answer(&mut self, answer: String) -> Option<Task> {
        let brief = self.to_check.take();
        let (answer, note) = match self.action {
            Action::Review | Action::Check => (answer, String::new()),
            _ => agents::notes(&answer),
        };
        if answer.trim().is_empty() {
            self.fail(format!("The AI wrote no text. It says: {note}"));
            return None;
        }
        match self.action {
            Action::Chapter => {
                let master = self.master.as_mut()?;
                let written = master.chapter(&self.key, &answer);
                self.check_in_chat = written.is_ok();
                if written.is_ok() && brief.is_some() && !note.is_empty() {
                    // The bar shows the check next.
                    let note = format!("**Note from the writer:** {note}");
                    if let Err(e) = master.check(&self.key, &note) {
                        self.fail(format!("Cannot show the note of the writer: {e}"));
                        return None;
                    }
                }
                match written {
                    Ok(()) if !note.is_empty() => {
                        self.fail(format!("The chapter is written, with a note from the AI: {note}"));
                    }
                    Ok(()) => self.say(
                        "The chapter is written and has a tab. Read it there, then save it or open it in the editor.",
                    ),
                    Err(e) => {
                        self.previous = Some(self.draft.text.clone());
                        self.draft.set_text(&answer);
                        self.reading = None;
                        self.place = Place::Page;
                        self.fail(format!("The chapter is here because its preview failed: {e}"));
                    }
                }
            }
            Action::Draft => {
                self.check_in_chat = false;
                self.previous = Some(self.draft.text.clone());
                self.draft.set_text(&answer);
                if note.is_empty() {
                    self.say(
                        "The draft is ready. Change what you like, ask for a revision, or save it.",
                    );
                } else {
                    self.fail(
                        "The draft is ready. The AI has a note about it, below yours on the right.",
                    );
                }
                self.feedback = note;
            }
            Action::Review => {
                self.feedback = answer;
                self.say("The feedback is ready, below your notes on the right.");
                return None;
            }
            Action::Check => {
                self.take_check(&answer);
                return None;
            }
        }
        self.checked(answer, brief?)
    }

    fn discard(&mut self) {
        let Some(series) = &mut self.series else {
            return;
        };
        match series.remember(&self.key, None) {
            Ok(()) => self.load(self.key.clone()),
            Err(e) => self.fail(e),
        }
    }

    fn save(&mut self, cx: &mut Cx) {
        let Some(series) = &mut self.series else {
            return;
        };
        if let Err(e) = series.save(&self.key, &self.draft.text) {
            self.fail(e);
            return;
        }
        self.previous = None;
        self.direction.set_text("");
        self.say("Saved to your series.");
        self.book.changed();
        self.back_up(cx);
        if let (Some(master), Some(series)) = (&mut self.master, &self.series)
            && let Err(e) = master
                .bring(&series.pages)
                .and_then(|()| master.saved(&self.key, &self.draft.text))
                .and_then(|()| master.share(&self.key, &self.draft.text, true))
        {
            self.fail(format!("Saved, but the story chat is not up to date: {e}"));
        }
        cx.request_redraw();
    }

    fn discuss(&mut self, cx: &mut Cx) {
        let saved = !self.dirty()
            && self
                .series
                .as_ref()
                .is_some_and(|s| s.pages.contains_key(&self.key));
        let Some(master) = &mut self.master else {
            return;
        };
        match master.share(&self.key, &self.draft.text, saved) {
            Ok(()) => {
                if self.chat_beside() {
                    self.ask_beside = false;
                } else {
                    self.place = Place::Chat;
                }
                self.say("The chat can read this page now. Ask about it in your own words.");
                cx.request_redraw();
            }
            Err(e) => self.fail(e),
        }
    }

    fn ask(&mut self, cx: &mut Cx, review: bool) {
        if !review && self.direction.text.trim().is_empty() {
            self.fail("First write what the AI should do, in the box on the right.");
            cx.focus(self.direction.id());
        } else if let Some(series) = &self.series {
            let task = Task {
                editor: self.editor,
                writer: self.writer,
                picks: self.picks(),
                key: self.key.clone(),
                draft: self.draft.text.clone(),
                direction: self.direction.text.clone(),
                review,
                check: false,
                from_master: false,
                pages: series.pages.clone(),
                prelude: series.prelude.clone(),
            };
            let action = if review {
                Action::Review
            } else {
                Action::Draft
            };
            self.start(cx, action, task);
        }
        cx.request_redraw();
    }

    /// The panel that takes the owner's direction.
    fn assistant(&mut self, cx: &mut Cx, mode: usize, height: f32, width: f32) -> Element {
        let busy = self.job.is_some();
        let theme = current_theme();
        let written = !self.draft.text.trim().is_empty();
        let mut tools = scroll_y("direction")
            .width(width)
            .height(height)
            .shrink(0.)
            .gap(12.)
            .padding(16.)
            .rounded(theme.style.panel_radius.min(12.))
            .background(theme.surface_fill())
            .backdrop_blur(theme.surface_blur())
            .child(heading("Ask the AI", 3))
            .child(field(
                if written {
                    "What should change?"
                } else {
                    "What should this page say?"
                },
                if written { "" } else { EXAMPLES[mode] },
                text_area(&mut self.direction, 144.),
            ));
        let reviewing = busy && matches!(self.action, Action::Review);
        let draft = primary(if busy && matches!(self.action, Action::Check) {
            "Checking…"
        } else if busy && !reviewing {
            "Writing…"
        } else if written {
            "Revise page"
        } else {
            "Write a draft"
        })
        .id("ask-draft")
        .disabled(busy);
        let review = button(if reviewing {
            "Reviewing…"
        } else {
            "Get feedback"
        })
        .id("ask-review")
        .disabled(busy || !written);
        if !busy && (draft.clicked() || review.clicked()) {
            self.ask(cx, review.clicked());
        }
        tools = tools
            .child(row().gap(8.).child(draft).child(review))
            .children((mode == 0).then(|| check_toggle(&mut self.check)))
            .child(
                muted("Feedback leaves your text alone. A draft or revision replaces it, and you can undo that.")
                    .text_size(12.),
            );
        if reviewing {
            tools = tools.child(heading("Feedback", 3)).child(self.reviewing());
        } else if !self.feedback.is_empty() {
            let lines = self.feedback.lines().collect::<Vec<_>>();
            tools = tools
                .child(heading("Feedback", 3))
                .child(markdown("feedback", &lines));
        }
        let chapter = mode == 0;
        let editor = segmented("editor", &PROVIDERS, self.editor);
        let mut roles = column().gap(12.).child(field(
            if chapter { "Editor" } else { "Written by" },
            if chapter {
                "Prepares the scene and gives feedback."
            } else {
                ""
            },
            editor.clone(),
        ));
        if let Some(i) = editor.selected() {
            self.editor = i;
        }
        roles = roles.child(self.model_picker(cx, 0, self.editor));
        if chapter {
            let writer = segmented("writer", &PROVIDERS, self.writer);
            if let Some(i) = writer.selected() {
                self.writer = i;
            }
            roles = roles
                .child(field("Writer", "Writes the prose.", writer))
                .child(self.model_picker(cx, 1, self.writer))
                .children(self.prelude_note().map(|note| muted(&note).text_size(12.)));
        }
        if self.editor != 0 || (chapter && self.writer != 0) {
            roles = roles.child(
                muted("Codex, agy and Claude Code can send this page and your series to their providers.")
                    .text_size(12.),
            );
        }
        let title = if chapter && self.editor != self.writer {
            format!(
                "AI: {} and {}",
                PROVIDERS[self.editor], PROVIDERS[self.writer]
            )
        } else {
            format!("AI: {}", PROVIDERS[self.editor])
        };
        tools.child(accordion("choose-ai", &title, &mut self.choose_ai, roles))
    }

    /// What differs from the saved page, as its Markdown text.
    fn compared(&mut self, cx: &mut Cx, height: f32) -> Element {
        let saved = self
            .series
            .as_ref()
            .and_then(|s| s.pages.get(&self.key))
            .map_or("", String::as_str);
        Compared::update(
            &mut self.compared,
            saved,
            &self.draft.text,
            changes_css(cx),
            DocumentLook::Changes,
            &Document::html,
        );
        let page = document_panel("changed", height);
        match &mut self.compared {
            Some(compared) => page.child(compared.view.view(cx, "changed-page")),
            None => page,
        }
    }

    fn page(&mut self, cx: &mut Cx) -> Element {
        let (mode, story, title) = page_parts(&self.key).unwrap_or_default();
        let (title, place) = (title.to_owned(), series::place(mode, story));
        let busy = self.job.is_some();
        let dirty = self.dirty();
        let empty = self.draft.text.trim().is_empty();
        let saved = self
            .series
            .as_ref()
            .is_some_and(|s| s.pages.contains_key(&self.key));
        let (state, tone) = match (dirty, saved) {
            (true, _) => ("Unsaved", Tone::Warning),
            (false, true) => ("Saved", Tone::Success),
            (false, false) => ("New page", Tone::Neutral),
        };
        let discuss = button("Discuss in chat")
            .id("discuss")
            .disabled(busy || empty || self.master.is_none());
        let discard = button("Discard changes")
            .id("discard")
            .disabled(busy || !dirty);
        let save = primary("Save to series")
            .id("save")
            .disabled(busy || empty || !dirty);
        let keys = cx.key_presses();
        // Keys typed into the pinned chat are the chat's own.
        let pressed = self.dialog.is_none()
            && cx.focused() != g1::ui::ElementId::new("master-terminal")
            && keys
                .iter()
                .any(|k| k.key == Key::S && k.modifiers.ctrl && !k.repeat);
        if !busy {
            if save.clicked() || (pressed && dirty && !empty) {
                self.save(cx);
            } else if discard.clicked() {
                self.dialog = Some(Dialog::Discard);
                cx.request_redraw();
            } else if discuss.clicked() {
                self.discuss(cx);
            }
        }
        let changed = saved && dirty;
        if self.shown == Shown::Changes && !changed {
            self.shown = Shown::Read;
        }
        let shown = if self.shown == Shown::Read && empty {
            Shown::Edit
        } else {
            self.shown
        };
        let views: &[&str] = if changed {
            &["Read", "Edit", "Changes"]
        } else {
            &["Read", "Edit"]
        };
        let views = segmented("page-view", views, shown as usize);
        if let Some(i) = views.selected() {
            self.shown = [Shown::Read, Shown::Edit, Shown::Changes][i];
            cx.request_redraw();
        }
        let name = column()
            .grow(1.)
            .gap(2.)
            .child(heading(&title, 2).truncate())
            .child(
                row()
                    .gap(8.)
                    .align_center()
                    .child(muted(&place).truncate())
                    .child(badge(state, tone)),
            );
        // Beside the pinned chat the buttons take lines of their own.
        let narrow = self.chat_beside();
        let views = (!self.live()).then_some(views);
        let actions = [discuss, discard, save];
        let header = if narrow {
            column()
                .gap(8.)
                .child(name)
                .child(row().children(views))
                .child(row().gap(8.).children(actions))
        } else {
            row()
                .gap(8.)
                .align_center()
                .child(name)
                .children(views)
                .children(actions)
        };
        // The header, the line of words, the padding and the notice around the text.
        let around = if narrow { 252. } else { 176. };
        let around = around + self.tabs_height() + self.notice_height();
        let height = (cx.viewport().height - around).max(240.);
        let text = if self.live() {
            self.writing(cx, height)
        } else if shown == Shown::Read {
            let (key, text) = (self.key.clone(), self.draft.text.clone());
            self.formatted(cx, &key, &text, height)
        } else if shown == Shown::Changes {
            self.compared(cx, height)
        } else if busy {
            scroll_y("pending")
                .height(height)
                .padding(10.)
                .child(label(&self.draft.text).text_size(13.))
        } else {
            text_area(&mut self.draft, height)
        };
        let words = self.draft.text.split_whitespace().count();
        let about = match &self.compared {
            Some(c) if shown == Shown::Changes => format!(
                "Compared with the saved page: {} {} added, {} removed.",
                c.added,
                if c.added == 1 { "word" } else { "words" },
                c.removed
            ),
            _ if narrow => format!("{words} {}.", if words == 1 { "word" } else { "words" }),
            _ => format!(
                "{words} {}. Unsaved text is kept when you leave the page. Ctrl+S saves it to the series.",
                if words == 1 { "word" } else { "words" }
            ),
        };
        let mut foot = row()
            .height(30.)
            .gap(12.)
            .align_center()
            .child(muted(&about).text_size(12.).truncate());
        let picture = button("Add picture").id("add-picture").disabled(busy);
        if picture.clicked() {
            self.ask_picture(true, None, None);
            cx.request_redraw();
        }
        foot = foot.child(spacer()).child(picture);
        if self.previous.is_some() && !busy {
            let undo = button("Undo the AI’s change").id("undo-ai");
            if undo.clicked()
                && let Some(text) = self.previous.take()
            {
                self.draft.set_text(&text);
                self.feedback.clear();
                self.status.clear();
                cx.request_redraw();
            }
            foot = foot.child(undo);
        }
        let assistant = (!narrow).then(|| self.assistant(cx, mode, height, 340.));
        column().padding(20.).gap(12.).child(header).child(
            row()
                .gap(16.)
                .child(column().grow(1.).gap(8.).child(text).child(foot))
                .children(assistant),
        )
    }

    fn content(&mut self, cx: &mut Cx) -> Element {
        if self.series.is_none() {
            return self.library(cx);
        }
        let page = match self.place {
            Place::Home => self.overview(cx),
            Place::Chat => return self.chat(cx),
            Place::Page => match self.reading.clone() {
                Some(key) => self.reading(cx, key),
                None => self.page(cx),
            },
            Place::Book => self.book_page(cx),
            Place::Art => self.art_page(cx),
        };
        if self.chat_beside() {
            self.with_chat(cx, page)
        } else {
            page
        }
    }

    /// What is going on, or the last thing that happened.
    fn notice(&mut self, cx: &mut Cx) -> Option<Element> {
        let bar = if self.job.is_some() {
            self.working(cx)
        } else if let Some(made) = self.drawing() {
            self.drawing_bar(cx, &made)
        } else if !self.status.is_empty() {
            let close = btn("Dismiss", Variant::Ghost, Size::Sm).id("dismiss");
            let tone = if self.failed {
                Tone::Danger
            } else {
                Tone::Success
            };
            let actions = match self.exported() {
                Some(show) => row().gap(8.).child(show).child(close.clone()),
                None => close.clone(),
            };
            let bar = banner(&self.status, tone, Some(actions));
            if close.clicked() {
                self.status.clear();
                cx.request_redraw();
            }
            bar
        } else {
            return None;
        };
        Some(column().padding_xy(20., 10.).child(bar))
    }
}

impl View for Writer {
    fn on_close(&mut self) -> bool {
        let art = self.art_busy();
        art.iter().for_each(Making::stop);
        if self.job.is_some()
            || self.backup.is_some()
            || self.importing.is_some()
            || self.book.busy()
            || !art.is_empty()
        {
            if self.job.is_some() {
                self.cancel.cancel();
            } else {
                self.say("Finishing what is still going on, then closing…");
            }
            self.closing = true;
            return false;
        }
        self.remember()
    }

    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        if self.closing
            && self.job.is_none()
            && self.backup.is_none()
            && self.importing.is_none()
            && !self.book.busy()
            && self.art_busy().is_empty()
        {
            self.closing = false;
            if self.remember() {
                cx.close();
            }
        }
        if let Some(master) = &mut self.master
            && let Err(e) = master.poll(cx)
        {
            self.fail(e);
        }
        self.poll_wants();
        self.poll_book(cx);
        self.take_drop(cx);
        tess_ui::use_theme(cx, self.look.theme());
        cx.set_blur_behind(self.look.see_through());
        let sidebar = self.series.is_some().then(|| ornate(|| self.sidebar(cx)));
        let tabs = ornate(|| self.tab_strip(cx));
        let content = ornate(|| self.content(cx));
        let notice = ornate(|| self.notice(cx));
        let overlay = ornate(|| self.overlay(cx).or_else(|| self.menu_layer(cx)));
        app_shell(sidebar, tabs, content, notice, overlay).background(self.look.window_fill())
    }
}

fn main() -> Result<(), String> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if !arguments.is_empty() {
        let answer = studio::command(&arguments)?;
        let answer = answer.trim_end();
        if !answer.is_empty() {
            writeln!(io::stdout(), "{answer}").map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    tess_ui::i18n::init();
    let mut writer = Writer {
        store: PathBuf::from(std::env::var_os("HOME").ok_or("Missing home folder")?)
            .join(".local/share/tessos/fiction-writer"),
        home: PathBuf::from(std::env::var_os("HOME").ok_or("Missing home folder")?).join("Fiction"),
        look: Appearance::load(),
        pinned: pinned::load(
            &PathBuf::from(std::env::var_os("HOME").ok_or("Missing home folder")?)
                .join(".local/share/tessos/fiction-writer"),
        ),
        remote: TextField::default().with_placeholder("git@github.com:you/series.git"),
        name: TextField::default().with_placeholder("Name of your series"),
        story: TextField::default().with_placeholder("Name of the story"),
        title: TextField::default(),
        find: TextField::default().with_placeholder("Find a page"),
        direction: TextArea::default().with_placeholder("In your own words…"),
        draft: TextArea::default()
            .with_placeholder("Write here, or ask the AI for a draft on the right."),
        ..Default::default()
    };
    g1::ui::run(
        &mut writer,
        AppOptions {
            window: WindowOptions {
                title: "Fiction Writer".into(),
                size: (1280, 820),
                min_size: Some((1100, 640)),
                transparent: true,
                linux: LinuxOptions {
                    app_id: "tess-fiction-writer".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{ElementId, InputEvent, MouseButton, Point, Rect, Size as Dimensions, Theme, Ui};
    use std::{fs, process::Command};

    #[test]
    fn approved_series_and_private_work_survive_reopening() -> io::Result<()> {
        let home = std::env::temp_dir().join(format!("writer-test-{}", std::process::id()));
        fs::create_dir(&home)?;
        let result = exercise(home.clone());
        fs::remove_dir_all(&home)?;
        result
    }

    fn exercise(home: PathBuf) -> io::Result<()> {
        let mut series = Series::open(&home, "Night")?;
        assert!(Series::open(&home, "Night").is_err());
        let chapter = series::page(0, "One", "01")?;
        let other = series::page(0, "Two", "01")?;
        let planet = series::page(1, "", "ABC")?;
        series.save(&planet, "Dark")?;
        series.save(&chapter, "First")?;
        series.save(&other, "Second")?;
        series.save(&chapter, "Revised")?;
        series.save(&chapter, "Revised")?;
        let count = Command::new("git")
            .current_dir(&series.root)
            .args(["rev-list", "--count", "HEAD"])
            .output()?;
        assert_eq!(String::from_utf8_lossy(&count.stdout).trim(), "4");
        let mut app = Writer {
            series: Some(series),
            home: home.clone(),
            ..Default::default()
        };
        app.select(chapter.clone());
        assert_eq!(app.shown, Shown::Read, "a saved page opens formatted");
        app.shown = Shown::Edit;
        app.draft.set_text("Unapproved");
        app.direction.set_text("Keep it short");
        let mut ui = Ui::new(Theme::dark());
        for preset in g1::uic::ThemePreset::ALL {
            app.look.preset = preset;
            ui.frame(&mut app, Dimensions::new(1280., 820.), 1., 1. / 60.);
            let manuscript = ui.rect_of(app.draft.id()).expect("manuscript");
            let directions = ui.rect_of(app.direction.id()).expect("direction");
            assert!(
                manuscript.width > 300.
                    && directions.width > 200.
                    && manuscript.x + manuscript.width <= directions.x
                    && directions.x + directions.width <= 1280.,
                "{manuscript:?} {directions:?}"
            );
        }
        assert!(app.on_close());
        drop(app);
        let mut series = Series::open(&home, "Night")?;
        assert_eq!(series.pages[&chapter], "Revised");
        assert_eq!(series.pages[&other], "Second");
        assert_eq!(series.drafts[&chapter].text, "Unapproved");
        assert_eq!(series.drafts[&chapter].direction, "Keep it short");
        fs::write(series.root.join(&planet), "External edit")?;
        assert!(series.save(&planet, "Overwrite").is_err());
        std::os::unix::fs::symlink(&home, series.root.join("Stories/Link"))?;
        assert!(series.save("Stories/Link/Plans/Test.md", "Escape").is_err());
        Ok(())
    }

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const SMALLEST: Dimensions = Dimensions {
        width: 1100.,
        height: 640.,
    };

    /// The app, with the zoom its theme gives it.
    struct Zoomed<'a>(&'a mut Writer, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }
    }

    pub(crate) fn frames(ui: &mut Ui, app: &mut Writer) -> f32 {
        let mut app = Zoomed(app, 1.);
        for _ in 0..3 {
            ui.frame(&mut app, SMALLEST, 1., 1. / 60.);
        }
        app.1
    }

    fn rect(ui: &Ui, id: impl Into<ElementId>, name: &str) -> Rect {
        ui.rect_of(id)
            .unwrap_or_else(|| panic!("{name} is missing"))
    }

    pub(crate) fn click(ui: &mut Ui, app: &mut Writer, id: &str) {
        press(ui, app, id, MouseButton::Left);
    }

    fn press(ui: &mut Ui, app: &mut Writer, id: &str, button: MouseButton) {
        press_on(ui, app, id.into(), id, button);
    }

    fn press_on(ui: &mut Ui, app: &mut Writer, id: ElementId, name: &str, button: MouseButton) {
        let zoom = frames(ui, app);
        let r = rect(ui, id, name);
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.) * zoom,
            (r.y + r.height / 2.) * zoom,
        )));
        frames(ui, app);
        ui.push_event(InputEvent::MouseDown(button));
        ui.push_event(InputEvent::MouseUp(button));
        frames(ui, app);
    }

    #[test]
    fn a_series_is_written_with_clicks_alone() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-clicks-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut app, "create-series");
        assert!(app.failed && app.series.is_none());
        app.name.set_text("Night");
        click(&mut ui, &mut app, "create-series");
        assert!(
            app.series.is_some() && app.place == Place::Home,
            "{}",
            app.status
        );

        click(&mut ui, &mut app, "first-Chapter");
        assert_eq!(app.title.text, "01 - Chapter One");
        click(&mut ui, &mut app, "new-yes");
        assert!(app.dialog.is_some() && !app.problem.is_empty());
        app.story.set_text("Rain");
        click(&mut ui, &mut app, "new-yes");
        let chapter = "Stories/Rain/Chapters/01 - Chapter One.md";
        assert!(app.dialog.is_none() && app.place == Place::Page);
        assert_eq!(app.key, chapter);
        app.draft.set_text("It rained.");
        click(&mut ui, &mut app, "save");
        assert!(!app.failed, "{}", app.status);
        assert_eq!(
            app.series.as_ref().expect("series").pages[chapter],
            "It rained."
        );

        click(&mut ui, &mut app, "add-to-Rain");
        assert_eq!(
            (&*app.story.text, &*app.title.text),
            ("Rain", "02 - Chapter Two")
        );
        click(&mut ui, &mut app, "new-no");
        assert!(app.dialog.is_none());
        app.draft.set_text("It poured.");
        click(&mut ui, &mut app, "nav-home");
        click(&mut ui, &mut app, &format!("page-{chapter}"));
        assert_eq!(app.draft.text, "It poured.");
        click(&mut ui, &mut app, "discard");
        assert!(app.dialog.is_some() && app.draft.text == "It poured.");
        app.dialog = None;
        app.discard();
        assert_eq!(app.draft.text, "It rained.");

        frames(&mut ui, &mut app);
        assert!(app.shown == Shown::Read && ui.rect_of(app.draft.id()).is_none());
        assert!(rect(&ui, "formatted", "formatted page").height > 200.);
        assert!(ui.rect_of(ElementId::new("page-view").child(3)).is_none());
        app.shown = Shown::Edit;
        frames(&mut ui, &mut app);
        rect(&ui, app.draft.id(), "text");
        app.draft.set_text("It rained all night.");
        let view = |at: u64| ElementId::new("page-view").child(at);
        press_on(&mut ui, &mut app, view(3), "changes", MouseButton::Left);
        assert_eq!(app.shown, Shown::Changes);
        assert!(rect(&ui, "changed", "changes").height > 200.);
        let count = |app: &Writer| app.compared.as_ref().map(|c| (c.added, c.removed));
        assert_eq!(count(&app), Some((2, 0)));
        app.draft.set_text("It poured.");
        frames(&mut ui, &mut app);
        assert_eq!(count(&app), Some((1, 1)));
        click(&mut ui, &mut app, "save");
        assert_eq!(app.shown, Shown::Read, "no changes are left");
        assert!(ui.rect_of("changed").is_none());
        click(&mut ui, &mut app, "discuss");
        assert!(app.place == Place::Chat && !app.failed, "{}", app.status);
        click(&mut ui, &mut app, &format!("page-{chapter}"));
        assert!(app.place == Place::Page);
        click(&mut ui, &mut app, "fold-Rain");
        assert!(ui.rect_of(&*format!("page-{chapter}")).is_none());
        click(&mut ui, &mut app, "nav-backup");
        assert!(app.dialog.is_some());
        app.dialog = None;
        click(&mut ui, &mut app, "all-series");
        assert!(app.series.is_none());
        click(&mut ui, &mut app, "series-Night");
        assert_eq!(app.series.as_ref().expect("series").pages.len(), 1);
        Ok(())
    }

    fn log(app: &Writer) -> io::Result<String> {
        let log = Command::new("git")
            .current_dir(&app.series.as_ref().expect("series").root)
            .args(["log", "--format=%s"])
            .output()?;
        Ok(String::from_utf8_lossy(&log.stdout).into_owned())
    }

    fn titles(app: &Writer) -> Vec<String> {
        let keys = app.series.as_ref().expect("series").keys();
        keys.into_iter()
            .map(|key| key.strip_prefix("Stories/Rain/").unwrap_or(key).to_owned())
            .collect()
    }

    #[test]
    fn pages_are_renamed_numbered_and_deleted_from_the_sidebar() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-rename-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let series = app.series.as_mut().expect("series");
        for title in ["One", "Two", "Three", "Ten"] {
            series.save(&format!("Stories/Rain/Chapters/Chapter {title}.md"), title)?;
        }
        for title in ["Two", "Eleven"] {
            series.save(&format!("Stories/Rain/Plans/Chapter {title}.md"), title)?;
        }
        series.save("World/ABC.md", "Dark")?;
        app.leave();
        app.open("Night");
        let desk = app.store.join("Night/Desk");
        let mut ui = Ui::new(Theme::dark());

        press(&mut ui, &mut app, "page-World/ABC.md", MouseButton::Right);
        assert!(app.menu.is_some() && app.place == Place::Home);
        click(&mut ui, &mut app, "nav-chat");
        assert!(app.menu.is_none(), "a click elsewhere closes the menu");
        click(&mut ui, &mut app, "page-World/ABC.md");
        app.draft.set_text("Darker");
        press(&mut ui, &mut app, "page-World/ABC.md", MouseButton::Right);
        click(&mut ui, &mut app, "menu-Rename…");
        assert_eq!(app.title.text, "ABC");
        for wrong in ["", "a/b", ".git"] {
            app.title.set_text(wrong);
            click(&mut ui, &mut app, "rename-yes");
            assert!(app.dialog.is_some() && !app.problem.is_empty(), "{wrong}");
        }
        app.title.set_text("Planet ABC");
        click(&mut ui, &mut app, "rename-yes");
        assert!(app.dialog.is_none(), "{}", app.problem);
        let planet = "World/Planet ABC.md";
        assert_eq!((&*app.key, &*app.draft.text), (planet, "Darker"));
        let series = app.series.as_ref().expect("series");
        assert_eq!(series.pages[planet], "Dark");
        assert_eq!(series.drafts[planet].text, "Darker");
        assert!(!series.has("World/ABC.md") && series.root.join(planet).is_file());
        assert!(desk.join("Accepted").join(planet).is_file());
        assert!(!desk.join("Accepted/World/ABC.md").exists());
        frames(&mut ui, &mut app);
        rect(&ui, &*format!("page-{planet}"), "renamed page");
        assert!(ui.rect_of("page-World/ABC.md").is_none());

        click(&mut ui, &mut app, "more-Rain");
        click(&mut ui, &mut app, "menu-Number chapters…");
        assert_eq!(app.changes.len(), 6);
        assert!(
            titles(&app)[0] == "Chapters/Chapter One.md",
            "nothing changes before accepting"
        );
        click(&mut ui, &mut app, "changes-yes");
        assert_eq!(
            titles(&app)[..6],
            [
                "Chapters/01 - Chapter One.md",
                "Chapters/02 - Chapter Two.md",
                "Chapters/03 - Chapter Three.md",
                "Chapters/10 - Chapter Ten.md",
                "Plans/02 - Chapter Two.md",
                "Plans/11 - Chapter Eleven.md",
            ]
        );
        assert!(log(&app)?.starts_with("Rename 6 pages\nRename World/ABC.md to"));
        click(&mut ui, &mut app, "add-to-Rain");
        assert_eq!(app.title.text, "11 - Chapter Eleven");
        app.title.set_text("The Bar");
        click(&mut ui, &mut app, "new-yes");
        assert_eq!(app.key, "Stories/Rain/Chapters/11 - The Bar.md");

        press(&mut ui, &mut app, "fold-Rain", MouseButton::Right);
        click(&mut ui, &mut app, "menu-Delete chapter plans…");
        assert!(app.changes.iter().all(|c| !c.on));
        click(&mut ui, &mut app, "changes-written");
        assert_eq!(
            app.changes.iter().map(|c| c.on).collect::<Vec<_>>(),
            [true, false]
        );
        click(&mut ui, &mut app, "changes-yes");
        assert!(!app.failed && app.dialog.is_none(), "{}", app.status);
        assert_eq!(titles(&app)[4], "Plans/11 - Chapter Eleven.md");
        assert!(
            !desk
                .join("Accepted/Stories/Rain/Plans/02 - Chapter Two.md")
                .exists()
        );

        app.select(planet.into());
        press(
            &mut ui,
            &mut app,
            &format!("page-{planet}"),
            MouseButton::Right,
        );
        click(&mut ui, &mut app, "menu-Delete…");
        assert!(matches!(app.dialog, Some(Dialog::DeletePage)));
        assert!(app.series.as_ref().expect("series").has(planet));
        app.dialog = None;
        let gone = changes::Change {
            key: planet.into(),
            to: None,
            on: true,
        };
        let mut done = Err(String::new());
        ui.frame(
            &mut Then(&mut app, |app, cx| {
                done = app.apply(cx, std::slice::from_ref(&gone))
            }),
            SMALLEST,
            1.,
            0.,
        );
        assert_eq!(done, Ok(()));
        assert!(app.key.is_empty() && app.place == Place::Home);
        let series = app.series.as_ref().expect("series");
        assert!(!series.has(planet) && !series.root.join(planet).exists());
        let old = Command::new("git")
            .current_dir(&series.root)
            .args(["show", &format!("HEAD~1:{planet}")])
            .output()?;
        assert_eq!(String::from_utf8_lossy(&old.stdout), "Dark");
        Ok(())
    }

    /// The app, and something to do in the frame.
    struct Then<'a, F: FnMut(&mut Writer, &mut Cx)>(&'a mut Writer, F);

    impl<F: FnMut(&mut Writer, &mut Cx)> View for Then<'_, F> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            (self.1)(self.0, cx);
            self.0.render(cx)
        }
    }

    #[test]
    fn the_chat_proposes_changes_that_the_owner_accepts() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-changes-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let one = "Stories/Rain/Chapters/Chapter One.md";
        let series = app.series.as_mut().expect("series");
        series.save(one, "It rained.")?;
        series.save(
            "World/ABC.md",
            "See [one](../Stories/Rain/Chapters/Chapter%20One.md).",
        )?;
        series.save("World/Old.md", "Old")?;
        app.leave();
        app.open("Night");
        app.place = Place::Chat;
        let desk = app.store.join("Night/Desk");
        let mut ui = Ui::new(Theme::dark());
        let file = "Changes/Tidy.md";
        fs::write(
            desk.join(file),
            format!("- rename {one} -> 01 - Chapter One\n- delete World/Old.md\n"),
        )?;
        until(&mut ui, &mut app, "the changes", |app| {
            app.master.as_ref().is_some_and(|m| m.front() == Some(file))
        });
        click(&mut ui, &mut app, "take-changes");
        assert!(app.changes.len() == 2 && app.series.as_ref().expect("series").has(one));
        click(&mut ui, &mut app, "changes-yes");
        assert!(
            app.dialog.is_none() && !app.failed,
            "{}{}",
            app.problem,
            app.status
        );
        assert_eq!(
            titles(&app),
            ["Chapters/01 - Chapter One.md", "World/ABC.md"]
        );
        let link = "See [one](../Stories/Rain/Chapters/01%20-%20Chapter%20One.md).";
        assert_eq!(
            fs::read_to_string(desk.join("Accepted/World/ABC.md"))?,
            link
        );
        assert!(log(&app)?.starts_with("Rename 1 and delete 1 pages\n"));
        assert!(!desk.join(file).exists() && desk.join("Taken").join(file).is_file());
        assert!(app.master.as_ref().expect("chat").files.is_empty());

        let draft = "Drafts/Stories/Rain/Chapters/The Bar.md";
        fs::create_dir_all(desk.join("Drafts/Stories/Rain/Chapters"))?;
        fs::write(desk.join(draft), "She swung.")?;
        until(&mut ui, &mut app, "the draft", |app| {
            app.master
                .as_ref()
                .is_some_and(|m| m.front() == Some(draft))
        });
        click(&mut ui, &mut app, "take-proposal");
        assert_eq!(app.key, "Stories/Rain/Chapters/02 - The Bar.md");
        assert_eq!(app.draft.text, "She swung.");
        click(&mut ui, &mut app, "save");
        assert!(app.master.as_ref().expect("chat").files.is_empty());
        Ok(())
    }

    #[test]
    fn the_prelude_is_set_in_the_sidebar_and_follows_its_pages() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-prelude-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let style = "World/Style.md".to_owned();
        let series = app.series.as_mut().expect("series");
        assert!(series.set_prelude(&style, true).is_err(), "not saved");
        series.save(&style, "Short sentences")?;
        let mut ui = Ui::new(Theme::dark());
        press(
            &mut ui,
            &mut app,
            &format!("page-{style}"),
            MouseButton::Right,
        );
        click(&mut ui, &mut app, "menu-Add to prelude");
        assert!(!app.failed, "{}", app.status);
        app.leave();
        app.open("Night");
        let series = app.series.as_mut().expect("series");
        assert_eq!(series.prelude, std::slice::from_ref(&style));

        let voice = "World/Voice.md".to_owned();
        series.change(&[], &[(style, voice.clone())])?;
        assert_eq!(series.prelude, std::slice::from_ref(&voice));
        let kept = fs::read_to_string(series.root.join("Prelude.txt"))?;
        assert_eq!(kept, "World/Voice.md\n");
        series.change(std::slice::from_ref(&voice), &[])?;
        assert!(series.prelude.is_empty());
        let status = Command::new("git")
            .current_dir(&series.root)
            .args(["status", "--porcelain"])
            .output()?;
        assert_eq!(String::from_utf8_lossy(&status.stdout), "");
        Ok(())
    }

    #[test]
    fn pages_and_files_of_the_chat_share_one_strip_of_tabs() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-tabs-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let planet = |n: usize| format!("World/Planet {n}.md");
        for n in 0..12 {
            let series = app.series.as_mut().expect("series");
            series.save(&planet(n), "Dark")?;
        }
        let mut ui = Ui::new(Theme::dark());
        for n in 0..12 {
            app.open_page(planet(n));
            frames(&mut ui, &mut app);
        }
        let desk = app.store.join("Night/Desk");
        let brief = "Briefs/Stories/Rain/Chapters/01 - The Bar.md";
        fs::create_dir_all(desk.join("Briefs/Stories/Rain/Chapters"))?;
        fs::write(desk.join(brief), "Mara enters.")?;
        until(&mut ui, &mut app, "the brief", |app| app.tabs.len() == 13);
        assert!(
            app.place == Place::Page,
            "a brief doesn't take the page away"
        );

        // The tab of what shows is in sight, from either end.
        let in_sight = |ui: &Ui, id: &str| {
            let (strip, tab) = (rect(ui, "open-tabs", "tabs"), rect(ui, id, id));
            tab.x >= strip.x && tab.x + tab.width <= strip.x + strip.width
        };
        let last = format!("tab-{}", planet(11));
        let first = format!("tab-{}", planet(0));
        assert!(in_sight(&ui, &last) && !in_sight(&ui, &first));
        let strip = rect(&ui, "open-tabs", "tabs");
        let zoom = frames(&mut ui, &mut app);
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (strip.x + 60.) * zoom,
            (strip.y + 15.) * zoom,
        )));
        ui.push_event(InputEvent::Scroll { x: 0., y: 100. });
        frames(&mut ui, &mut app);
        assert!(in_sight(&ui, &first) && !in_sight(&ui, &last));
        click(&mut ui, &mut app, &first);
        assert!(app.key == planet(0) && in_sight(&ui, &first));

        // From a page to the brief and back.
        app.show_proposal(brief);
        frames(&mut ui, &mut app);
        let file = format!("file-tab-{brief}");
        assert!(app.place == Place::Chat && in_sight(&ui, &file));
        click(&mut ui, &mut app, &format!("close-{file}"));
        assert!(app.place == Place::Page && app.tabs.len() == 12);
        assert!(desk.join(brief).is_file(), "closing deletes nothing");

        // A page that the chat shows too has one tab. Closing keeps unsaved text.
        app.open_page(planet(3));
        app.draft.set_text("Darker");
        frames(&mut ui, &mut app);
        click(&mut ui, &mut app, "discuss");
        assert!(app.place == Place::Chat && app.tabs.len() == 12);
        assert_eq!(app.front_tab(), Some(tabs::Tab::Page(planet(3))));
        click(&mut ui, &mut app, &format!("close-tab-{}", planet(3)));
        assert!(app.place == Place::Page && app.key == planet(4));
        assert_eq!(app.tabs.len(), 11);
        let series = app.series.as_ref().expect("series");
        assert_eq!(series.drafts[&planet(3)].text, "Darker");
        while !app.tabs.is_empty() {
            let id = format!("close-tab-{}", app.key);
            click(&mut ui, &mut app, &id);
        }
        assert!(app.place == Place::Home);
        Ok(())
    }

    #[test]
    fn other_pages_can_be_read_while_an_ai_writes() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-read-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let (abc, mara) = ("World/ABC.md", "Characters/Mara.md");
        let series = app.series.as_mut().expect("series");
        series.save(abc, "Dark")?;
        series.save(mara, "A boxer")?;
        app.open_page(mara.into());
        app.draft.set_text("A retired boxer");
        let (tx, rx) = mpsc::channel();
        (app.job, app.action) = (Some(rx), Action::Draft);
        let mut ui = Ui::new(Theme::dark());
        for preset in g1::uic::ThemePreset::ALL {
            app.look.preset = preset;
            click(&mut ui, &mut app, &format!("page-{abc}"));
            assert_eq!((app.open_key(), &*app.key), (abc, mara));
            let (page, bar) = (
                rect(&ui, "formatted", "the page"),
                rect(&ui, "working", "the bar"),
            );
            assert!(
                page.y + page.height <= bar.y,
                "{preset:?}: {page:?} {bar:?}"
            );
            assert!(ui.rect_of(app.draft.id()).is_none());
            click(&mut ui, &mut app, "edit-page");
            assert_eq!(app.open_key(), abc);
            assert!(ui.rect_of(&*format!("close-tab-{mara}")).is_none());
            click(&mut ui, &mut app, &format!("tab-{mara}"));
            assert!(app.reading.is_none());
            rect(&ui, "live-text", "the text as it is written");
        }
        click(&mut ui, &mut app, &format!("page-{abc}"));
        tx.send(Ok("A champion".into())).expect("send");
        frames(&mut ui, &mut app);
        assert_eq!((app.open_key(), &*app.draft.text), (abc, "A champion"));
        click(&mut ui, &mut app, &format!("tab-{mara}"));
        assert_eq!(app.previous.as_deref(), Some("A retired boxer"));
        click(&mut ui, &mut app, &format!("page-{abc}"));
        assert!(app.reading.is_none() && app.key == abc);
        let series = app.series.as_ref().expect("series");
        assert_eq!(series.drafts[mara].text, "A champion");
        Ok(())
    }

    #[test]
    fn a_written_chapter_is_saved_without_the_editor() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-keep-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let chapter = "Stories/Rain/Chapters/01 - The Bar.md";
        app.place = Place::Chat;
        app.master
            .as_mut()
            .expect("chat")
            .chapter(chapter, "She swung.")?;
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut app, "save-proposal");
        assert!(!app.failed && app.place == Place::Chat, "{}", app.status);
        let series = app.series.as_ref().expect("series");
        assert_eq!(series.pages[chapter], "She swung.");
        assert_eq!(app.tabs, [tabs::Tab::Page(chapter.into())]);
        assert!(app.master.as_ref().expect("chat").files.is_empty());

        // Unsaved text of the owner stays.
        app.open_page(chapter.into());
        app.draft.set_text("She ducked.");
        app.place = Place::Chat;
        app.master
            .as_mut()
            .expect("chat")
            .chapter(chapter, "She ran.")?;
        click(&mut ui, &mut app, "save-proposal");
        assert!(app.failed && app.draft.text == "She ducked.");
        assert_eq!(
            app.series.as_ref().expect("series").pages[chapter],
            "She ran."
        );
        Ok(())
    }

    #[test]
    fn a_change_of_pages_is_whole_or_nothing() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-whole-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut series = Series::open(&dir.0, "Night")?;
        let [a, b, c] = ["World/A.md", "World/B.md", "World/C.md"].map(str::to_owned);
        series.save(&a, "[b](B.md)")?;
        series.save(&b, "Two")?;
        fs::write(series.root.join(&c), "Outside")?;
        let to = |from: &String, to: &String| [(from.clone(), to.clone())];
        for renames in [
            to(&a, &b),
            to(&a, &c),
            to(&a, &"Plans/A.md".into()),
            to(&a, &"World/../A.md".into()),
            to(&"World/../A.md".into(), &a),
        ] {
            assert!(series.change(&[], &renames).is_err(), "{renames:?}");
        }
        assert_eq!(fs::read_to_string(series.root.join(&c))?, "Outside");

        let hook = series.root.join(".git/hooks/pre-commit");
        fs::create_dir_all(hook.parent().expect("hooks"))?;
        fs::write(&hook, "#!/bin/sh\nexit 1\n")?;
        fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        let d = "World/D.md".to_owned();
        assert!(
            series
                .change(std::slice::from_ref(&a), &to(&b, &d))
                .is_err()
        );
        assert!(series.change(&[], &to(&b, &d)).is_err());
        assert!(series.pages.len() == 2 && !series.root.join(&d).exists());
        assert_eq!(fs::read_to_string(series.root.join(&a))?, "[b](B.md)");
        assert_eq!(fs::read_to_string(series.root.join(&b))?, "Two");
        fs::remove_file(hook)?;

        series.change(std::slice::from_ref(&a), &to(&b, &a))?;
        assert_eq!(fs::read_to_string(series.root.join(&a))?, "Two");
        assert!(!series.root.join(&b).exists());
        fs::write(series.root.join(&a), "External edit")?;
        assert!(series.change(std::slice::from_ref(&a), &[]).is_err());
        Ok(())
    }

    #[test]
    fn a_series_is_deleted_with_its_chat_after_asking() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-delete-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        let (root, chat) = (app.home.join("Night"), app.store.join("Night"));
        app.open("Night");
        let away = |path: &std::path::Path| fs::remove_dir_all(path);
        assert!(series::delete(&app.home, &app.store, "Night", away).is_err());
        app.leave();
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut app, "delete-Night");
        assert!(matches!(app.dialog, Some(Dialog::Delete)) && app.deleting == "Night");
        assert!(root.is_dir() && chat.is_dir() && app.series.is_none());
        for name in ["", "..", "Other"] {
            assert!(series::delete(&app.home, &app.store, name, away).is_err());
        }
        series::delete(&app.home, &app.store, "Night", away)?;
        assert!(!root.exists() && !chat.exists());
        Ok(())
    }

    /// A series with a long story, without the commits of saving each page.
    fn long_series(name: &str) -> io::Result<(Temp, Writer)> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-{name}-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        app.leave();
        let root = app.home.join("Night");
        for folder in ["Stories/Rain/Chapters", "Stories/Rain/Plans", "World"] {
            fs::create_dir_all(root.join(folder))?;
        }
        for n in 1..=145 {
            let file = format!("Stories/Rain/Chapters/{n:02} - Chapter.md");
            fs::write(root.join(file), "It rained.")?;
        }
        for n in 1..=25 {
            fs::write(root.join(format!("World/Planet {n}.md")), "Dark.")?;
        }
        fs::write(root.join("Stories/Rain/Plans/The Bar.md"), "A fight.")?;
        app.open("Night");
        assert!(!app.failed, "{}", app.status);
        Ok((dir, app))
    }

    fn until_answer(ui: &mut Ui, app: &mut Writer, has: &str) {
        let file = app.store.join("Night/Desk/Result.txt");
        for _ in 0..400 {
            frames(ui, app);
            if fs::read_to_string(&file).is_ok_and(|text| text.contains(has)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no `{has}` in {:?}", fs::read_to_string(file));
    }

    #[test]
    fn a_long_story_folds_and_shows_the_open_page() -> io::Result<()> {
        let (_dir, mut app) = long_series("folds")?;
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut app);
        let chapter = |n: u32| format!("page-Stories/Rain/Chapters/{n:02} - Chapter.md");
        let shown = |ui: &Ui, id: &str| ui.rect_of(id).is_some();
        // 171 pages are about one screen.
        let last = rect(&ui, "first-Plan", "the last row");
        assert!(last.y < 740., "{last:?}");
        assert!(!shown(&ui, &chapter(1)) && !shown(&ui, "page-World/Planet 1.md"));

        click(&mut ui, &mut app, "fold-Rain");
        click(&mut ui, &mut app, "fold-/World");
        assert!(shown(&ui, "page-World/Planet 25.md"));
        click(&mut ui, &mut app, "fold-Rain");
        click(&mut ui, &mut app, "fold-Rain//0");
        assert!(shown(&ui, &chapter(20)) && !shown(&ui, &chapter(21)));

        // A page opened from elsewhere is unfolded and scrolled to.
        app.select("Stories/Rain/Chapters/137 - Chapter.md".into());
        frames(&mut ui, &mut app);
        let item = rect(&ui, &*chapter(137), "the open page");
        let list = rect(&ui, "library", "the list");
        assert!(item.y >= list.y && item.y + item.height <= list.y + list.height);
        app.folds.set(&[("Rain//6".into(), false)])?;
        frames(&mut ui, &mut app);
        assert!(!shown(&ui, &chapter(137)), "the owner can fold it again");

        app.find.set_text("59 - ");
        frames(&mut ui, &mut app);
        assert!(shown(&ui, &chapter(59)) && !shown(&ui, &chapter(1)));
        click(&mut ui, &mut app, &chapter(59));
        app.find.set_text("");
        frames(&mut ui, &mut app);
        assert!(shown(&ui, &chapter(59)), "it stays after the search");

        app.leave();
        app.open("Night");
        frames(&mut ui, &mut app);
        assert!(shown(&ui, &chapter(1)) && !shown(&ui, &chapter(137)));
        assert!(shown(&ui, "page-World/Planet 1.md"), "it is remembered");
        Ok(())
    }

    #[test]
    fn the_chat_groups_pages_in_the_sidebar() -> io::Result<()> {
        let (_dir, mut app) = long_series("groups")?;
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut app);
        let file = app.store.join("Night/Desk/Groups.txt");
        let help = fs::read_to_string(&file)?;
        assert!(help.starts_with("<!--"));
        fs::write(&file, format!("{help}# Stories/Rain\n- 1-12\n"))?;
        until_answer(&mut ui, &mut app, "Groups.txt is not in use");
        assert!(app.series.as_ref().expect("series").grouping.is_empty());

        let arcs =
            "# Stories/Rain\n## Phase One\n### The Bar\n- 1-12\n- The Bar\n## Phase Two\n- 13-\n";
        fs::write(&file, format!("{help}{arcs}"))?;
        until_answer(&mut ui, &mut app, "The groups are in use.");
        assert!(log(&app)?.starts_with("Change the groups\n"));
        click(&mut ui, &mut app, "fold-Rain/Phase One");
        click(&mut ui, &mut app, "fold-Rain/Phase One/The Bar");
        rect(&ui, "page-Stories/Rain/Plans/The Bar.md", "the plan");
        assert!(ui.rect_of("fold-Rain//0").is_none());

        let change = changes::Change {
            key: "Stories/Rain/Plans/The Bar.md".into(),
            to: Some("Stories/Rain/Plans/The Pub.md".into()),
            on: true,
        };
        ui.frame(&mut Apply(&mut app, change), SMALLEST, 1., 1. / 60.);
        assert!(!app.failed, "{}", app.status);
        let now = arcs.replace("- The Bar", "- Plans/The Pub");
        assert!(fs::read_to_string(&file)?.ends_with(&now));
        app.leave();
        app.open("Night");
        frames(&mut ui, &mut app);
        rect(
            &ui,
            "page-Stories/Rain/Plans/The Pub.md",
            "the renamed plan",
        );
        assert_eq!(fs::read_to_string(app.home.join("Night/Groups.txt"))?, now);
        Ok(())
    }

    /// Applies one change in a frame.
    struct Apply<'a>(&'a mut Writer, changes::Change);

    impl View for Apply<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            self.0
                .apply(cx, std::slice::from_ref(&self.1))
                .expect("applied");
            self.0.render(cx)
        }
    }

    #[test]
    fn a_written_chapter_is_checked_when_the_owner_wants_it() -> io::Result<()> {
        let (_dir, mut app) = long_series("check")?;
        let key = "Stories/Rain/Chapters/01 - Chapter.md";
        app.select(key.into());
        app.action = Action::Chapter;
        assert!(app.take_answer("It poured.".into()).is_none(), "it is off");

        app.to_check = Some("Make it pour".into());
        let task = app.take_answer("<note>87 is gone.</note>It poured.".into());
        let task = task.expect("a check");
        assert!(task.check && task.direction == "Make it pour");
        assert!(task.draft == "It poured." && task.pages[key] == "It poured.");
        assert_eq!(
            app.series.as_ref().expect("series").pages[key],
            "It rained."
        );
        app.action = Action::Check;
        assert!(app.take_answer("1. It was dry.".into()).is_none());
        let desk = app.store.join("Night/Desk");
        let check = desk.join("Checks").join(key);
        let report = fs::read_to_string(&check)?;
        assert!(report.contains("87 is gone.") && report.contains("1. It was dry."));
        assert_eq!(
            fs::read_to_string(desk.join("Writer").join(key))?,
            "It poured."
        );

        let mut ui = Ui::new(Theme::dark());
        app.place = Place::Chat;
        click(&mut ui, &mut app, "see-check");
        click(&mut ui, &mut app, "dismiss-check");
        assert!(!check.exists() && desk.join("Taken/Checks").join(key).exists());

        app.action = Action::Draft;
        app.to_check = Some(String::new());
        assert!(app.take_answer("It poured.".into()).is_some());
        app.action = Action::Check;
        app.take_answer("No mistakes found.".into());
        assert!(app.status.contains("no mistakes") && app.feedback.is_empty());
        app.take_answer("1. It was dry.".into());
        assert_eq!(app.feedback, "1. It was dry.");
        assert_eq!(app.draft.text, "It poured.");
        Ok(())
    }

    #[test]
    fn the_check_is_turned_on_beside_a_brief_and_a_page() -> io::Result<()> {
        let (_dir, mut app) = long_series("toggle")?;
        let key = "Stories/Rain/Chapters/01 - Chapter.md";
        let brief = format!("Briefs/{key}");
        let file = app.store.join("Night/Desk").join(&brief);
        fs::create_dir_all(file.parent().expect("folder"))?;
        fs::write(&file, "She swings.")?;
        app.show_proposal(&brief);
        app.writer = 1;
        app.models.sample();
        let mut ui = Ui::new(Theme::dark());
        let toggle = |ui: &mut Ui, app: &mut Writer| {
            let zoom = frames(ui, app);
            let r = rect(ui, "check-after", "the toggle");
            let at = Point::new((r.x + 9.) * zoom, (r.y + 9.) * zoom);
            ui.push_event(InputEvent::MouseMoved(at));
            frames(ui, app);
            ui.push_event(InputEvent::MouseDown(MouseButton::Left));
            ui.push_event(InputEvent::MouseUp(MouseButton::Left));
            frames(ui, app);
        };
        toggle(&mut ui, &mut app);
        assert!(app.check);
        for preset in g1::uic::ThemePreset::ALL {
            app.look.preset = preset;
            let zoom = frames(&mut ui, &mut app);
            let r = rect(&ui, "take-proposal", "Write chapter");
            let fits = r.x + r.width <= SMALLEST.width / zoom;
            assert!(
                fits && r.y + r.height <= SMALLEST.height / zoom,
                "{preset:?}: {r:?}"
            );
        }
        app.select(key.into());
        toggle(&mut ui, &mut app);
        assert!(!app.check);
        app.select("World/Planet 1.md".into());
        frames(&mut ui, &mut app);
        assert!(
            ui.rect_of("check-after").is_none(),
            "only chapters are checked"
        );
        Ok(())
    }

    #[test]
    fn a_note_of_the_ai_is_shown_and_not_saved() -> io::Result<()> {
        let (_dir, mut app) = long_series("note")?;
        app.select("Stories/Rain/Chapters/01 - Chapter.md".into());
        let answer = "<note>I could not read 87.</note>\n# One\n\nIt poured.";
        app.action = Action::Draft;
        app.take_answer(answer.into());
        assert_eq!(app.draft.text, "# One\n\nIt poured.");
        assert_eq!(app.feedback, "I could not read 87.");
        app.action = Action::Chapter;
        app.take_answer(answer.into());
        let written = app.store.join("Night/Desk/Writer").join(&app.key);
        assert_eq!(fs::read_to_string(written)?, "# One\n\nIt poured.");
        assert!(
            app.status.contains("I could not read 87."),
            "{}",
            app.status
        );
        app.action = Action::Draft;
        app.take_answer("<note>No text.</note>".into());
        assert!(app.failed && app.draft.text.contains("It poured."));
        Ok(())
    }

    #[test]
    fn everything_fits_the_smallest_window_in_every_theme() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-fits-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        frames(&mut Ui::new(Theme::dark()), &mut app);
        app.open("Night");
        let long = "A chapter with a title that is far too long to fit in any of these places";
        let chapter = series::page(
            0,
            "A story whose name is also much longer than it should be",
            long,
        )?;
        let series = app.series.as_mut().expect("series");
        series.save(&chapter, "It poured.")?;
        app.select(chapter.clone());
        app.draft.set_text("It rained.");
        app.previous = Some(String::new());
        app.choose_ai = true;
        (app.editor, app.writer) = (3, 1);
        app.models.sample();
        let series = app.series.as_mut().expect("series");
        series.save("World/ABC.md", "Dark")?;
        let other = "Pictures/A picture whose name is long, and another version of it.jpg";
        let bytes = art::jpeg(&art::tests::sample(900, 600)).map_err(io::Error::other)?;
        series.save_art(&[(other, &bytes)], false)?;
        for preset in g1::uic::ThemePreset::ALL {
            app.look.preset = preset;
            let mut ui = Ui::new(Theme::dark());
            let zoom = frames(&mut ui, &mut app);
            let (width, height) = (SMALLEST.width / zoom, SMALLEST.height / zoom);
            let inside = |ui: &Ui, id: &str, left: f32, right: f32| {
                let r = rect(ui, id, id);
                assert!(
                    r.x >= left - 1.
                        && r.x + r.width <= right + 1.
                        && r.y >= 0.
                        && r.y + r.height <= height,
                    "{preset:?}: {id} at {r:?} is outside {left}..{right}"
                );
            };
            let opened = app.series.take();
            frames(&mut ui, &mut app);
            inside(&ui, "create-series", 0., width);
            app.ask_import();
            frames(&mut ui, &mut app);
            inside(&ui, "import-yes", 0., width);
            let address = rect(&ui, app.remote.id(), "the address");
            assert!(address.x >= 0. && address.x + address.width <= width);
            assert!(address.y >= 0. && address.y + address.height <= height);
            app.dialog = None;
            app.series = opened;
            app.place = Place::Home;
            frames(&mut ui, &mut app);
            inside(&ui, "do-chat", 272., width);
            assert!(rect(&ui, "do-chat", "chat").width > 500.);
            app.place = Place::Chat;
            app.wants = BTreeMap::from([
                (chapter.clone(), Some("It rained.".into())),
                ("World/ABC.md".into(), Some("Darker".into())),
                ("World/New.md".into(), Some("Light".into())),
            ]);
            app.asked = Some(chapter.clone());
            frames(&mut ui, &mut app);
            for id in [
                "want-yes",
                "want-no",
                "want-edit",
                "want-next",
                "want-all",
                "want-later",
            ] {
                inside(&ui, id, 272., width);
            }
            assert!(rect(&ui, "asked", "the change").height > 150.);
            app.wants.clear();
            app.asked = None;
            app.place = Place::Page;
            app.say("Saved to your series.");
            for _ in 0..60 {
                frames(&mut ui, &mut app);
            }
            for id in ["nav-chat", "nav-backup", "all-series"] {
                inside(&ui, id, 0., 272.);
            }
            inside(&ui, &format!("page-{chapter}"), 0., 272.);
            let story = "A story whose name is also much longer than it should be";
            inside(&ui, &format!("more-{story}"), 0., 272.);
            inside(&ui, &format!("add-to-{story}"), 0., 272.);
            inside(&ui, "fold-/World", 0., 272.);
            inside(&ui, "add-World", 0., 272.);
            for id in [
                "page-view",
                "discuss",
                "discard",
                "save",
                "add-picture",
                "undo-ai",
                "dismiss",
            ] {
                inside(&ui, id, 272., width);
            }
            app.shown = Shown::Changes;
            frames(&mut ui, &mut app);
            let last = rect(&ui, ElementId::new("page-view").child(3), "changes");
            assert!(last.x + last.width <= rect(&ui, "discuss", "discuss").x);
            for id in ["changed", "save", "undo-ai"] {
                inside(&ui, id, 272., width);
            }
            app.shown = Shown::Edit;
            frames(&mut ui, &mut app);
            let panel = rect(&ui, "direction", "direction");
            let text = rect(&ui, app.draft.id(), "text");
            assert!(
                text.x + text.width <= panel.x && text.width > 300.,
                "{preset:?}"
            );
            for id in [
                "ask-draft",
                "ask-review",
                "editor",
                "writer",
                "editor-model",
                "editor-effort",
                "writer-model",
                "writer-effort",
            ] {
                let r = rect(&ui, id, id);
                assert!(
                    r.x >= panel.x && r.x + r.width <= panel.x + panel.width,
                    "{preset:?}: {id} at {r:?} leaves {panel:?}"
                );
            }
            app.ask_picture(true, None, None);
            frames(&mut ui, &mut app);
            for id in ["picture-from", "picture-file", "picture-fit", "picture-yes"] {
                inside(&ui, id, 0., width);
            }
            let caption = rect(&ui, app.adding.caption.id(), "the caption");
            assert!(caption.width > 200.);
            app.dialog = None;
            app.show_art(other);
            frames(&mut ui, &mut app);
            for id in [
                "nav-art",
                "art-add",
                "art-shown",
                "art-put",
                "art-discuss",
                "art-rename",
                "art-delete",
            ] {
                inside(&ui, id, 0., width);
            }
            app.place = Place::Page;
            app.ask_new(0, "Night");
            frames(&mut ui, &mut app);
            let (kinds, yes) = (
                rect(&ui, "new-kind", "kinds"),
                rect(&ui, "new-yes", "create"),
            );
            assert!(
                kinds.width <= 382. && kinds.x + kinds.width <= yes.x + yes.width + 1.,
                "{preset:?}: {kinds:?} {yes:?}"
            );
            inside(&ui, "new-yes", 0., width);
            let name = chapter.clone();
            app.changes = (0..12)
                .map(|_| changes::Change {
                    key: name.clone(),
                    to: Some(name.clone()),
                    on: true,
                })
                .collect();
            for batch in [changes::Batch::Plans, changes::Batch::Chat] {
                app.dialog = Some(Dialog::Changes(batch));
                frames(&mut ui, &mut app);
                for id in ["changes", "changes-no", "changes-yes"] {
                    inside(&ui, id, 0., width);
                }
            }
            app.changing.clone_from(&name);
            app.dialog = Some(Dialog::Rename);
            frames(&mut ui, &mut app);
            inside(&ui, "rename-yes", 0., width);
            app.dialog = None;
            app.open_menu(changes::Menu::Page(name), Point::new(200., height - 4.));
            frames(&mut ui, &mut app);
            inside(&ui, "page-menu", 0., width);
            app.menu = None;
            app.place = Place::Book;
            for _ in 0..20 {
                frames(&mut ui, &mut app);
            }
            for id in ["export-light", "export-all", "layout"] {
                inside(&ui, id, 272., width);
            }
            let (panel, menu) = (
                rect(&ui, "layout", "layout"),
                rect(&ui, "layout-page_numbers", "page numbers"),
            );
            assert!(
                menu.x + menu.width <= panel.x + panel.width,
                "{preset:?}: {menu:?}"
            );
            app.place = Place::Chat;
            let master = app.master.as_mut().expect("the chat");
            master.write(&format!("Art/{other}"), &bytes)?;
            master.show(&format!("Art/{other}"))?;
            master.studio = Some(studio::Studio::open(master.root(), true)?);
            frames(&mut ui, &mut app);
            for id in ["art-save", "art-undo"] {
                inside(&ui, id, 272., width);
            }
            let master = app.master.as_mut().expect("the chat");
            let script = "shapes.box('A part with a long name', (1, 1, 1))\n".repeat(60);
            let studio = master.studio.as_ref().expect("the tools");
            let asking = studio.ask_in_background("Art/Models/World/ABC.blend", &script);
            until(&mut ui, &mut app, "the question", Writer::script_waits);
            frames(&mut ui, &mut app);
            for id in ["script", "script-yes", "script-no"] {
                inside(&ui, id, 272., width);
            }
            click(&mut ui, &mut app, "script-no");
            let refused = asking.join().expect("an answer");
            assert!(refused.is_err_and(|e| e.contains("didn't allow")));
            let master = app.master.as_mut().expect("the chat");
            master.studio = None;
            master.close(&format!("Art/{other}"));
            frames(&mut ui, &mut app);
            inside(&ui, "chat-resume", 272., width);
            inside(&ui, "master-provider", 272., width);
        }
        Ok(())
    }

    #[test]
    fn the_ai_shows_its_work_until_it_is_done() -> io::Result<()> {
        use progress::{News, Part};
        let dir = Temp(std::env::temp_dir().join(format!("writer-live-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        app.select(series::page(0, "Rain", "01 - Chapter One")?);
        app.draft.set_text("It rained.");
        let mut ui = Ui::new(Theme::dark());
        for preset in g1::uic::ThemePreset::ALL {
            app.look.preset = preset;
            for (action, place) in [
                (Action::Draft, Place::Page),
                (Action::Review, Place::Page),
                (Action::Chapter, Place::Chat),
                (Action::Draft, Place::Book),
            ] {
                let (tx, rx) = mpsc::channel();
                (app.job, app.action, app.place) = (Some(rx), action, place);
                app.started = Some(Instant::now());
                app.progress = Progress::default();
                app.progress.begin(Part::Brief, (1, 2), 3);
                for news in [
                    News::Thought("Where does Mara stand? ".repeat(20)),
                    News::Reading("A page with a very long name ".repeat(9)),
                    News::Text("The rain fell on the bar.\n\n".repeat(200)),
                ] {
                    app.progress.tell(&news);
                    let zoom = frames(&mut ui, &mut app);
                    let (bar, stop) = (
                        rect(&ui, "working", "the bar"),
                        rect(&ui, "stop-ai", "stop"),
                    );
                    let window = Rect::new(0., 0., SMALLEST.width / zoom, SMALLEST.height / zoom);
                    assert!(
                        stop.x + stop.width <= bar.x + bar.width
                            && bar.x + bar.width <= window.width
                            && bar.y + bar.height <= window.height,
                        "{preset:?}: {bar:?} {stop:?} {window:?}"
                    );
                    if place == Place::Page {
                        let ask = rect(&ui, "direction", "the assistant");
                        assert!(
                            ask.y + ask.height <= bar.y,
                            "{preset:?}: {ask:?} is under {bar:?}"
                        );
                    }
                }
                drop(tx);
                frames(&mut ui, &mut app);
                assert!(app.job.is_none());
            }
        }

        let (tx, rx) = mpsc::channel();
        (app.job, app.action, app.place) = (Some(rx), Action::Draft, Place::Page);
        (app.progress, app.followed) = (Progress::default(), 0.);
        let more = News::Text("The rain fell on the bar.\n\n".repeat(100));
        let mut offset = |app: &mut Writer, to: Option<f32>| {
            struct Scroll<'a>(&'a mut Writer, Option<f32>, f32);
            impl View for Scroll<'_> {
                fn render(&mut self, cx: &mut Cx) -> Element {
                    self.2 = cx.scroll_offset("live-text");
                    if let Some(to) = self.1.take() {
                        cx.set_scroll_offset("live-text", to);
                    }
                    self.0.render(cx)
                }
            }
            let mut view = Scroll(app, to, 0.);
            for _ in 0..3 {
                ui.frame(&mut view, SMALLEST, 1., 1. / 60.);
            }
            view.2
        };
        app.progress.tell(&more);
        let first = offset(&mut app, None);
        app.progress.tell(&more);
        let second = offset(&mut app, None);
        assert!(first > 0. && second > first, "{first} {second}");
        assert_eq!(offset(&mut app, Some(40.)), 40.);
        app.progress.tell(&more);
        assert_eq!(offset(&mut app, None), 40., "the owner reads back");
        assert_eq!(app.draft.text, "It rained.");
        tx.send(Ok("The rain fell.".into())).expect("send");
        offset(&mut app, None);
        assert_eq!(app.draft.text, "The rain fell.");
        assert_eq!(app.previous.as_deref(), Some("It rained."));
        Ok(())
    }

    pub(crate) fn until(ui: &mut Ui, app: &mut Writer, what: &str, done: impl Fn(&Writer) -> bool) {
        for _ in 0..1000 {
            frames(ui, app);
            if done(app) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{what}: {}", app.status);
    }

    #[test]
    fn a_book_is_exported_by_the_owner_and_the_agent() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-book-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut app, "nav-book");
        assert!(app.place == Place::Book && ui.rect_of("export-epub").is_none());
        for (key, text) in pdf::tests::sample() {
            app.select(key);
            app.draft.set_text(&text);
            click(&mut ui, &mut app, "save");
        }
        click(&mut ui, &mut app, "nav-book");
        click(&mut ui, &mut app, "export-epub");
        let files = app.home.join("Exports/Night");
        let desk = app.store.join("Night/Desk");
        until(&mut ui, &mut app, "the EPUB", |_| {
            files.join("Rain.epub").is_file()
        });
        until(&mut ui, &mut app, "the notice", |app| {
            app.status.starts_with("Exported Rain.epub")
        });
        assert!(ui.rect_of("show-exports").is_some());
        assert!(ui.rect_of("layout-from").is_some() && ui.rect_of("layout-to").is_some());
        app.book.only = Some((2, 2));
        click(&mut ui, &mut app, "export-epub");
        until(&mut ui, &mut app, "a part", |_| {
            files.join("Rain - 2.epub").is_file()
        });
        until(&mut ui, &mut app, "the part", |app| !app.book.busy());
        app.book.only = None;

        let say = |file: &str, text: &str| fs::write(desk.join(file), text);
        let answer = || fs::read_to_string(desk.join("Result.txt")).unwrap_or_default();
        say("Layout.txt", "size = 99")?;
        until(&mut ui, &mut app, "a mistake", |_| {
            answer().contains("line 1: size")
        });
        assert_eq!(app.book.layout.size, 11.);
        say("Layout.txt", "size = 12\nauthor = Me")?;
        until(&mut ui, &mut app, "the layout", |_| {
            answer().contains("in use.")
        });
        assert!(app.book.layout.size == 12. && app.book.layout.author == "Me");
        click(&mut ui, &mut app, "layout-undo");
        assert_eq!(app.book.layout.size, 11.);
        until(&mut ui, &mut app, "the file", |_| {
            fs::read_to_string(desk.join("Layout.txt")).is_ok_and(|t| t.contains("size = 11\n"))
        });
        say("Export.txt", "book = Snow\nformats = epub")?;
        until(&mut ui, &mut app, "an answer", |_| {
            answer().contains("no book `Snow`")
        });
        assert!(answer().contains("Rain") && !desk.join("Export.txt").exists());
        if pdf::typst().is_none() {
            return Ok(());
        }
        say(
            "Export.txt",
            "formats = pdf-dark, preview-dark\npages = 3-4",
        )?;
        until(&mut ui, &mut app, "pictures", |_| {
            answer().contains("Look at")
        });
        assert!(files.join("Rain (dark).pdf").is_file());
        assert!(desk.join("Pages/Book preview 2.png").is_file());
        assert!(!desk.join("Pages/Book preview 3.png").exists());
        click(&mut ui, &mut app, "nav-book");
        until(&mut ui, &mut app, "the preview", |_| true);
        for _ in 0..50 {
            frames(&mut ui, &mut app);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        click(&mut ui, &mut app, "page-back");
        app.leave();
        app.open("Night");
        assert_eq!(app.book.layout.size, 11.);
        Ok(())
    }

    fn run(dir: &std::path::Path, args: &[&str]) -> io::Result<()> {
        let output = Command::new("git").current_dir(dir).args(args).output()?;
        assert!(output.status.success(), "{args:?}: {output:?}");
        Ok(())
    }

    #[test]
    fn a_series_is_written_on_two_devices() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-devices-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        run(&dir.0, &["init", "-q", "--bare", "Night.git"])?;
        let url = dir.0.join("Night.git").to_string_lossy().into_owned();
        let [mut one, mut two] = ["one", "two"].map(|device| Writer {
            home: dir.0.join(device).join("Fiction"),
            store: dir.0.join(device).join("store"),
            ..Default::default()
        });
        fs::create_dir(dir.0.join("one"))?;
        fs::create_dir(dir.0.join("two"))?;
        assert!(series::import(&two.home, "Night", &url).is_err(), "empty");
        assert_eq!(fs::read_dir(&two.home)?.count(), 0);

        let mut ui = Ui::new(Theme::dark());
        one.open("Night");
        let root = one.series.as_ref().expect("series").root.clone();
        run(&root, &["remote", "add", "origin", &url])?;
        one.origin = series::origin(&root);
        let write = |ui: &mut Ui, app: &mut Writer, key: &str, text: &str| {
            app.select(key.into());
            app.draft.set_text(text);
            click(ui, app, "save");
        };
        let idle = |app: &Writer| {
            app.backup.is_none() && !app.behind && !app.look_for_pages && !app.backup_again
        };
        let (abc, mara, old) = ("World/ABC.md", "Characters/Mara.md", "Plans/Old.md");
        write(&mut ui, &mut one, abc, "Dark\n");
        write(&mut ui, &mut one, mara, "A boxer");
        write(&mut ui, &mut one, old, "Old");
        until(&mut ui, &mut one, "the first backup", idle);
        assert_eq!(one.backup_error, None);

        click(&mut ui, &mut two, "import-series");
        ui.push_event(InputEvent::Text("git@localhost:".into()));
        frames(&mut ui, &mut two);
        let address = two.remote.id();
        press_on(&mut ui, &mut two, address, "address", MouseButton::Left);
        ui.push_event(InputEvent::KeyDown {
            key: Key::End,
            repeat: false,
        });
        ui.push_event(InputEvent::Paste("Night.git".into()));
        frames(&mut ui, &mut two);
        assert_eq!(two.remote.text, "git@localhost:Night.git");
        assert_eq!(two.title.text, "Night");
        two.remote.set_text("");
        two.title.set_text("");
        click(&mut ui, &mut two, "import-yes");
        assert!(two.importing.is_none() && !two.problem.is_empty());
        let mut start = true;
        ui.frame(
            &mut Then(&mut two, |app, cx| {
                if std::mem::take(&mut start) {
                    app.import(cx, "Night".into(), url.clone());
                }
            }),
            SMALLEST,
            1.,
            0.,
        );
        until(&mut ui, &mut two, "the import", |app| {
            app.series.is_some() && idle(app)
        });
        assert!(two.dialog.is_none() && !two.failed, "{}", two.status);
        assert_eq!(two.series.as_ref().expect("series").pages.len(), 3);
        assert!(series::importable(&two.home, "Night", "git@localhost:n.git").is_err());

        one.select(mara.into());
        write(&mut ui, &mut two, mara, "A retired boxer");
        two.series
            .as_mut()
            .expect("series")
            .change(&[old.to_owned()], &[])?;
        until(&mut ui, &mut two, "the backup", idle);
        write(&mut ui, &mut two, "World/Bar.md", "Loud");
        until(&mut ui, &mut two, "the backup", idle);
        one.select(mara.into());
        one.look_for_pages = true;
        until(&mut ui, &mut one, "the pages", idle);
        assert_eq!(
            (&*one.backup_error.clone().unwrap_or_default(), one.failed),
            ("", false)
        );
        assert_eq!(one.draft.text, "A retired boxer");
        let desk = one.store.join("Night/Desk/Accepted");
        assert_eq!(fs::read_to_string(desk.join("World/Bar.md"))?, "Loud");
        assert!(!desk.join(old).exists() && !one.series.as_ref().expect("series").has(old));

        write(&mut ui, &mut two, abc, "Dark and cold\n");
        until(&mut ui, &mut two, "the backup", idle);
        one.select("World/Bar.md".into());
        one.draft.set_text("Quiet");
        write(&mut ui, &mut one, abc, "Dark and wet\n");
        until(&mut ui, &mut one, "the merge", idle);
        assert_eq!(one.backup_error, None);
        assert!(
            one.failed && one.status.contains("another device: ABC."),
            "{}",
            one.status
        );
        let series = one.series.as_ref().expect("series");
        assert_eq!(series.pages[abc], "Dark and cold\n");
        assert_eq!((&*one.key, &*one.draft.text), (abc, "Dark and wet\n"));
        assert_eq!(series.drafts["World/Bar.md"].text, "Quiet");
        click(&mut ui, &mut one, "save");
        until(&mut ui, &mut one, "the backup", idle);
        two.look_for_pages = true;
        until(&mut ui, &mut two, "the pages", idle);
        let (a, b) = (
            &one.series.as_ref().expect("series").pages,
            &two.series.as_ref().expect("series").pages,
        );
        assert!(a == b && a[abc] == "Dark and wet\n", "{a:?} {b:?}");

        let mut other = Series::open(&dir.0.join("two/Fiction"), "Day")?;
        other.save(abc, "Light")?;
        run(&other.root, &["remote", "add", "origin", &url])?;
        assert!(series::sync(&other.root)?);
        assert!(other.pull().is_err() && other.pages[abc] == "Light");
        Ok(())
    }

    #[test]
    fn a_page_that_one_device_deleted_and_the_other_changed_stays() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-stays-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        run(&dir.0, &["init", "-q", "--bare", "Night.git"])?;
        let url = dir.0.join("Night.git").to_string_lossy().into_owned();
        let [a, b, c, d] =
            ["World/A.md", "World/B.md", "World/C.md", "World/D.md"].map(str::to_owned);
        let mut one = Series::open(&dir.0.join("one"), "Night")?;
        for key in [&a, &b, &c] {
            one.save(key, &format!("A long enough text of {key} to follow"))?;
        }
        run(&one.root, &["remote", "add", "origin", &url])?;
        assert!(!series::sync(&one.root)?);
        series::import(&dir.0.join("two"), "Night", &url)?;
        let mut two = Series::open(&dir.0.join("two"), "Night")?;
        one.change(std::slice::from_ref(&a), &[(c.clone(), d.clone())])?;
        one.save(&b, "Changed here")?;
        assert!(!series::sync(&one.root)?);
        two.save(&a, "Changed there")?;
        two.change(
            std::slice::from_ref(&b),
            &[(c.clone(), "World/E.md".into())],
        )?;
        assert!(series::sync(&two.root)?);
        two.pull()?;
        assert_eq!(two.pages[&a], "Changed there");
        assert_eq!(two.pages[&b], "Changed here");
        assert!(two.has(&d) && two.has("World/E.md") && !two.has(&c));
        two.save(&a, "Saving works after it")?;
        assert!(!series::sync(&two.root)?);
        assert!(series::sync(&one.root)?);
        one.pull()?;
        assert_eq!(one.pages, two.pages);
        Ok(())
    }

    #[test]
    fn an_address_names_its_series() {
        for (url, name) in [
            ("git@github.com:me/Night.git", "Night"),
            ("https://example.com/me/night-sea/", "night-sea"),
            ("git@host:Night", "Night"),
            ("", ""),
        ] {
            assert_eq!(series::name_in(url), name);
        }
    }

    #[test]
    fn a_backup_address_can_be_corrected() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-origin-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let series = Series::open(&dir.0, "Night")?;
        assert_eq!(series::origin(&series.root), None);
        assert!(series::connect(&series.root, "/tmp/here").is_err());
        for address in ["git@localhost:typo.git", "git@localhost:night.git"] {
            series::connect(&series.root, address)?;
            assert_eq!(series::origin(&series.root).as_deref(), Some(address));
        }
        Ok(())
    }

    #[test]
    fn paths_stay_under_the_series() {
        for value in ["", "..", ".git", "a/b", "/tmp", "a\nb"] {
            assert!(series::page(0, value, "Title").is_err());
            assert!(series::page(1, "", value).is_err());
        }
        assert_eq!(series::page(3, "", "Arc").expect("plan"), "Plans/Arc.md");
        assert_eq!(
            series::page(3, "Book", "Arc").expect("plan"),
            "Stories/Book/Plans/Arc.md"
        );
    }

    fn has(app: &Writer, key: &str) -> bool {
        app.series.as_ref().expect("series").art.contains(key)
    }

    #[test]
    fn a_picture_goes_from_a_file_to_a_page_and_follows_its_names() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-picture-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let file = dir.0.join("a ship.bmp.jpg");
        let sample = art::tests::sample(300, 200);
        fs::write(&file, art::jpeg(&sample).map_err(io::Error::other)?)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let mut ui = Ui::new(Theme::dark());
        let page = "World/Merlin.md";
        app.select(page.into());
        app.draft.set_text("A ship.\n\nIt flies.");
        click(&mut ui, &mut app, "save");

        click(&mut ui, &mut app, "add-picture");
        click(&mut ui, &mut app, "picture-yes");
        assert!(!app.problem.is_empty() && app.dialog.is_some(), "no file");
        app.ask_picture(true, Some(file), None);
        assert_eq!(app.adding.name.text, "a ship.bmp");
        app.adding.name.set_text("The Merlin");
        app.adding.about.set_text("A grey ship");
        app.adding.caption.set_text("In dock");
        click(&mut ui, &mut app, "picture-yes");
        until(&mut ui, &mut app, "the picture", |app| app.dialog.is_none());
        assert!(!app.failed, "{}", app.status);
        let picture = "Pictures/The Merlin.jpg";
        assert!(has(&app, picture) && app.dirty());
        assert_eq!(
            app.draft.text,
            "A ship.\n\nIt flies.\n\n![A grey ship](../Pictures/The%20Merlin.jpg \"In dock\")"
        );
        click(&mut ui, &mut app, "save");
        app.shown = Shown::Read;
        frames(&mut ui, &mut app);
        let desk = app.store.join("Night/Desk/Accepted");
        assert!(desk.join(picture).is_file(), "the chat sees it");

        // The same name again, and a file that is no picture.
        app.ask_picture(false, Some(dir.0.join("store")), None);
        app.adding.name.set_text("the merlin");
        click(&mut ui, &mut app, "picture-yes");
        assert!(app.problem.contains("already"), "{}", app.problem);
        app.adding.name.set_text("Folder");
        click(&mut ui, &mut app, "picture-yes");
        until(&mut ui, &mut app, "an answer", |app| {
            app.problem.contains("Cannot read")
        });
        click(&mut ui, &mut app, "picture-no");

        // A model belongs to its page, and both follow a new name.
        let model = "Models/World/Merlin.blend";
        let series = app.series.as_mut().expect("series");
        series.save_art(&[(model, b"BLENDER")], false)?;
        assert!(series.save_art(&[(model, b"BLENDER 2")], false).is_err());
        series.save_art(&[(model, b"BLENDER 2")], true)?;
        let rename = |key: &str, to: &str| changes::Change {
            key: key.into(),
            to: Some(to.into()),
            on: true,
        };
        let mut done = Err("not run".to_owned());
        let changes = [
            rename(page, "World/The Merlin.md"),
            rename(picture, "Pictures/In dock.jpg"),
        ];
        let mut first = true;
        ui.frame(
            &mut Then(&mut app, |app, cx| {
                if std::mem::take(&mut first) {
                    done = app.apply(cx, &changes);
                }
            }),
            SMALLEST,
            1.,
            0.,
        );
        done.map_err(io::Error::other)?;
        assert!(has(&app, "Models/World/The Merlin.blend") && !has(&app, model));
        assert!(
            app.draft
                .text
                .contains("](../Pictures/In%20dock.jpg \"In dock\")")
        );
        let series = app.series.as_ref().expect("series");
        assert!(series.pages["World/The Merlin.md"].contains("In%20dock.jpg"));
        assert_eq!(
            art::shown_on(&series.pages, "Pictures/In dock.jpg"),
            ["World/The Merlin.md"]
        );

        click(&mut ui, &mut app, "nav-art");
        click(&mut ui, &mut app, "art-Pictures/In dock.jpg");
        assert_eq!(app.art_key, "Pictures/In dock.jpg");
        assert!(rect(&ui, "art-shown", "the picture").height > 200.);
        click(&mut ui, &mut app, "art-delete");
        assert!(app.dialog.is_some());
        app.dialog = None;
        let series = app.series.as_mut().expect("series");
        series.change(
            &["World/The Merlin.md".into(), "Pictures/In dock.jpg".into()],
            &[],
        )?;
        assert!(
            series.art.is_empty() && !series.root.join("Models/World/The Merlin.blend").exists()
        );
        frames(&mut ui, &mut app);
        assert!(app.art_key.is_empty() && !app.failed, "{}", app.status);

        // A link in the series isn't followed.
        let series = app.series.as_ref().expect("series");
        fs::create_dir_all(series.root.join("Pictures"))?;
        std::os::unix::fs::symlink("/etc/hostname", series.root.join("Pictures/Link.jpg"))?;
        assert!(art::read(&series.root, "Pictures/Link.jpg").is_err());
        drop(app);
        let series = Series::open(&dir.0.join("Fiction"), "Night")?;
        assert!(series.art.is_empty(), "{:?}", series.art);
        Ok(())
    }

    /// Runs again in a process of its own, with a PATH that has git alone.
    #[test]
    fn without_blender_pictures_work_and_the_rest_says_what_to_install() -> io::Result<()> {
        use tess_code::models::ModelTask;
        const HERE: &str = "FICTION_WITHOUT_BLENDER";
        let Some(dir) = std::env::var_os(HERE).map(PathBuf::from) else {
            let name = format!("writer-bare-{}", std::process::id());
            let dir = Temp(std::env::temp_dir().join(name));
            fs::create_dir(&dir.0)?;
            let git = tess_code::find_program("git").ok_or(io::ErrorKind::NotFound)?;
            std::os::unix::fs::symlink(git, dir.0.join("git"))?;
            let run = Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "tests::without_blender_pictures_work_and_the_rest_says_what_to_install",
                ])
                .env("PATH", &dir.0)
                .env("HOME", &dir.0)
                .env(HERE, &dir.0)
                .output()?;
            let said = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success() && said.contains("1 passed"), "{said}");
            return Ok(());
        };
        assert!(!tess_code::has_blender());
        let mut app = Writer {
            home: dir.join("Fiction"),
            store: dir.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut app, "nav-art");
        frames(&mut ui, &mut app);
        rect(&ui, "art-no-blender", "what to install");
        let bytes = art::jpeg(&art::tests::sample(300, 200)).map_err(io::Error::other)?;
        let series = app.series.as_mut().expect("series");
        series.save_art(&[("Pictures/Ship.jpg", &bytes)], false)?;
        click(&mut ui, &mut app, "art-Pictures/Ship.jpg");
        rect(&ui, "art-shown", "the picture");
        assert!(!app.failed, "{}", app.status);

        let root = app.master.as_ref().expect("the chat").root().to_owned();
        let studio = studio::Studio::open(&root, false)?;
        let guide = studio.ask("", ModelTask::Guide).expect("the guide");
        assert!(guide.contains("Blender isn't installed here"));
        let script = ModelTask::Run { script: "1".into() };
        let error = studio.ask("Art/Ideas/Ship.blend", script).expect_err("no");
        assert!(error.contains("sudo pacman -S blender"), "{error}");
        Ok(())
    }

    /// Goes the whole way in a series of its own, as far as Blender and typst are installed. The results are
    /// written to the folder `FICTION_SEE`.
    #[test]
    fn a_model_becomes_a_picture_on_a_page_and_in_the_books() -> io::Result<()> {
        use tess_code::models::{ModelTask, Still};
        if !tess_code::has_blender() {
            return Ok(());
        }
        let dir = Temp(std::env::temp_dir().join(format!("writer-art-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut app = Writer {
            home: dir.0.join("Fiction"),
            store: dir.0.join("store"),
            ..Default::default()
        };
        app.open("Night");
        let chapter = "Stories/One/Chapters/01 - The Dock.md";
        let series = app.series.as_mut().expect("series");
        series.save("World/The Lamp.md", "A brass lamp.")?;
        series.save(chapter, "She put the lamp down.\n\nIt went out.")?;
        let master = app.master.as_mut().expect("the chat");
        master.bring(&series.pages)?;
        let desk = master.root().to_owned();
        master.studio = Some(studio::Studio::open(&desk, false)?);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut app);

        let run = |script: &str| ModelTask::Run {
            script: script.into(),
        };
        let render = |settings: &[(&str, &str)]| {
            let mut still = Still::default();
            for (name, value) in settings {
                still.set(name, value).expect(name);
            }
            ModelTask::Render(still)
        };
        fn ask(app: &Writer, file: &str, task: ModelTask) -> Result<String, String> {
            let studio = app.master.as_ref().and_then(|m| m.studio.as_ref());
            studio.expect("the tools").ask(file, task)
        }
        let (model, saved) = (
            "Art/Models/World/The Lamp.blend",
            "Models/World/The Lamp.blend",
        );
        let script = "brass = shapes.material('Brass', '#b08d3c', metallic=1, roughness=.35)
foot = shapes.lathe('Foot', [(.12, 0), (.13, .02), (.03, .05), (.025, .2), (.06, .24)], sides=24, material=brass, smooth=True)
shapes.sphere('Glass', .07, segments=24, rings=14, location=(0, 0, .29), material=shapes.material('Glow', '#ffd890', glow=3), parent=foot, smooth=True)";
        ask(&app, model, run(script)).map_err(io::Error::other)?;
        until(&mut ui, &mut app, "the model", |app| {
            app.front_tab() == Some(tabs::Tab::File(model.into())) || {
                let master = app.master.as_ref().expect("the chat");
                master.front() == Some(model)
            }
        });
        // A script that fails, and one that the owner takes back.
        assert!(ask(&app, model, run("shapes.part('Gone')")).is_err());
        ask(&app, model, run("shapes.remove('Glass')")).map_err(io::Error::other)?;
        app.place = Place::Chat;
        click(&mut ui, &mut app, "art-undo");
        assert!(!app.failed, "{}", app.status);
        let heard = ask(&app, model, ModelTask::Info).map_err(io::Error::other)?;
        assert!(
            heard.contains("took back") && heard.contains("Glass"),
            "{heard}"
        );
        click(&mut ui, &mut app, "art-save");
        assert!(!app.failed && has(&app, saved), "{}", app.status);
        assert!(!desk.join(model).exists() && desk.join("Accepted").join(saved).is_file());

        // Pictures of the saved model, in every style.
        let source = format!("Accepted/{saved}");
        for style in ["render", "ink", "pencil", "wash", "silhouette"] {
            let to = format!("Art/Pictures/Lamp in {style}.jpg");
            let task = render(&[
                ("style", style),
                ("to", &to),
                ("size", "480x360"),
                ("from", "-35 15"),
            ]);
            ask(&app, &source, task).map_err(io::Error::other)?;
            assert!(ask(&app, &source, render(&[("to", "Accepted/Pictures/x.jpg")])).is_err());
            until(&mut ui, &mut app, "the picture", |app| {
                app.master.as_ref().and_then(|m| m.front()) == Some(&*to)
            });
            click(&mut ui, &mut app, "art-save");
            assert!(!app.failed, "{}", app.status);
            let key = format!("Pictures/Lamp in {style}.jpg");
            let scene = art::sources_of(&key).swap_remove(0);
            assert!(has(&app, &key) && has(&app, &scene), "{style}");
        }
        let root = app.series.as_ref().expect("series").root.clone();
        let picture = "Pictures/Lamp in ink.jpg";
        let before = [picture, "Pictures/Lamp in ink.blend"].map(|key| fs::read(root.join(key)));
        let [before, scene] = before;

        // Another version starts from the saved one, and replaces it only when the owner says so.
        let old = fs::read(root.join(saved))?;
        let heard = ask(
            &app,
            model,
            run("shapes.part('Foot').scale = (1, 1, 1)
shapes.remove('Glass')"),
        );
        assert!(
            heard
                .map_err(io::Error::other)?
                .contains("started from the saved model")
        );
        assert_eq!(fs::read(root.join(saved))?, old);
        until(&mut ui, &mut app, "the model", |app| {
            app.master.as_ref().and_then(|m| m.front()) == Some(model)
        });
        click(&mut ui, &mut app, "art-save");
        assert!(!app.failed, "{}", app.status);
        assert_ne!(fs::read(root.join(saved))?, old);
        assert_eq!(fs::read(root.join(picture))?, before?, "pictures stay");
        assert_eq!(fs::read(root.join("Pictures/Lamp in ink.blend"))?, scene?);

        // Two saved models and somebody in one scene, which is saved with its picture.
        let crate_ = "Art/Models/World/The Crate.blend";
        let series = app.series.as_mut().expect("series");
        series.save("World/The Crate.md", "A crate.")?;
        let master = app.master.as_mut().expect("the chat");
        master.bring(&series.pages)?;
        let script = "shapes.box('Box', (.8, .8, .7), location=(0, 0, .35), material='Wood')";
        ask(&app, crate_, run(script)).map_err(io::Error::other)?;
        until(&mut ui, &mut app, "the model", |app| {
            app.master.as_ref().and_then(|m| m.front()) == Some(crate_)
        });
        click(&mut ui, &mut app, "art-save");
        assert!(!app.failed, "{}", app.status);
        let scene = "Art/Pictures/The hall.blend";
        let script = "box = shapes.use('Accepted/Models/World/The Crate.blend')
lamp = shapes.use('Accepted/Models/World/The Lamp.blend', location=(0, 0, .7))
top, way = shapes.surface(shapes.part('The Lamp/Foot'), (.05, 0))
shapes.figure('Mara', location=(.1, -.75, 0), turn=180, right_hand=top, looks=top, hair='bun')
shapes.light('Lamp', (-3, -3, 3), look=(0, 0, 1), power=300)
shapes.camera((3, -2, 1.5), look=(0, -.3, .9))";
        ask(&app, scene, run(script)).map_err(io::Error::other)?;
        ask(
            &app,
            scene,
            render(&[("style", "ink"), ("size", "480x360")]),
        )
        .map_err(io::Error::other)?;
        let hall = "Art/Pictures/The hall.jpg";
        until(&mut ui, &mut app, "the picture", |app| {
            app.master.as_ref().and_then(|m| m.front()) == Some(hall)
        });
        click(&mut ui, &mut app, "art-save");
        assert!(!app.failed, "{}", app.status);
        assert!(has(&app, "Pictures/The hall.jpg") && has(&app, "Pictures/The hall.blend"));
        assert!(!desk.join(scene).exists() && !desk.join(hall).exists());

        // A flat drawing with a view of a model in it, which is saved with what it was drawn from.
        let sheet = "Art/Pictures/The plan.svg";
        let drawing = "<svg viewBox='0 0 400 300' color='#123'>
<paper/><model src='Art/Models/World/The Crate.blend' x='40' y='40' width='200' height='200'/>
<measure/><image href='Accepted/Pictures/The hall.jpg' x='260' y='40' width='120' height='90'/>
<label part='Box' x='270' y='200'>Wood</label></svg>";
        ask(&app, crate_, run("print('once more')")).map_err(io::Error::other)?;
        fs::write(desk.join(sheet), drawing)?;
        ask(&app, sheet, render(&[("size", "400x300")])).map_err(io::Error::other)?;
        let plan = "Art/Pictures/The plan.jpg";
        until(&mut ui, &mut app, "the drawing", |app| {
            app.master.as_ref().and_then(|m| m.front()) == Some(plan)
        });
        click(&mut ui, &mut app, "art-save");
        assert!(!app.failed, "{}", app.status);
        let kept = fs::read_to_string(root.join("Pictures/The plan.svg"))?;
        assert_eq!(kept, drawing.replace("Art/Models", "Accepted/Models"));
        assert!(has(&app, "Pictures/The plan.jpg") && !has(&app, "Pictures/The plan.blend"));
        assert!(!desk.join(sheet).exists() && !desk.join(plan).exists());

        // The same picture from a model takes the drawing away, and the history keeps it.
        ask(&app, scene, run("print('again')")).map_err(io::Error::other)?;
        ask(&app, scene, render(&[("to", plan), ("size", "320x240")])).map_err(io::Error::other)?;
        until(&mut ui, &mut app, "the other picture", |app| {
            app.master.as_ref().and_then(|m| m.front()) == Some(plan)
        });
        click(&mut ui, &mut app, "art-save");
        assert!(!app.failed, "{}", app.status);
        assert!(has(&app, "Pictures/The plan.blend") && !has(&app, "Pictures/The plan.svg"));
        assert!(!root.join("Pictures/The plan.svg").exists());

        // On pages, and in the books.
        let series = app.series.as_mut().expect("series");
        let figures = ["render", "ink", "pencil", "wash", "silhouette"].map(|style| {
            let key = format!("Pictures/Lamp in {style}.jpg");
            art::markdown(
                chapter,
                &key,
                "A lamp",
                &format!("In {style}"),
                art::Fit::Text,
            )
        });
        // As the agent is told to write it.
        let plain = figures[1]
            .replace("%20", " ")
            .replace("](", "](<")
            .replace(" \"In", "> \"In");
        let text = format!(
            "She put the lamp down.\n\n![Mara](../../../Pictures/The%20hall.jpg)\n\n{plain}\n\n{}\n\nIt went out.",
            figures.join("\n\n")
        );
        series.save(chapter, &text)?;
        assert_eq!(art::shown_on(&series.pages, picture), [chapter]);
        app.book.changed();
        app.place = Place::Book;
        frames(&mut ui, &mut app);
        if tess_code::find_program("typst").is_none() {
            return Ok(());
        }
        click(&mut ui, &mut app, "export-all");
        until(&mut ui, &mut app, "the files", |app| {
            !app.book.busy() && !app.status.is_empty()
        });
        assert!(!app.failed, "{}", app.status);
        let mut files = Vec::new();
        let mut folders = vec![dir.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                let end = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default();
                if path.is_dir() {
                    folders.push(path);
                } else if ["pdf", "epub"].contains(&end) {
                    files.push(path);
                }
            }
        }
        assert_eq!(files.len(), 3, "{files:?}");
        for file in &files {
            assert!(
                fs::metadata(file)?.len() > 60_000,
                "{file:?} has the pictures"
            );
            if let Some(see) = std::env::var_os("FICTION_SEE") {
                fs::copy(
                    file,
                    PathBuf::from(see).join(file.file_name().expect("a name")),
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_picture_that_two_devices_changed_is_kept_twice() -> io::Result<()> {
        let dir = Temp(std::env::temp_dir().join(format!("writer-both-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        run(&dir.0, &["init", "-q", "--bare", "Night.git"])?;
        let url = dir.0.join("Night.git").to_string_lossy().into_owned();
        let (picture, model) = ("Pictures/Ship.jpg", "Models/World/Ship.blend");
        let mut one = Series::open(&dir.0.join("one"), "Night")?;
        run(&one.root, &["remote", "add", "origin", &url])?;
        one.save("World/Ship.md", "A ship")?;
        one.save_art(
            &[(picture, b"\xff\xd8\xff first"), (model, b"first")],
            false,
        )?;
        assert!(!series::sync(&one.root)?);
        series::import(&dir.0.join("two"), "Night", &url)?;
        let mut two = Series::open(&dir.0.join("two"), "Night")?;
        assert!(two.art.contains(picture) && two.art.contains(model));

        two.save_art(&[(picture, b"\xff\xd8\xff two"), (model, b"two")], true)?;
        two.save_art(&[("Pictures/New.jpg", b"two")], false)?;
        assert!(!series::sync(&two.root)?);
        one.save_art(&[(picture, b"\xff\xd8\xff one"), (model, b"one")], true)?;
        one.save_art(&[("Pictures/New.jpg", b"one")], false)?;
        assert!(series::sync(&one.root)?, "there is something to bring in");
        let kept = one.pull()?.into_iter().collect::<Vec<_>>();
        let others = [
            "Models/World/Ship - other version.blend",
            "Pictures/New - other version.jpg",
            "Pictures/Ship - other version.jpg",
        ];
        assert_eq!(kept, others);
        assert_eq!(art::read(&one.root, picture)?, b"\xff\xd8\xff two");
        assert_eq!(art::read(&one.root, others[2])?, b"\xff\xd8\xff one");
        assert_eq!(art::read(&one.root, others[0])?, b"one");
        assert!(others.iter().all(|key| one.art.contains(*key)));

        // One device deletes what the other changes.
        assert!(!series::sync(&one.root)?);
        two.change(&[picture.into()], &[])?;
        two.save_art(&[(model, b"two again")], true)?;
        assert!(series::sync(&two.root)?);
        two.pull()?;
        assert!(!two.art.contains(picture) && two.art.contains(others[2]));
        assert!(!series::sync(&two.root)?);
        one.change(&["World/Ship.md".into()], &[])?;
        assert!(series::sync(&one.root)?);
        one.pull()?;
        assert!(one.art.contains(model), "the changed model stays");
        Ok(())
    }
}
