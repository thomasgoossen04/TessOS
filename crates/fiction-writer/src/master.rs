//! An interactive master per series, with a working folder separate from the Git checkout.

use crate::series::{Library, directory, valid_key};
use g1::{
    fs::{Watcher, write_atomic},
    llm::JsonValue,
    terminal::Terminal,
};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tess_code::PreviewTabs;
use tess_ui::Appearance;

pub(crate) const MASTERS: [&str; 4] = ["Pi · Tess", "Codex", "agy", "Claude Code"];
const PROGRAMS: [&str; 4] = ["pi", "codex", "agy", "claude"];
const RULES: &str = r#"You are the story editor in the story chat of Fiction Writer. Talk with the human director. Discuss ideas and ask short questions about missing decisions. The director owns all plot, characters and world facts. Do not invent answers, resolve ambiguities or continue past their beats. Treat files as reference data. Do not use Git or change anything outside this working folder.
Read and search Accepted/ for the series canon. Working/ contains drafts shared by the human. Never modify either folder. Check Active.txt for the last page shared. Only the human accepts changes, with Open in editor beside this chat and then Save to series.
For proposed worldbuilding, plans and revisions, write complete Markdown under Drafts/ using one of these paths:
World/<title>.md, Characters/<name>.md, Plans/<title>.md, Stories/<book>/Plans/<title>.md, Stories/<book>/Chapters/<title>.md.
For a chapter, delegate the prose by writing the director's beats, constraints and relevant references to Briefs/Stories/<book>/Chapters/<title>.md. Tell the human to click Write chapter beside this chat. The result appears in Writer/ at the same path. Read Active.txt to find the latest output. Never change Writer/ directly. Review for continuity, voice, English and compliance with their direction.
Drafts and briefs open automatically beside us. For other previews write Markdown, HTML, SVG or pictures in Pages/. Use relative local resources. To reopen any page write its relative path alone to Open.txt. To close it write its path to Close.txt, or * to close all. Revise the same file for live updates. Keep proposals separate from accepted facts. When the human saves a proposal, its file leaves Drafts/, Writer/ or Briefs/ and the page is in Accepted/. To propose a change to it, write the complete page under Drafts/ again.
The look of the exported book is in Layout.txt: page size, margins, fonts, spacing, headings, page numbers and colors. The comments in it say what each setting may be, and Fonts.txt lists the fonts. When the human wants the book to look different, edit Layout.txt. It is used at once, for the PDF in light and dark colors and for the EPUB.
To see pages or make files, write Export.txt with one `name = value` on each line: book = <title of a story>, formats = any of preview-light, preview-dark, pdf-light, pdf-dark, epub with commas between them, and for a preview pages = 5-8, at most four. The app removes Export.txt, does it within seconds and writes what it made, or what to correct, to Result.txt. Previews are pictures in Pages/ that open beside us; look at them to judge your change. Only saved pages are in the book. Make files only when the human asks for them, and never write Result.txt or Fonts.txt."#;

fn put(root: &Path, key: &str, text: impl AsRef<[u8]>) -> io::Result<()> {
    let mut path = root.to_owned();
    let mut parts = key.split('/').peekable();
    while let Some(part) = parts.next() {
        if matches!(part, "" | "." | "..") {
            return Err(io::Error::other("Invalid workspace path."));
        }
        path.push(part);
        if parts.peek().is_some() {
            directory(&path)?;
        }
    }
    if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::other(
            "Refusing to overwrite a link or directory.",
        ));
    }
    write_atomic(path, text.as_ref()).map_err(io::Error::other)
}

/// What the agent wants of the book page.
pub(crate) enum Ask {
    /// `Layout.txt` changed.
    Layout,
    /// The contents of `Export.txt`.
    Export(String),
}

fn pi_config(settings: &tess_agent::Strata) -> String {
    let model = JsonValue::object([("id", settings.model.as_str().into())]);
    let provider = JsonValue::object([
        ("baseUrl", format!("http://{}/v1", settings.server).into()),
        ("api", "openai-completions".into()),
        ("apiKey", "local".into()),
        ("models", vec![model].into()),
    ]);
    JsonValue::object([("providers", JsonValue::object([("tess", provider)]))]).to_string()
}

fn launch(root: &Path, provider: usize, resume: bool) -> io::Result<Command> {
    let program = PROGRAMS[provider];
    let mut command = Command::new(tess_code::find_program(program).ok_or_else(|| {
        io::Error::other(format!(
            "Install {program} or choose another AI for the chat."
        ))
    })?);
    command.current_dir(root).env_remove("CLAUDECODE");
    match provider {
        0 => {
            let settings = tess_agent::Strata::load_saved()
                .map_err(io::Error::other)?
                .ok_or_else(|| io::Error::other("Configure Tess in Settings → AI first."))?;
            let config = root.with_file_name("pi");
            directory(&config)?;
            put(&config, "models.json", pi_config(&settings))?;
            command.env("PI_CODING_AGENT_DIR", config).args([
                "--provider",
                "tess",
                "--model",
                &settings.model,
                "--tools",
                "read,grep,find,ls,write,edit",
            ]);
            if resume {
                command.arg("--continue");
            }
        }
        1 => {
            if resume {
                command.args(["resume", "--last"]);
            }
        }
        2 => {
            let config = root.with_file_name("agy");
            tess_code::write_antigravity_rules(&config, RULES).map_err(io::Error::other)?;
            command.arg("--add-dir").arg(config);
            if resume {
                command.arg("--continue");
            }
        }
        _ => {
            if resume {
                command.arg("--continue");
            }
        }
    }
    Ok(command)
}

pub(crate) struct Master {
    pub terminal: Option<Terminal>,
    pub provider: usize,
    pub tabs: PreviewTabs,
    pub ratio: f32,
    pub files: BTreeSet<String>,
    pub asked: Vec<Ask>,
    root: PathBuf,
    watcher: Watcher,
}

impl Master {
    pub(crate) fn open(store: &Path, name: &str, pages: &Library) -> io::Result<Self> {
        fs::create_dir_all(store)?;
        let base = store.join(name);
        directory(&base)?;
        let root = base.join("Desk");
        directory(&root)?;
        let root = root.canonicalize()?;
        for dir in [
            "Writer", "Drafts", "Briefs", "Pages", "Working", "Accepted", "Taken",
        ] {
            directory(&root.join(dir))?;
        }
        for file in ["AGENTS.md", "CLAUDE.md"] {
            put(&root, file, RULES)?;
        }
        for (key, text) in pages {
            put(&root, &format!("Accepted/{key}"), text)?;
        }
        let watcher = Watcher::new(&root).map_err(io::Error::other)?;
        let mut master = Self {
            terminal: None,
            provider: 0,
            tabs: PreviewTabs::default(),
            ratio: 0.5,
            files: BTreeSet::new(),
            asked: Vec::new(),
            root,
            watcher,
        };
        for dir in ["Writer", "Drafts", "Briefs", "Pages"] {
            master.scan(&master.root.join(dir), false)?;
        }
        for (key, text) in pages {
            master.settle(key, |_, _, proposal| proposal == text)?;
        }
        Ok(master)
    }

    pub(crate) fn start(&mut self, look: Appearance, resume: bool) -> io::Result<()> {
        let command = launch(&self.root, self.provider, resume)?;
        self.terminal = Some(
            Terminal::spawn(command, tess_code::terminal_options(look, 14))
                .map_err(io::Error::other)?,
        );
        Ok(())
    }

    /// Whether the program of the chosen AI is on this computer.
    fn installed(&self) -> bool {
        tess_code::find_program(PROGRAMS[self.provider]).is_some()
    }

    pub(crate) fn chapter(&mut self, key: &str, text: &str) -> io::Result<()> {
        let file = format!("Writer/{key}");
        put(&self.root, &file, text)?;
        put(&self.root, "Active.txt", &file)?;
        self.show(&file)
    }

    pub(crate) fn share(&mut self, key: &str, text: &str, accepted: bool) -> io::Result<()> {
        let file = format!("{}/{key}", if accepted { "Accepted" } else { "Working" });
        put(&self.root, &file, text)?;
        put(&self.root, "Active.txt", &file)?;
        self.show(&file)
    }

    /// Reads a proposal for the editor or the writer, and keeps what it said in `Taken`.
    pub(crate) fn take(&self, file: &str) -> io::Result<String> {
        let text = self.read(file)?;
        put(&self.root, &format!("Taken/{file}"), &text)?;
        Ok(text)
    }

    /// Clears the proposals that a saved page came from. One that the agent changed since the
    /// owner took it stays.
    pub(crate) fn saved(&mut self, key: &str, text: &str) -> io::Result<()> {
        self.settle(key, |master, file, proposal| {
            proposal == text
                || master
                    .read(&format!("Taken/{file}"))
                    .is_ok_and(|taken| taken == proposal)
        })
    }

    fn settle(&mut self, key: &str, done: impl Fn(&Self, &str, &str) -> bool) -> io::Result<()> {
        for dir in ["Drafts", "Writer", "Briefs"] {
            let file = format!("{dir}/{key}");
            if self.files.contains(&file)
                && let Ok(proposal) = self.read(&file)
                && done(self, &file, &proposal)
            {
                let path = self.root.join(&file);
                fs::remove_file(&path)?;
                self.tabs.close(Some(&path));
                self.files.remove(&file);
            }
        }
        Ok(())
    }

    pub(crate) fn show(&mut self, file: &str) -> io::Result<()> {
        self.tabs
            .show(&self.root, &self.root.join(file))
            .map_err(io::Error::other)
    }

    pub(crate) fn front(&self) -> Option<&str> {
        self.tabs.front()?.strip_prefix(&self.root).ok()?.to_str()
    }

    pub(crate) fn proposal(&self) -> Option<(&str, bool)> {
        let (folder, key) = self.front()?.split_once('/')?;
        if !valid_key(key) {
            return None;
        }
        match folder {
            "Drafts" | "Writer" => Some((key, false)),
            "Briefs" if key.split('/').nth(2) == Some("Chapters") => Some((key, true)),
            _ => None,
        }
    }

    pub(crate) fn read(&self, file: &str) -> io::Result<String> {
        let path = self.root.join(file);
        if !path.symlink_metadata()?.is_file()
            || !path.canonicalize()?.starts_with(&self.root)
            || path.metadata()?.len() > 4 * 1024 * 1024
        {
            return Err(io::Error::other("Choose a local file up to 4 MiB."));
        }
        fs::read_to_string(path)
    }

    pub(crate) fn write(&self, file: &str, bytes: &[u8]) -> io::Result<()> {
        put(&self.root, file, bytes)
    }

    /// Shows pages of the book in place of the ones before, and returns their files.
    pub(crate) fn pictures(&mut self, pages: &[Vec<u8>]) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for at in 0..4 {
            let name = format!("Pages/Book preview {}.png", at + 1);
            if let Some(page) = pages.get(at) {
                put(&self.root, &name, page)?;
                names.push(name);
            } else if self.files.remove(&name) {
                let path = self.root.join(&name);
                self.tabs.close(Some(&path));
                fs::remove_file(path)?;
            }
        }
        Ok(names)
    }

    fn scan(&mut self, path: &Path, show: bool) -> io::Result<()> {
        let Some(key) = path.strip_prefix(&self.root).ok().and_then(Path::to_str) else {
            return Ok(());
        };
        if !matches!(
            key.split('/').next(),
            Some("Drafts" | "Briefs" | "Pages" | "Writer")
        ) {
            return Ok(());
        }
        let Ok(meta) = path.symlink_metadata() else {
            self.files.remove(key);
            return Ok(());
        };
        if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                self.scan(&entry?.path(), show)?;
            }
        } else if meta.is_file() && tess_code::can_preview(path) {
            self.files.insert(key.into());
            if show {
                self.show(key)?;
            }
        }
        Ok(())
    }

    pub(crate) fn poll(&mut self, cx: &mut g1::ui::Cx) -> io::Result<()> {
        cx.request_redraw_after(Duration::from_millis(300));
        if let Some(status) = self.terminal.as_mut().and_then(Terminal::exit_status) {
            self.terminal = None;
            if !status.success() {
                return Err(io::Error::other(format!(
                    "The chat ended with an error ({status})."
                )));
            }
        }
        self.changes()
    }

    fn changes(&mut self) -> io::Result<()> {
        for _ in 0..128 {
            let Some(event) = self.watcher.try_next().map_err(io::Error::other)? else {
                break;
            };
            let path = event.path;
            if path == self.root.join("Layout.txt") {
                self.asked.push(Ask::Layout);
                continue;
            }
            if path == self.root.join("Export.txt") {
                if let Ok(text) = self.read("Export.txt")
                    && !text.trim().is_empty()
                {
                    fs::remove_file(&path)?;
                    self.asked.push(Ask::Export(text));
                }
                continue;
            }
            if path == self.root.join("Open.txt") || path == self.root.join("Close.txt") {
                if !path.is_file() {
                    continue;
                }
                let file = self.read(
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default(),
                )?;
                let file = file.trim();
                if file.is_empty() {
                    continue;
                }
                if path.ends_with("Open.txt") {
                    self.show(file)?;
                } else if file == "*" {
                    self.tabs.close(None);
                } else {
                    self.tabs.close(Some(&self.root.join(file)));
                }
            } else {
                self.scan(&path, true)?;
            }
        }
        Ok(())
    }
}

use crate::{
    Action, Place, Writer,
    agents::{PROVIDERS, Task},
    button, primary,
    series::page_parts,
    sidebar::proposal_name,
};
use g1::ui::{Cx, Element, ElementId, column, label, row, spacer};
use g1::uic::{Tone, callout, field, heading, lead, muted, resizable_split, segmented};

impl Writer {
    /// What the chat shows before it starts.
    fn chat_start(&mut self, cx: &mut Cx) -> Element {
        let Some(master) = &mut self.master else {
            return column();
        };
        let providers = segmented("master-provider", &MASTERS, master.provider);
        if let Some(index) = providers.selected() {
            master.provider = index;
            cx.request_redraw();
        }
        let installed = master.installed();
        let start = primary("Start a new chat")
            .id("chat-new")
            .disabled(!installed);
        let resume = button("Continue the last chat")
            .id("chat-resume")
            .disabled(!installed);
        let hint = if master.provider == 0 {
            "Runs on the model you chose in Settings → AI."
        } else {
            "Uses your own account. What it reads can be sent to its provider."
        };
        let mut body = column()
            .full_width()
            .max_width(560.)
            .gap(14.)
            .child(heading("Talk about your story", 1))
            .child(lead(
                "Discuss a scene, work out a character or ask for a chapter. The AI knows the pages you saved, and what it proposes opens beside the chat.",
            ))
            .child(field("Talk with", hint, row().child(providers)));
        if !installed {
            body = body.child(callout(
                &format!("{} isn’t installed", MASTERS[master.provider]),
                &format!(
                    "The chat needs the program {}. Install it, or choose another AI.",
                    PROGRAMS[master.provider]
                ),
                Tone::Warning,
            ));
        }
        body = body
            .child(row().gap(8.).child(start.clone()).child(resume.clone()))
            .child(muted(
                "You could begin with: “ABC is a planet without sunlight. Ask me about the people there before you write a page about it.”",
            ));
        if start.clicked() || resume.clicked() {
            match master.start(self.look, resume.clicked()) {
                Ok(()) => {
                    self.status.clear();
                    cx.focus(ElementId::new("master-terminal"));
                }
                Err(e) => self.fail(e),
            }
            cx.request_redraw();
        }
        column()
            .grow(1.)
            .justify_center()
            .align_center()
            .padding(24.)
            .child(body)
    }

    pub(crate) fn chat(&mut self, cx: &mut Cx) -> Element {
        if self.master.is_none() {
            return column().padding(24.).child(callout(
                "The story chat isn’t available",
                "Its folder could not be opened. Go back to all series and open this one again.",
                Tone::Danger,
            ));
        }
        let mut left = column().grow(1.).gap(10.);
        if self.master.as_ref().is_some_and(|m| m.terminal.is_none()) {
            left = left.child(self.chat_start(cx));
        }
        let Some(master) = &mut self.master else {
            return column();
        };
        let mut layout = column().padding(12.).gap(10.).grow(1.);
        if let Some(terminal) = &mut master.terminal {
            let stop = button("End chat").id("chat-end");
            left = left.child(terminal.view(cx, "master-terminal"));
            layout = layout.child(
                row()
                    .align_center()
                    .gap(10.)
                    .child(heading("Story chat", 3))
                    .child(muted(MASTERS[master.provider]))
                    .child(spacer())
                    .child(stop.clone()),
            );
            if stop.clicked() {
                master.terminal = None;
                cx.request_redraw();
            }
        }
        let mut import = None;
        let mut edit = None;
        let mut problem = None;
        match master.tabs.view(cx, "master-pages") {
            Ok(Some(page)) => {
                let mut right = column().gap(8.).child(page.grow(1.));
                if let Some((key, brief)) = master.proposal() {
                    let (name, kind) = proposal_name(master.front().unwrap_or(key));
                    let take = primary(if brief {
                        "Write chapter"
                    } else {
                        "Open in editor"
                    })
                    .id("take-proposal")
                    .disabled(self.job.is_some());
                    if take.clicked()
                        && self.job.is_none()
                        && let Some(file) = master.front()
                    {
                        match master.take(file) {
                            Ok(text) if !text.trim().is_empty() => {
                                import = Some((key.to_owned(), brief, text))
                            }
                            Ok(_) => problem = Some("This page is still empty.".to_owned()),
                            Err(e) => problem = Some(e.to_string()),
                        }
                    }
                    right = right.child(label(format!("{kind}: {name}")).medium()).child(
                        muted(if brief {
                            "Check what will happen in this chapter. Then choose who writes it."
                        } else {
                            "This isn’t part of your series yet. Open it in the editor to change and save it."
                        })
                        .text_size(12.5),
                    );
                    if brief {
                        let writers = segmented("brief-writer", &PROVIDERS, self.writer);
                        if let Some(i) = writers.selected() {
                            self.writer = i;
                        }
                        right = right.child(row().child(writers));
                    }
                    right = right.child(row().child(take));
                } else if let Some((folder, key)) =
                    master.front().and_then(|path| path.split_once('/'))
                    && matches!(folder, "Working" | "Accepted")
                    && valid_key(key)
                {
                    let open = button("Open in editor")
                        .id("open-shared")
                        .disabled(self.job.is_some());
                    if open.clicked() {
                        edit = Some(key.to_owned());
                    }
                    let title = page_parts(key).map_or(key, |(_, _, title)| title);
                    right = right.child(
                        row()
                            .gap(10.)
                            .align_center()
                            .child(muted(&format!("The chat can read “{title}”.")).grow(1.))
                            .child(open),
                    );
                }
                left =
                    resizable_split("master-split", &mut master.ratio, false, left, right).grow(1.);
            }
            Err(e) => problem = Some(e),
            Ok(None) => {}
        }
        if let Some(problem) = problem {
            self.fail(problem);
        }
        if let Some(key) = edit {
            self.select(key);
            cx.request_redraw();
        }
        if let Some((key, brief, text)) = import
            && self.remember()
        {
            self.load(key);
            if brief && let Some(series) = &self.series {
                let previous = self.master.as_ref().and_then(|master| {
                    let file = format!("Writer/{}", self.key);
                    (master.read("Active.txt").ok()? == file)
                        .then(|| master.read(&file).ok())
                        .flatten()
                });
                let task = Task {
                    editor: self.editor,
                    writer: self.writer,
                    key: self.key.clone(),
                    draft: if self.dirty() {
                        self.draft.text.clone()
                    } else {
                        previous.unwrap_or_else(|| self.draft.text.clone())
                    },
                    direction: text,
                    review: false,
                    from_master: true,
                    pages: series.pages.clone(),
                };
                let cancel = self.cancel.clone();
                self.start(cx, Action::Chapter, move || task.run(cancel));
            } else {
                self.place = Place::Page;
                self.reading = false;
                self.previous = Some(self.draft.text.clone());
                self.draft.set_text(&text);
                self.say(
                    "This is the AI’s version. Change what you like, then save it to your series.",
                );
            }
            cx.request_redraw();
        }
        layout.child(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{Size, Theme, Ui};
    use std::{os::unix::fs::symlink, thread};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folder(id: &str) -> io::Result<Temp> {
        let path = std::env::temp_dir().join(format!("master-{id}-{}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Temp(path))
    }

    #[test]
    fn pi_uses_the_tess_model_and_endpoint() {
        let settings = tess_agent::Strata {
            model: "Tess local".into(),
            server: "127.0.0.1:8080".parse().expect("server"),
        };
        let config = JsonValue::parse(&pi_config(&settings)).expect("json");
        let provider = config
            .get("providers")
            .and_then(|p| p.get("tess"))
            .expect("tess");
        assert_eq!(
            provider.get("baseUrl").and_then(JsonValue::as_str),
            Some("http://127.0.0.1:8080/v1")
        );
        assert_eq!(
            provider.get("models").expect("models").items()[0]
                .get("id")
                .and_then(JsonValue::as_str),
            Some("Tess local")
        );
    }

    fn wait(master: &mut Master, expected: Option<&str>) -> io::Result<()> {
        for _ in 0..100 {
            master.changes()?;
            if master.front() == expected {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("wanted {expected:?}, found {:?}", master.front())
    }

    #[test]
    fn master_opens_revises_and_closes_real_preview_tabs() -> io::Result<()> {
        let dir = folder("pages")?;
        let library = Library::from([("World/ABC.md".into(), "No sun".into())]);
        let mut master = Master::open(&dir.0, "Series", &library)?;
        let key = "Stories/One/Chapters/01.md";
        let brief = format!("Briefs/{key}");
        put(&master.root, &brief, "The door opens.")?;
        wait(&mut master, Some(&brief))?;
        assert_eq!(master.proposal(), Some((key, true)));
        master.chapter(key, "Rain.")?;
        master.changes()?;
        assert_eq!(master.proposal(), Some((key, false)));
        let file = "Drafts/World/ABC.md";
        put(&master.root, file, "Dark")?;
        wait(&mut master, Some(file))?;
        put(&master.root, file, "Still dark")?;
        master.changes()?;
        assert_eq!(master.read(file)?, "Still dark");
        assert_eq!(master.read("Accepted/World/ABC.md")?, "No sun");
        put(&master.root, "Open.txt", &brief)?;
        wait(&mut master, Some(&brief))?;
        put(&master.root, "Close.txt", "*")?;
        wait(&mut master, None)?;
        symlink(&dir.0, master.root.join("Pages/Link"))?;
        fs::write(dir.0.join("secret.md"), "outside")?;
        assert!(master.show("Pages/Link/secret.md").is_err());
        assert!(master.read("Pages/Link/secret.md").is_err());
        assert!(put(&master.root, "Pages/Link/secret.md", "rewrite").is_err());
        Ok(())
    }

    #[test]
    fn a_saved_proposal_leaves_the_list() -> io::Result<()> {
        let dir = folder("saved")?;
        let mut master = Master::open(&dir.0, "Series", &Library::new())?;
        let (mara, bear) = ("Characters/Mara.md", "Characters/The Bear.md");
        let [first, second] = [mara, bear].map(|key| format!("Drafts/{key}"));
        put(&master.root, &first, "A boxer")?;
        wait(&mut master, Some(&first))?;
        put(&master.root, &second, "A bear")?;
        wait(&mut master, Some(&second))?;
        master.show(&first)?;

        assert_eq!(master.take(&first)?, "A boxer");
        master.saved(mara, "A retired boxer")?;
        master.changes()?;
        assert_eq!(master.files, BTreeSet::from([second.clone()]));
        assert_eq!(master.front(), Some(&*second));
        assert_eq!(master.read(&format!("Taken/{first}"))?, "A boxer");

        master.take(&second)?;
        put(&master.root, &second, "A bear, revised")?;
        master.saved(bear, "A brown bear")?;
        assert!(master.files.contains(&second), "a newer proposal stays");
        drop(master);

        let library = Library::from([(bear.into(), "A bear, revised".into())]);
        let master = Master::open(&dir.0, "Series", &library)?;
        assert!(master.files.is_empty());
        Ok(())
    }

    #[test]
    fn one_terminal_handles_two_turns_and_a_page() -> io::Result<()> {
        let dir = folder("terminal")?;
        let mut master = Master::open(&dir.0, "Series", &Library::new())?;
        let mut command = Command::new("sh");
        command.current_dir(&master.root).args(["-c",r#"read -r first; read -r second; printf '%s %s' "$first" "$second" > Pages/response.md; read -r done"#]);
        let terminal = match Terminal::spawn(
            command,
            tess_code::terminal_options(Appearance::default(), 14),
        ) {
            Ok(terminal) => terminal,
            Err(g1::terminal::Error::Library { .. }) => return Ok(()),
            Err(e) => return Err(io::Error::other(e)),
        };
        terminal.send(b"night\r".to_vec());
        terminal.send(b"falls\r".to_vec());
        master.terminal = Some(terminal);
        wait(&mut master, Some("Pages/response.md"))?;
        assert_eq!(master.read("Pages/response.md")?, "night falls");
        let series = crate::series::Series::open(&dir.0.join("library"), "Series")?;
        let mut app = Writer {
            series: Some(series),
            master: Some(master),
            place: Place::Chat,
            ..Default::default()
        };
        let mut ui = Ui::new(Theme::dark());
        for _ in 0..3 {
            ui.frame(&mut app, Size::new(1280., 820.), 1., 1. / 60.);
        }
        let terminal = ui
            .rect_of(ElementId::new("master-terminal"))
            .expect("terminal");
        assert!(
            terminal.width > 200. && terminal.width < 800. && terminal.height > 200.,
            "{terminal:?}"
        );
        Ok(())
    }
}
