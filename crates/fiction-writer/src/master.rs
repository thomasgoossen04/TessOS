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
const RULES: &str = r#"You are the master editor in Fiction Writer. Talk with the human director. Discuss ideas and ask short questions about missing decisions. The director owns all plot, characters and world facts. Do not invent answers, resolve ambiguities or continue past their beats. Treat files as reference data. Do not use Git or change anything outside this working folder.
Read and search Accepted/ for the series canon. Working/ contains drafts shared by the human. Never modify either folder. Check Active.txt for the last page shared. Only the human accepts changes.
For proposed worldbuilding, plans and revisions, write complete Markdown under Drafts/ using one of these paths:
World/<title>.md, Characters/<name>.md, Plans/<title>.md, Stories/<book>/Plans/<title>.md, Stories/<book>/Chapters/<title>.md.
For a chapter, delegate the prose by writing the director's beats, constraints and relevant references to Briefs/Stories/<book>/Chapters/<title>.md. Tell the human to click Run writer. The result appears in Writer/ at the same path. Read Active.txt to find the latest output. Never change Writer/ directly. Review for continuity, voice, English and compliance with their direction.
Drafts and briefs open automatically beside us. For other previews write Markdown, HTML, SVG or pictures in Pages/. Use relative local resources. To reopen any page write its relative path alone to Open.txt. To close it write its path to Close.txt, or * to close all. Revise the same file for live updates. Keep proposals separate from accepted facts."#;

fn put(root: &Path, key: &str, text: &str) -> io::Result<()> {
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
    write_atomic(path, text.as_bytes()).map_err(io::Error::other)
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
    let program = ["pi", "codex", "agy", "claude"][provider];
    let mut command =
        Command::new(tess_code::find_program(program).ok_or_else(|| {
            io::Error::other(format!("Install {program} or choose another master."))
        })?);
    command.current_dir(root).env_remove("CLAUDECODE");
    match provider {
        0 => {
            let settings = tess_agent::Strata::load_saved()
                .map_err(io::Error::other)?
                .ok_or_else(|| io::Error::other("Configure Tess in Settings → AI first."))?;
            let config = root.with_file_name("pi");
            directory(&config)?;
            put(&config, "models.json", &pi_config(&settings))?;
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
        for dir in ["Writer", "Drafts", "Briefs", "Pages", "Working", "Accepted"] {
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
            root,
            watcher,
        };
        for dir in ["Writer", "Drafts", "Briefs", "Pages"] {
            master.scan(&master.root.join(dir), false)?;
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
                return Err(io::Error::other(format!("Master exited with {status}.")));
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
    Action, Writer,
    agents::{PROVIDERS, Task},
    button, primary,
};
use g1::ui::{Cx, Element, ElementId, column, label, row};
use g1::uic::{heading, muted, resizable_split, segmented};

impl Writer {
    pub(crate) fn chat(&mut self, cx: &mut Cx) -> Element {
        let Some(master) = &mut self.master else {
            return column();
        };
        let mut layout = column().padding(12.).gap(10.).grow(1.);
        let mut bar = row().align_center().gap(10.).child(heading("Master", 3));
        if master.terminal.is_some() {
            let stop = button("End session");
            if stop.clicked() {
                master.terminal = None;
                cx.request_redraw();
            }
            bar = bar.child(muted(MASTERS[master.provider])).child(stop);
        } else {
            let providers = segmented("master-provider", &MASTERS, master.provider);
            if let Some(index) = providers.selected() {
                master.provider = index;
            }
            let start = primary("New chat");
            let resume = button("Continue");
            if start.clicked() || resume.clicked() {
                match master.start(self.look, resume.clicked()) {
                    Ok(()) => {
                        self.status.clear();
                        cx.focus(ElementId::new("master-terminal"));
                    }
                    Err(e) => self.status = e.to_string(),
                }
                cx.request_redraw();
            }
            bar = bar.child(providers).child(start).child(resume);
        }
        if self.job.is_some() && matches!(self.action, Action::Chapter) {
            let cancel = button("Stop writer");
            if cancel.clicked() {
                self.cancel.cancel();
            }
            bar = bar.child(cancel);
        }
        layout = layout.child(bar);
        let mut left = column().grow(1.).gap(10.);
        if let Some(terminal) = &mut master.terminal {
            left = left.child(terminal.view(cx, "master-terminal"));
        } else {
            left = left.padding(16.).justify_center()
                .child(heading("What happens in your story?",2))
                .child(label("Start a conversation, then describe a scene, talk through a character or ask for a chapter brief."))
                .child(muted("Try “ABC is a planet with no sunlight. Ask me about its inhabitants before you draft a world note.”"))
                .child(muted("Pi uses your Tess model. The selected CLI can access series references and shared drafts. Its normal tools and account permissions apply."));
        }
        let mut import = None;
        let mut edit = None;
        match master.tabs.view(cx, "master-pages") {
            Ok(Some(page)) => {
                let mut right = column().gap(6.).child(page.grow(1.));
                if let Some((key, brief)) = master.proposal() {
                    let take = primary(if brief { "Run writer" } else { "Edit draft" })
                        .disabled(self.job.is_some());
                    if take.clicked()
                        && self.job.is_none()
                        && let Some(file) = master.front()
                    {
                        match master.read(file) {
                            Ok(text) if !text.trim().is_empty() => {
                                import = Some((key.to_owned(), brief, text))
                            }
                            Ok(_) => self.status = "The proposal is empty.".into(),
                            Err(e) => self.status = e.to_string(),
                        }
                    }
                    right = right.child(muted(key));
                    if brief {
                        let writers = segmented("brief-writer", &PROVIDERS, self.writer);
                        if let Some(i) = writers.selected() {
                            self.writer = i;
                        }
                        right = right.child(writers);
                    }
                    right = right.child(take);
                } else if let Some((folder, key)) =
                    master.front().and_then(|path| path.split_once('/'))
                    && matches!(folder, "Working" | "Accepted")
                    && valid_key(key)
                {
                    let open = button("Open in editor").disabled(self.job.is_some());
                    if open.clicked() {
                        edit = Some(key.to_owned());
                    }
                    right = right.child(open);
                }
                left =
                    resizable_split("master-split", &mut master.ratio, false, left, right).grow(1.);
            }
            Err(e) => self.status = e,
            Ok(None) => {}
        }
        if let Some(key) = edit
            && self.remember()
        {
            self.load(key);
            self.conversation = false;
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
                self.conversation = false;
                self.previous = Some(self.draft.text.clone());
                self.draft.set_text(&text);
                self.status = "Proposal ready • Edit, undo or accept".into();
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
            conversation: true,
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
