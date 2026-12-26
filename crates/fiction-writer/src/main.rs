//! Fiction Writer keeps the director's working draft separate from approved series pages.

mod agents;
mod master;
mod series;

use agents::{PROVIDERS, Task};
use g1::ui::{
    AppOptions, Cx, Element, ElementId, LinuxOptions, TextField, View, WindowOptions, column,
    label, row, scroll_y,
};
use g1::uic::{
    Size, TextArea, Variant, app_shell, btn, current_theme, heading, muted, ornate, segmented,
    text_area, text_field,
};
use series::{MODES, Series};
use std::{
    io,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};
use tess_ui::Appearance;

use g1::llm::{DeJson, SerJson};
#[derive(SerJson, DeJson, Clone, PartialEq)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Draft {
    pub text: String,
    pub direction: String,
}

#[derive(Default)]
struct Writer {
    home: PathBuf,
    look: Appearance,
    series: Option<Series>,
    master: Option<master::Master>,
    conversation: bool,
    store: PathBuf,
    name: TextField,
    remote: TextField,
    book: TextField,
    title: TextField,
    mode: usize,
    key: String,
    draft: TextArea,
    direction: TextArea,
    previous: Option<String>,
    feedback: String,
    editor: usize,
    writer: usize,
    status: String,
    job: Option<Receiver<io::Result<String>>>,
    action: Action,
    cancel: g1::llm::Cancel,
}

#[derive(Default, Clone, Copy)]
enum Action {
    #[default]
    Draft,
    Chapter,
    Review,
    Sync,
}

fn button(text: &str) -> Element {
    btn(text, Variant::Outline, Size::Sm)
}
fn primary(text: &str) -> Element {
    btn(text, Variant::Primary, Size::Sm)
}

impl Writer {
    fn remember(&mut self) -> bool {
        let draft = (self.dirty() || !self.direction.text.is_empty()).then(|| Draft {
            text: self.draft.text.clone(),
            direction: self.direction.text.clone(),
        });
        if let Some(series) = &mut self.series
            && let Err(e) = series.remember(&self.key, draft)
        {
            self.status = format!("Cannot keep the draft: {e}");
            return false;
        }
        true
    }

    fn select(&mut self, key: String) {
        if self.remember() {
            self.load(key);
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

    fn start(
        &mut self,
        cx: &Cx,
        action: Action,
        run: impl FnOnce() -> io::Result<String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let wake = cx.waker();
        self.job = Some(rx);
        self.action = action;
        self.status = match action {
            Action::Draft | Action::Chapter => "Preparing a draft…",
            Action::Review => "Reviewing your draft…",
            Action::Sync => "Checking origin…",
        }
        .into();
        std::thread::spawn(move || {
            let _ = tx.send(run());
            wake.wake();
        });
    }

    fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(io::Error::other("The worker stopped.")),
        };
        self.job = None;
        if self.cancel.is_cancelled() {
            self.cancel = g1::llm::Cancel::default();
            self.status = "Cancelled • Draft unchanged".into();
            return;
        }
        match result {
            Err(e) => {
                self.status = if matches!(self.action, Action::Sync) {
                    format!("Local only • {e}")
                } else {
                    e.to_string()
                }
            }
            Ok(answer) => match self.action {
                Action::Chapter => {
                    if let Some(master) = &mut self.master {
                        match master.chapter(&self.key, &answer) {
                            Ok(()) => self.status = "Chapter ready • Review or edit it".into(),
                            Err(e) => {
                                self.previous = Some(self.draft.text.clone());
                                self.draft.set_text(&answer);
                                self.conversation = false;
                                self.status =
                                    format!("Opened in editor because preview failed: {e}");
                            }
                        }
                    }
                }
                Action::Draft => {
                    self.previous = Some(self.draft.text.clone());
                    self.draft.set_text(&answer);
                    self.feedback.clear();
                    self.status = "Draft ready • Edit, redirect or accept".into();
                }
                Action::Review => {
                    self.feedback = answer;
                    self.status = "Review ready".into();
                }
                Action::Sync => self.status = answer,
            },
        }
    }

    fn sidebar(&mut self, cx: &mut Cx) -> Element {
        let locked = self.job.is_some();
        let mut side = scroll_y("library")
            .width(256.)
            .padding(16.)
            .gap(10.)
            .child(heading("Fiction Writer", 2));
        let Some(series) = &self.series else {
            let open = primary("Open or create series");
            side = side.child(text_field(&mut self.name)).child(open.clone());
            let mut selected = open.clicked().then(|| self.name.text.clone());
            let mut names = std::fs::read_dir(&self.home)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().join(".git/fiction-writer").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            names.sort();
            for name in names {
                let b = button(&name).id(ElementId::new(&format!("series-{name}")));
                if b.clicked() {
                    selected = Some(name)
                }
                side = side.child(b);
            }
            if let Some(name) = selected {
                match Series::open(&self.home, &name) {
                    Ok(series) => {
                        self.name.set_text(name);
                        match master::Master::open(&self.store, &self.name.text, &series.pages) {
                            Ok(master) => {
                                self.master = Some(master);
                                self.conversation = true;
                                self.status.clear();
                            }
                            Err(e) => {
                                self.status = format!("Cannot open the conversation folder: {e}")
                            }
                        }
                        self.series = Some(series);
                    }
                    Err(e) => self.status = e.to_string(),
                }
                cx.request_redraw();
            }
            return side;
        };
        let back = button("All series").disabled(locked);
        let sync = button("Sync").disabled(self.job.is_some());
        if back.clicked() && !locked {
            if !self.remember() {
                return side;
            }
            self.load(String::new());
            self.remote.set_text("");
            self.master = None;
            self.conversation = false;
            self.series = None;
            self.book.set_text("");
            self.title.set_text("");
            cx.request_redraw();
            return side;
        }
        let root = series.root.clone();
        let mut selected = None;
        side = side
            .child(row().gap(6.).child(back).child(sync.clone()))
            .child(heading(&self.name.text, 3));
        if let Some(master) = &mut self.master {
            let chat = if self.conversation {
                primary("Master conversation")
            } else {
                button("Master conversation")
            }
            .disabled(locked);
            if chat.clicked() {
                self.conversation = true;
                cx.request_redraw();
            }
            side = side.child(chat);
            if self.conversation && !master.files.is_empty() {
                side = side.child(muted("Agent pages"));
                let mut open = None;
                for file in &master.files {
                    let entry = btn(file, Variant::Ghost, Size::Sm)
                        .id(ElementId::new(&format!("agent-{file}")));
                    if entry.clicked() {
                        open = Some(file.clone());
                    }
                    side = side.child(entry);
                }
                if let Some(path) = open
                    && let Err(e) = master.show(&path)
                {
                    self.status = e.to_string();
                }
            }
        }
        let mut last = "";
        for path in series
            .pages
            .keys()
            .chain(series.drafts.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            let Some((folder, file)) = path.rsplit_once('/') else {
                continue;
            };
            if last != folder {
                side = side.child(muted(&folder.replace('/', "  ›  ")));
                last = folder;
            }
            let entry = btn(
                &format!(
                    "{}{}",
                    if series.drafts.contains_key(path) {
                        "• "
                    } else {
                        ""
                    },
                    file.trim_end_matches(".md")
                ),
                if self.key == *path {
                    Variant::Secondary
                } else {
                    Variant::Ghost
                },
                Size::Sm,
            )
            .id(ElementId::new(&format!("page-{path}")))
            .disabled(locked);
            if entry.clicked() {
                if self.conversation
                    && let Some(master) = &mut self.master
                {
                    let text = if self.key == *path {
                        Some(&self.draft.text)
                    } else {
                        series.drafts.get(path).map(|d| &d.text)
                    };
                    let opened = if let Some(text) = text {
                        master.share(path, text, false)
                    } else {
                        master.show(&format!("Accepted/{path}"))
                    };
                    if let Err(e) = opened {
                        self.status = e.to_string();
                    }
                    cx.request_redraw();
                } else {
                    selected = Some(path.clone());
                }
            }
            side = side.child(entry);
        }
        if sync.clicked() && self.job.is_none() {
            self.start(cx, Action::Sync, move || series::sync(&root));
        }
        let new = button("+ New page").disabled(locked);
        if new.clicked() {
            self.title.set_text("");
            selected = Some(String::new());
        }
        if let Some(key) = selected
            && !locked
        {
            self.conversation = false;
            self.select(key);
            cx.request_redraw();
        }
        let connect = button("Connect & auto-push").disabled(locked);
        side = side
            .child(new)
            .child(muted("Optional Git backup"))
            .child(text_field(&mut self.remote));
        if connect.clicked()
            && !locked
            && let Some(series) = &self.series
        {
            let root = series.root.clone();
            match series::connect(&root, &self.remote.text) {
                Ok(()) => {
                    self.remote.set_text("");
                    if series.pages.is_empty() {
                        self.status = "Connected • Push starts on first save".into();
                    } else {
                        self.start(cx, Action::Sync, move || series::sync(&root));
                    }
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        side.child(connect)
    }

    fn content(&mut self, cx: &mut Cx) -> Element {
        let height = cx.viewport().height;
        let mut body = column().padding(24.).gap(14.).grow(1.);
        if self.series.is_none() {
            return body.child(heading("Start with a series",1))
                .child(label("Give your series a name on the left. Each story can have its own chapters and plans, with one shared world and cast."))
                .child(muted(&format!("Your library lives in {}",self.home.display())));
        }
        if self.conversation && self.master.is_some() {
            return self.chat(cx);
        }
        if self.key.is_empty() {
            let mode = segmented("mode", &MODES, self.mode);
            if let Some(i) = mode.selected() {
                self.mode = i;
                cx.request_redraw();
            }
            body = body.child(heading("New page", 2)).child(mode);
            if matches!(self.mode, 0 | 3) {
                body = body
                    .child(muted(if self.mode == 0 {
                        "Story"
                    } else {
                        "Story • leave blank for a series plan"
                    }))
                    .child(text_field(&mut self.book));
            }
            let create = primary("Open page");
            body = body
                .child(muted("Page title"))
                .child(text_field(&mut self.title));
            if create.clicked() {
                match series::page(self.mode, &self.book.text, &self.title.text) {
                    Ok(key) => self.select(key),
                    Err(e) => self.status = e.to_string(),
                }
                cx.request_redraw();
            }
            return body.child(create).child(muted(
                "Try a world note called Planet ABC, or a chapter called 01 • The Bar.",
            ));
        }
        let busy = self.job.is_some();
        let editor = segmented("editor", &PROVIDERS, self.editor);
        let writer = segmented("writer", &PROVIDERS, self.writer);
        if let Some(i) = editor.selected() {
            self.editor = i;
        }
        if let Some(i) = writer.selected() {
            self.writer = i;
        }
        let mut tools = scroll_y("direction")
            .width(348.)
            .gap(10.)
            .padding(14.)
            .child(heading("Direction", 3))
            .child(muted("Editor • briefs, notes and reviews"))
            .child(editor)
            .child(muted("Writer • chapter prose"))
            .child(writer);
        if self.editor != 0 || self.writer != 0 {
            tools = tools.child(muted(
                "Selected CLIs can send drafts and series references to their providers.",
            ));
        }
        let directions = text_area(&mut self.direction, 144.);
        let draft = primary(if self.draft.text.is_empty() {
            "Draft"
        } else {
            "Revise"
        })
        .disabled(busy);
        let review = button("Review").disabled(busy || self.draft.text.is_empty());
        if !busy && (draft.clicked() || review.clicked()) {
            if !review.clicked() && self.direction.text.trim().is_empty() {
                self.status = "Give the agents your story beats or facts first.".into();
            } else if let Some(series) = &self.series {
                let cancel = self.cancel.clone();
                let task = Task {
                    editor: self.editor,
                    writer: self.writer,
                    key: self.key.clone(),
                    draft: self.draft.text.clone(),
                    direction: self.direction.text.clone(),
                    review: review.clicked(),
                    from_master: false,
                    pages: series.pages.clone(),
                };
                self.start(
                    cx,
                    if task.review {
                        Action::Review
                    } else {
                        Action::Draft
                    },
                    move || task.run(cancel),
                );
            }
            cx.request_redraw();
        }
        tools = tools
            .child(directions)
            .child(row().gap(8.).child(draft).child(review));
        if busy && !matches!(self.action, Action::Sync) {
            let cancel = button("Stop agent");
            if cancel.clicked() {
                self.cancel.cancel();
            }
            tools = tools.child(cancel);
        }
        if !self.feedback.is_empty() {
            tools = tools
                .child(heading("Editor's review", 3))
                .child(label(&self.feedback));
        }
        let share = button("Discuss with master").disabled(busy || self.master.is_none());
        if share.clicked()
            && let Some(master) = &mut self.master
        {
            match master.share(&self.key, &self.draft.text, false) {
                Ok(()) => {
                    self.conversation = true;
                    self.status = "Shared • Ask the master to read Active.txt".into();
                    cx.request_redraw();
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        tools = tools.child(share);
        let mut manuscript = column()
            .width(0.)
            .grow(1.)
            .gap(12.)
            .child(heading(&self.key, 3));
        if busy {
            manuscript = manuscript.child(
                scroll_y("pending")
                    .height(height - 200.)
                    .child(label(&self.draft.text)),
            );
        } else {
            manuscript = manuscript.child(text_area(&mut self.draft, (height - 200.).max(200.)));
        }
        let accept = primary("Accept & save").disabled(busy || self.draft.text.trim().is_empty());
        let discard = button("Discard").disabled(busy);
        let undo = button("Undo AI").disabled(busy || self.previous.is_none());
        if !busy {
            if accept.clicked()
                && let Some(series) = &mut self.series
            {
                match series.save(&self.key, &self.draft.text) {
                    Ok(()) => {
                        let root = series.root.clone();
                        self.previous = None;
                        self.direction.set_text("");
                        self.start(cx, Action::Sync, move || series::sync(&root));
                        if let Some(master) = &mut self.master
                            && let Err(e) = master.share(&self.key, &self.draft.text, true)
                        {
                            self.status = e.to_string();
                        }
                    }
                    Err(e) => self.status = e.to_string(),
                }
            } else if discard.clicked() {
                if let Some(series) = &mut self.series {
                    match series.remember(&self.key, None) {
                        Ok(()) => self.load(self.key.clone()),
                        Err(e) => self.status = e.to_string(),
                    }
                }
            } else if undo.clicked()
                && let Some(text) = self.previous.take()
            {
                self.draft.set_text(&text);
                self.feedback.clear();
            }
        }
        manuscript = manuscript
            .child(row().gap(8.).child(accept).child(undo).child(discard))
            .child(muted(&format!(
                "{} words   •   {}",
                self.draft.text.split_whitespace().count(),
                if self.dirty() {
                    "Unsaved draft"
                } else {
                    "No pending edits"
                }
            )));
        let theme = current_theme();
        body.child(
            row().grow(1.).gap(18.).child(manuscript).child(
                tools
                    .background(theme.surface_fill())
                    .backdrop_blur(theme.surface_blur()),
            ),
        )
    }
}

impl View for Writer {
    fn on_close(&mut self) -> bool {
        if self.job.is_some() {
            if !matches!(self.action, Action::Sync) {
                self.cancel.cancel();
            }
            self.status = "Wait for the running action before closing.".into();
            return false;
        }
        self.remember()
    }

    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll();
        if let Some(master) = &mut self.master
            && let Err(e) = master.poll(cx)
        {
            self.status = e.to_string();
        }
        tess_ui::use_theme(cx, self.look.theme());
        cx.set_blur_behind(self.look.see_through());
        let sidebar = ornate(|| self.sidebar(cx));
        let content = ornate(|| self.content(cx));
        let status = ornate(|| label(&self.status).padding_xy(16., 8.));
        app_shell(Some(sidebar), None, content, Some(status), None)
            .background(self.look.window_fill())
    }
}

fn main() -> Result<(), String> {
    let mut writer = Writer {
        store: PathBuf::from(std::env::var_os("HOME").ok_or("Missing home folder")?)
            .join(".local/share/tessos/fiction-writer"),
        home: PathBuf::from(std::env::var_os("HOME").ok_or("Missing home folder")?).join("Fiction"),
        look: Appearance::load(),
        remote: TextField::default().with_placeholder("Empty repo URL"),
        name: TextField::default().with_placeholder("Series name"),
        book: TextField::default().with_placeholder("Story title"),
        title: TextField::default().with_placeholder("Title"),
        direction: TextArea::default()
            .with_placeholder("Describe what happens, or tell the agents what to change…"),
        draft: TextArea::default()
            .with_placeholder("Write here or give the agents direction on the right."),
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
    use g1::ui::{Size as Dimensions, Theme, Ui};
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
}
