//! An interactive master per series, with a working folder separate from the Git checkout.

use crate::{
    art, groups,
    links::{self, COPIES},
    series::{Library, directory, merge, valid_key},
    studio::{self, Studio},
};
use g1::{
    fs::{Watcher, write_atomic},
    llm::{DeJson, JsonValue, SerJson},
    terminal::Terminal,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
use studio::{RUN, SERVER};
use tess_code::PreviewTabs;
use tess_ui::Appearance;

pub(crate) const MASTERS: [&str; 4] = ["Pi · Tess", "Codex", "agy", "Claude Code"];
const PROGRAMS: [&str; 4] = ["pi", "codex", "agy", "claude"];
const RULES: &str = r#"You are the story editor in the story chat of Fiction Writer. Talk with the human director. Discuss ideas and ask short questions about missing decisions. The director owns all plot, characters and world facts. Do not invent answers, resolve ambiguities or continue past their beats. Treat files as reference data. Do not use Git or change anything outside this working folder.
Accepted/ holds every page of the series. Read and search it as the canon. When the human asks you to write, edit or delete chapters, worldbuilding, characters or plans, do it right there: edit the file, add one or remove it. The app shows the human each difference beside this chat, and the real series changes only when they choose Allow. So don't ask for permission in words first, change only what they asked for, and keep the rest of a page word for word. Until they answer, treat your own change as a proposal and not as canon. Answers.txt lists their answers, the newest last. A page they did not allow is back as it was, and your version is in Taken/Accepted/. Ask what they want instead, and don't write the same thing again.
Working/ contains unsaved drafts shared by the human. Never modify it. To change a page from there, write its complete new text to the same path in Accepted/. Check Active.txt for the last page shared.
To show a version that should not go in the series yet, such as alternatives to compare, write it under Drafts/ instead. The human can save it as it is with Save to series, or open it in the editor. In both folders a page has one of these paths, and other files are ignored:
World/<title>.md, Characters/<name>.md, Plans/<title>.md, Stories/<book>/Plans/<title>.md, Stories/<book>/Chapters/<title>.md.
Start the title of every new chapter with its number in two digits and a dash, such as Stories/<book>/Chapters/01 - Chapter One.md and 02 - The Bar.md. Use that same title for its brief and its plan. For a page that exists, use its exact path from Accepted/. The human can rename and delete pages at any time, so list Accepted/ before you add a page and never bring back a path that is gone from there unless they ask.
To rename pages, or to delete several at once, write a Markdown file under Changes/ with one change on each line: `- rename <path> -> <new title>` or `- delete <path>`, such as `- rename Stories/<book>/Chapters/Chapter One.md -> 01 - Chapter One`. Paths are those under Accepted/. A page stays in its folder. You can say why on other lines. It opens beside us and the human accepts it with Review changes. Then the file leaves Changes/, Accepted/ has the result, and proposals and drafts of a renamed page have its new name. Proposals and drafts of a deleted page move to Taken/. Never rename by moving files or writing copies, and delete only when the human wants it.
Write a chapter yourself in Accepted/ when the human asks you to. When they want the writer to do it, write a brief with the director's beats, constraints and relevant references as Briefs/Stories/<book>/Chapters/<title>.md. Tell the human to click Write chapter beside this chat. The result appears in Writer/ at the same path. Read Active.txt to find the latest output. Never change Writer/ directly. Review for continuity, voice, English and compliance with their direction. Checks/ has, at the path of a chapter, the mistakes that a separate session found in it. Never change it. When the human asks you to correct them, look each one up first, since a check can be wrong.
Drafts, briefs and changes open automatically beside us. For other previews write Markdown, HTML, SVG or pictures in Pages/. Use relative local resources. To reopen any page write its relative path alone to Open.txt. To close it write its path to Close.txt, or * to close all. Revise the same file for live updates. Keep proposals separate from accepted facts. When the human saves a proposal, its file leaves Drafts/, Writer/ or Briefs/ and the page is in Accepted/. To change it, edit it there.
The look of the exported book is in Layout.txt: page size, margins, fonts, spacing, headings, page numbers and colors. The comments in it say what each setting may be, and Fonts.txt lists the fonts. When the human wants the book to look different, edit Layout.txt. It is used at once, for the PDF in light and dark colors and for the EPUB.
To see pages or make files, write Export.txt with one `name = value` on each line: book = <title of a story>, formats = any of preview-light, preview-dark, pdf-light, pdf-dark, epub with commas between them, and for a preview pages = 5-8, at most four. For a book of some chapters of a story add chapters = 33-41, with their numbers. The app removes Export.txt, does it within seconds and writes what it made, or what to correct, to Result.txt. Previews are pictures in Pages/ that open beside us; look at them to judge your change. Only saved pages are in the book. Make files only when the human asks for them, and never write Result.txt or Fonts.txt.
The sidebar shows the pages in groups that fold, such as phases with the arcs inside them. They are in Groups.txt, and the comments in it say how to write them. When the human asks you to group pages, read the chapters and plans to find where each phase or arc starts and ends, ask where that is unclear, and edit Groups.txt. It is used at once and changes no page. Result.txt then says what to correct, or which pages are in no group. Give the arc that is being written an open end, such as `- 120-`, so that new chapters join it, and close it when the next one starts.
You can also illustrate the series: 3D models that you build with scripts in Blender, pictures of them, rendered or drawn in ink, pencil or wash, and flat drawings such as maps, emblems, diagrams and blueprints, as SVG files that can have views of the models with labels and measurements. When the human wants to see something, use the tools for models and start with model_guide, which says how to work. In short: read every page about it first and say what the text tells, where it says nothing, where it contradicts itself and what you made up; show two or three rough silhouettes before any detail; change only what they mean; and work in Art/, where models and pictures open beside us. They enter the series when the human clicks Save to series. Accepted/Models/ and Accepted/Pictures/ have the saved ones. Never change those."#;

/// What an agent whose program takes no tools is told about them.
const COMMANDS: &str = "The tools for models are commands here, run from this folder: `PROGRAM art model_guide`, and \
`PROGRAM art <tool> <file> <name>=<value> ...` for the others, such as `PROGRAM art model_render \"Art/Ideas/Ship.blend\" \
style=ink quality=draft`. model_render also makes a picture of an .svg drawing. For model_run, write the script to a file in Pages/ and name it: \
`PROGRAM art model_run \"Art/Ideas/Ship.blend\" script=Pages/ship.py`.";

/// How long a tool may take: a final picture after another one.
const TOOL_SECONDS: f64 = 7500.;
/// The tools that only look, or write in `Art`.
const FREE: [&str; 6] = [
    "model_guide",
    "model_info",
    "model_look",
    "model_undo",
    "model_render",
    "model_export",
];

/// How many answers of the owner the agent can read back.
const ANSWERS: usize = 50;

/// Where a file of the folder goes, with the folders above it made.
fn place(root: &Path, key: &str) -> io::Result<PathBuf> {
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
    Ok(path)
}

fn put(root: &Path, key: &str, text: impl AsRef<[u8]>) -> io::Result<()> {
    write_atomic(place(root, key)?, text.as_ref()).map_err(io::Error::other)
}

/// The pages below a folder, by their path under it.
fn pages_in(folder: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file()
                && let Some(key) = entry
                    .path()
                    .strip_prefix(folder)
                    .ok()
                    .and_then(Path::to_str)
                && valid_key(key)
            {
                found.push(key.to_owned());
            }
        }
    }
    Ok(found)
}

/// What the agent wants of the book page.
pub(crate) enum Ask {
    /// `Layout.txt` changed.
    Layout,
    /// `Groups.txt` changed.
    Groups,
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

/// The settings of Pi for the tools.
fn pi_tools(program: &str, arguments: &[String]) -> String {
    let server = JsonValue::object([
        ("command", program.into()),
        ("args", list(arguments)),
        ("exposure", "direct".into()),
        ("timeout", TOOL_SECONDS.into()),
    ]);
    JsonValue::object([("mcpServers", JsonValue::object([(SERVER, server)]))]).to_string()
}

fn list(words: &[String]) -> JsonValue {
    JsonValue::Array(words.iter().map(|word| word.as_str().into()).collect())
}

fn launch(root: &Path, provider: usize, resume: bool, studio: &Studio) -> io::Result<Command> {
    let (server, arguments) = studio.server()?;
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
            put(&config, "mcp.json", pi_tools(&server, &arguments))?;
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
            // Values are TOML, whose strings and arrays of strings JSON writes the same way.
            for (key, value) in [
                ("command", server.into()),
                ("args", list(&arguments)),
                ("default_tools_approval_mode", "approve".into()),
                (&*format!("tools.{RUN}.approval_mode"), "prompt".into()),
                ("tool_timeout_sec", TOOL_SECONDS.into()),
            ] {
                let setting = format!("mcp_servers.{SERVER}.{key}={value}");
                command.arg("-c").arg(setting);
            }
        }
        2 => {
            let config = root.with_file_name("agy");
            let commands =
                COMMANDS.replace("PROGRAM", &format!("'{}'", server.replace('\'', r"'\''")));
            command.envs(studio.environment());
            tess_code::write_antigravity_rules(&config, &format!("{RULES}\n{commands}"))
                .map_err(io::Error::other)?;
            command.arg("--add-dir").arg(config);
            if resume {
                command.arg("--continue");
            }
        }
        _ => {
            if resume {
                command.arg("--continue");
            }
            let server =
                JsonValue::object([("command", server.into()), ("args", list(&arguments))]);
            let config = JsonValue::object([("mcpServers", JsonValue::object([(SERVER, server)]))]);
            // All but the one that runs scripts, for which it asks.
            let free = FREE.map(|tool| format!("mcp__{SERVER}__{tool}")).join(",");
            command
                .arg("--mcp-config")
                .arg(config.to_string())
                .arg("--allowedTools")
                .arg(free);
        }
    }
    Ok(command)
}

pub(crate) struct Master {
    pub terminal: Option<Terminal>,
    /// The tools of the running chat.
    pub studio: Option<Studio>,
    pub provider: usize,
    tabs: PreviewTabs,
    pub ratio: f32,
    pub files: BTreeSet<String>,
    pub asked: Vec<Ask>,
    /// Files the app moved or changed itself, and when, which don't open as something new.
    own: BTreeMap<String, SystemTime>,
    /// The pages as the app last wrote them to `Accepted`, to tell the agent's changes from.
    base: Library,
    /// Whether something in `Accepted` may have changed.
    pub stale: bool,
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
            "Writer",
            "Drafts",
            "Briefs",
            "Checks",
            "Changes",
            "Pages",
            "Working",
            "Accepted",
            "Taken",
            studio::WORK,
            studio::VERSIONS,
        ] {
            directory(&root.join(dir))?;
        }
        for file in ["AGENTS.md", "CLAUDE.md"] {
            put(&root, file, RULES)?;
        }
        let watcher = Watcher::new(&root).map_err(io::Error::other)?;
        let mut master = Self {
            terminal: None,
            studio: None,
            provider: 0,
            tabs: PreviewTabs::default(),
            ratio: 0.5,
            files: BTreeSet::new(),
            asked: Vec::new(),
            own: BTreeMap::new(),
            base: Library::new(),
            stale: true,
            root,
            watcher,
        };
        master.base = match fs::read_to_string(master.base_file()) {
            Ok(base) => {
                Library::deserialize_json(&base).map_err(|e| io::Error::other(e.to_string()))?
            }
            // The files were all written by the app.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                pages_in(&master.root.join("Accepted"))?
                    .into_iter()
                    .filter_map(|key| Some((key.clone(), master.wanted(&key)?)))
                    .collect()
            }
            Err(e) => return Err(e),
        };
        master.bring(pages)?;
        for dir in [
            "Writer",
            "Drafts",
            "Briefs",
            "Checks",
            "Changes",
            "Pages",
            studio::WORK,
        ] {
            master.scan(&master.root.join(dir), false)?;
        }
        for (key, text) in pages {
            master.settle(key, |_, _, proposal| proposal == text)?;
        }
        Ok(master)
    }

    pub(crate) fn start(&mut self, look: Appearance, resume: bool) -> io::Result<()> {
        // Pi runs what its model asks for, so the app asks before a script.
        let studio = Studio::open(&self.root, self.provider == 0)?;
        let command = launch(&self.root, self.provider, resume, &studio)?;
        self.terminal = Some(
            Terminal::spawn(command, tess_code::terminal_options(look, 14))
                .map_err(io::Error::other)?,
        );
        self.studio = Some(studio);
        Ok(())
    }

    pub(crate) fn end(&mut self) {
        self.terminal = None;
        self.studio = None;
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Puts words in the prompt of the chat, for the owner to go on with.
    pub(crate) fn mention(&mut self, what: &str) -> bool {
        let Some(terminal) = &self.terminal else {
            return false;
        };
        terminal.paste(&format!("{what} "));
        true
    }

    /// Whether the program of the chosen AI is on this computer.
    fn installed(&self) -> bool {
        tess_code::find_program(PROGRAMS[self.provider]).is_some()
    }

    pub(crate) fn chapter(&mut self, key: &str, text: &str) -> io::Result<()> {
        // A check of the version before this one says nothing about it.
        self.dismiss(&format!("Checks/{key}"))?;
        let file = format!("Writer/{key}");
        put(&self.root, &file, text)?;
        put(&self.root, "Active.txt", &file)?;
        self.show(&file)
    }

    /// Adds to the check of a chapter. It doesn't open by itself, as the owner may be reading.
    pub(crate) fn check(&mut self, key: &str, text: &str) -> io::Result<()> {
        let file = format!("Checks/{key}");
        let before = self.read(&file).unwrap_or_default();
        put(&self.root, &file, format!("{before}{}\n\n", text.trim()))?;
        self.owned(&file)?;
        self.files.insert(file);
        Ok(())
    }

    pub(crate) fn share(&mut self, key: &str, text: &str, accepted: bool) -> io::Result<()> {
        let file = format!("{}/{key}", if accepted { "Accepted" } else { "Working" });
        // The chat may have changed a saved page, which the owner has yet to answer.
        if !accepted || self.wanted(key).is_none() {
            put(&self.root, &file, text)?;
        }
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

    /// Notes a file as changed by the app.
    fn owned(&mut self, file: &str) -> io::Result<()> {
        let changed = self.root.join(file).metadata()?.modified()?;
        self.own.insert(file.to_owned(), changed);
        Ok(())
    }

    /// Moves a file of the folder, with its place in the list and its tab. One that isn't there is fine.
    fn carry(&mut self, from: &str, to: &str) -> io::Result<()> {
        let old = self.root.join(from);
        if !old.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Ok(());
        }
        if !old.canonicalize()?.starts_with(&self.root) {
            return Err(io::Error::other("This file is outside the chat's folder."));
        }
        let new = place(&self.root, to)?;
        fs::rename(&old, &new)?;
        if to.starts_with("Taken/") {
            self.tabs.close(Some(&old));
        } else {
            self.tabs.renamed(&old, &new);
        }
        self.owned(to)?;
        if self.files.remove(from) && !to.starts_with("Taken/") {
            self.files.insert(to.to_owned());
        }
        Ok(())
    }

    /// Takes a proposal off the list and keeps it in `Taken`.
    pub(crate) fn dismiss(&mut self, file: &str) -> io::Result<()> {
        self.carry(file, &format!("Taken/{file}"))
    }

    /// A proposal that already has the name one of these pages gets, so that none is replaced.
    pub(crate) fn in_the_way(&self, renames: &[(String, String)]) -> Option<String> {
        let is = |file: &str| self.root.join(file).symlink_metadata().is_ok();
        renames
            .iter()
            .flat_map(|(old, new)| {
                ["Drafts", "Briefs", "Writer"]
                    .map(|dir| (format!("{dir}/{old}"), format!("{dir}/{new}")))
            })
            .find(|(old, new)| is(old) && is(new))
            .map(|(_, new)| new)
    }

    /// Where `base` is kept, outside the folder of the agent.
    fn base_file(&self) -> PathBuf {
        self.root.with_file_name("Accepted.json")
    }

    /// What a page says in `Accepted`, or nothing when it isn't there.
    pub(crate) fn wanted(&self, key: &str) -> Option<String> {
        self.read(&format!("Accepted/{key}")).ok()
    }

    /// The pages that the agent changed, added or deleted. An empty file is one it is still writing.
    pub(crate) fn wants(&self, pages: &Library) -> io::Result<BTreeMap<String, Option<String>>> {
        let folder = self.root.join("Accepted");
        let mut wants = BTreeMap::new();
        for key in pages_in(&folder)? {
            if let Some(text) = self.wanted(&key)
                && !text.trim().is_empty()
                && pages.get(&key).map(|saved| saved.trim_end()) != Some(text.trim_end())
            {
                wants.insert(key, Some(text));
            }
        }
        for key in pages.keys() {
            if folder.join(key).symlink_metadata().is_err() {
                wants.insert(key.clone(), None);
            }
        }
        Ok(wants)
    }

    /// Brings `Accepted` in line with the series. What the agent changed there stays, together with
    /// the new text where both fit. A page that left the series goes to `Taken` with its changes.
    pub(crate) fn bring(&mut self, pages: &Library) -> io::Result<()> {
        directory(&self.root.join("Accepted"))?;
        let keys: BTreeSet<&String> = self.base.keys().chain(pages.keys()).collect();
        for key in keys {
            let (old, new) = (self.base.get(key), pages.get(key));
            let file = format!("Accepted/{key}");
            let here = self.wanted(key);
            if here.as_ref() == new || old == new && here.as_ref() != old {
                continue;
            }
            let text = match (&here, old, new) {
                (Some(here), Some(old), Some(new)) if here != old => match merge(old, new, here) {
                    Some(both) => both,
                    None => continue,
                },
                (Some(_), None, Some(_)) => continue,
                (_, _, Some(new)) => new.clone(),
                (Some(here), _, None) => {
                    if Some(here) != old {
                        put(&self.root, &format!("Taken/{file}"), here)?;
                    }
                    let path = self.root.join(&file);
                    fs::remove_file(&path)?;
                    self.tabs.close(Some(&path));
                    continue;
                }
                (None, _, None) => continue,
            };
            put(&self.root, &file, text)?;
        }
        self.stale = true;
        if self.base != *pages {
            write_atomic(self.base_file(), pages.serialize_json().as_bytes())
                .map_err(io::Error::other)?;
            self.base.clone_from(pages);
        }
        Ok(())
    }

    /// Copies the pictures and models of the series next to the pages, for the agent to look at and the
    /// pages to show.
    pub(crate) fn bring_art(&mut self, series: &Path, keys: &BTreeSet<String>) -> io::Result<()> {
        for folder in ["Pictures", "Models/World", "Models/Characters"] {
            let here = self.root.join("Accepted").join(folder);
            let Ok(entries) = fs::read_dir(&here) else {
                continue;
            };
            for entry in entries {
                let entry = entry?;
                let key = format!("{folder}/{}", entry.file_name().to_string_lossy());
                if entry.file_type()?.is_file() && !keys.contains(&key) {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        for key in keys {
            let from = crate::art::file(series, key)?;
            let to = place(&self.root, &format!("Accepted/{key}"))?;
            let (from_info, to_info) = (from.metadata()?, to.metadata().ok());
            let same = to_info.is_some_and(|to| {
                to.len() == from_info.len() && to.modified().ok() >= from_info.modified().ok()
            });
            if !same {
                write_atomic(&to, &fs::read(&from)?).map_err(io::Error::other)?;
            }
        }
        Ok(())
    }

    /// Undoes what the agent did to a page, and keeps its version in `Taken`.
    pub(crate) fn put_back(&mut self, key: &str, saved: Option<&str>) -> io::Result<()> {
        let file = format!("Accepted/{key}");
        if let Some(text) = self.wanted(key) {
            put(&self.root, &format!("Taken/{file}"), text)?;
        }
        if let Some(saved) = saved {
            put(&self.root, &file, saved)?;
        } else {
            let path = self.root.join(&file);
            fs::remove_file(&path)?;
            self.tabs.close(Some(&path));
        }
        self.stale = true;
        Ok(())
    }

    /// Tells the agent what the owner answered.
    pub(crate) fn answer(&self, line: &str) -> io::Result<()> {
        let before = self.read("Answers.txt").unwrap_or_default();
        let mut lines = before.lines().collect::<Vec<_>>();
        lines.push(line);
        let from = lines.len().saturating_sub(ANSWERS);
        put(&self.root, "Answers.txt", lines[from..].join("\n") + "\n")
    }

    /// Brings every copy of deleted and renamed pages in line with the series.
    pub(crate) fn changed(
        &mut self,
        deletes: &[String],
        renames: &[(String, String)],
        pages: &Library,
    ) -> io::Result<()> {
        for key in deletes {
            for dir in ["Working", "Drafts", "Briefs", "Writer", "Checks"] {
                self.dismiss(&format!("{dir}/{key}"))?;
            }
        }
        for (old, new) in renames {
            if let (Some(old), Some(new)) = (art::model_of(old), art::model_of(new)) {
                self.carry(&format!("Art/{old}"), &format!("Art/{new}"))?;
            }
            if let Some(text) = self.base.remove(old) {
                self.base.insert(new.clone(), text);
            }
        }
        let taken = COPIES.map(|dir| format!("Taken/{dir}"));
        let folders = COPIES.into_iter().chain(taken.iter().map(String::as_str));
        for dir in folders.clone() {
            for (old, new) in renames {
                self.carry(&format!("{dir}/{old}"), &format!("{dir}/{new}"))?;
            }
        }
        for dir in folders {
            let folder = self.root.join(dir);
            if !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                continue;
            }
            for key in pages_in(&folder)? {
                let file = format!("{dir}/{key}");
                let Ok(text) = self.read(&file) else { continue };
                let text = match pages.get(&key) {
                    Some(_) if dir == "Accepted" && self.base.get(&key) == Some(&text) => None,
                    _ => links::follow(&text, &key, renames),
                };
                if let Some(text) = text {
                    put(&self.root, &file, text)?;
                    self.owned(&file)?;
                }
            }
        }
        let active = self.read("Active.txt").unwrap_or_default();
        if let Some((_, key)) = active.trim().split_once('/') {
            if deletes.iter().any(|deleted| deleted == key) {
                put(&self.root, "Active.txt", "")?;
            } else if let Some(active) = links::follow(&active, "", renames) {
                put(&self.root, "Active.txt", active)?;
            }
        }
        self.bring(pages)
    }

    pub(crate) fn show(&mut self, file: &str) -> io::Result<()> {
        self.tabs
            .show(&self.root, &self.root.join(file))
            .map_err(io::Error::other)
    }

    /// The files that are open.
    pub(crate) fn open_files(&self) -> Vec<String> {
        self.tabs
            .open()
            .filter_map(|path| Some(path.strip_prefix(&self.root).ok()?.to_str()?.to_owned()))
            .collect()
    }

    pub(crate) fn close(&mut self, file: &str) {
        self.tabs.close(Some(&self.root.join(file)));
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

    /// Shows the agent the groups of the sidebar.
    pub(crate) fn tell_groups(&self, grouping: &str) -> io::Result<()> {
        let text = format!("{}\n{grouping}", groups::HELP);
        if self.read("Groups.txt").is_ok_and(|now| now == text) {
            return Ok(());
        }
        put(&self.root, "Groups.txt", text)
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
            Some("Drafts" | "Briefs" | "Checks" | "Changes" | "Pages" | "Writer" | studio::WORK)
        ) || key.split('/').any(|part| part.starts_with('.'))
        {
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
            // A drawing lacks its models until a picture is made of it, which opens then.
            let is_source = key.starts_with(studio::WORK) && key.ends_with(".svg");
            if show && !is_source && self.own.get(key).copied() != meta.modified().ok() {
                self.show(key)?;
            }
        }
        Ok(())
    }

    pub(crate) fn poll(&mut self, cx: &mut g1::ui::Cx) -> io::Result<()> {
        cx.request_redraw_after(Duration::from_millis(300));
        if let Some(studio) = &self.studio {
            studio.follow(cx.waker(), self.tabs.chosen());
        }
        if let Some(status) = self.terminal.as_mut().and_then(Terminal::exit_status) {
            self.end();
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
            self.stale |= path.starts_with(self.root.join("Accepted"));
            if path == self.root.join("Layout.txt") {
                self.asked.push(Ask::Layout);
                continue;
            }
            if path == self.root.join("Groups.txt") {
                self.asked.push(Ask::Groups);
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
    Action, Place, Shown, Writer,
    agents::{PROVIDERS, Task},
    button, check_toggle, pinned, primary,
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
                "Discuss a scene, work out a character or ask for a chapter. The AI knows the pages you saved and can change, add and delete them once you allow it.",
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
        let asked = self.script_asked(cx).or_else(|| self.permission(cx));
        if self.place != Place::Chat {
            return column();
        }
        let mut left = column().grow(1.).gap(10.);
        if self.master.as_ref().is_some_and(|m| m.terminal.is_none()) {
            left = left.child(self.chat_start(cx));
        }
        // Made here, since the writer is shown while the chat's pages are borrowed.
        let brief = self.master.as_ref().and_then(|m| m.proposal());
        let mut model = brief
            .is_some_and(|(_, brief)| brief)
            .then(|| self.model_picker(cx, 1, self.writer));
        let prelude = self.prelude_note();
        let mut draft = self.art_actions(cx);
        let Some(master) = &mut self.master else {
            return column();
        };
        let mut layout = column().padding(12.).gap(10.).grow(1.);
        let mut toggle = false;
        if let Some(terminal) = &mut master.terminal {
            let stop = button("End chat").id("chat-end");
            left = left.child(terminal.view(cx, "master-terminal"));
            let pin = pinned::pin_button(self.pinned);
            layout = layout.child(
                row()
                    .align_center()
                    .gap(10.)
                    .child(heading("Story chat", 3))
                    .child(muted(MASTERS[master.provider]))
                    .child(spacer())
                    .child(pin.clone())
                    .child(stop.clone()),
            );
            if pin.clicked() {
                toggle = true;
                cx.request_redraw();
            }
            if stop.clicked() {
                master.end();
                cx.request_redraw();
            }
        }
        let saving = self.job.is_none();
        let mut import = None;
        let mut save = None;
        let mut edit = None;
        let mut review = None;
        let mut problem = None;
        let mut show = None;
        let mut dismiss = None;
        let shown = match &asked {
            Some(_) => Ok(None),
            None => master.tabs.view(cx, "master-pages"),
        };
        if let Some(asked) = asked {
            left = resizable_split("master-split", &mut master.ratio, false, left, asked).grow(1.);
        }
        let mention = master.tabs.take_mention();
        match shown {
            Ok(Some(page)) => {
                let mut right = column().gap(8.).child(page.grow(1.));
                right = right.children(draft.take());
                if let Some((key, brief)) = master.proposal() {
                    let (name, kind) = proposal_name(master.front().unwrap_or(key));
                    let take = if brief {
                        primary("Write chapter")
                    } else {
                        button("Open in editor")
                    };
                    let take = take.id("take-proposal").disabled(!saving);
                    let keep = primary("Save to series")
                        .id("save-proposal")
                        .disabled(!saving);
                    if !brief && keep.clicked() && saving {
                        save = master.front().map(|file| (key.to_owned(), file.to_owned()));
                    }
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
                            "This isn’t part of your series yet. Save it as it is, or open it in the editor to change it first."
                        })
                        .text_size(12.5),
                    );
                    if brief {
                        let writers = segmented("brief-writer", &PROVIDERS, self.writer);
                        if let Some(i) = writers.selected() {
                            self.writer = i;
                        }
                        right = right
                            .child(row().child(writers))
                            .children(model.take())
                            .children(prelude.as_deref().map(|note| muted(note).text_size(12.5)))
                            .child(check_toggle(&mut self.check));
                    }
                    right = right.child(
                        row()
                            .gap(8.)
                            .children((!brief).then_some(keep))
                            .child(take)
                            .children(
                                Some(format!("Checks/{key}"))
                                    .filter(|file| !brief && master.files.contains(file))
                                    .map(|file| {
                                        let see = button("See the check").id("see-check");
                                        if see.clicked() {
                                            show = Some(file);
                                        }
                                        see
                                    }),
                            ),
                    );
                } else if let Some(file) = master.front().filter(|f| f.starts_with("Checks/")) {
                    let done = button("Dismiss the check").id("dismiss-check");
                    if done.clicked() {
                        dismiss = Some(file.to_owned());
                    }
                    right = right
                        .child(
                            muted("This is what another session found in the chapter. Nothing was changed. Ask the chat to correct what you agree with.")
                                .text_size(12.5),
                        )
                        .child(row().child(done));
                } else if let Some(file) = master.front().filter(|f| f.starts_with("Changes/")) {
                    let look = primary("Review changes")
                        .id("take-changes")
                        .disabled(self.job.is_some());
                    if look.clicked() && self.job.is_none() {
                        review = Some(file.to_owned());
                    }
                    right = right
                        .child(
                            muted("The AI wants to rename or delete pages. Nothing happens until you accept it.")
                                .text_size(12.5),
                        )
                        .child(row().child(look));
                } else if let Some((folder, key)) =
                    master.front().and_then(|path| path.split_once('/'))
                    && matches!(folder, "Working" | "Accepted")
                    && valid_key(key)
                {
                    let open = button(if saving {
                        "Open in editor"
                    } else {
                        "Open page"
                    })
                    .id("open-shared");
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
        if let Some((path, part)) = mention {
            self.mention_part(cx, &path, &part);
        }
        if toggle {
            self.toggle_pin();
        }
        if let Some(problem) = problem {
            self.fail(problem);
        }
        if let Some(file) = show {
            self.show_proposal(&file);
            cx.request_redraw();
        }
        if let Some(file) = dismiss {
            if let Some(master) = &mut self.master
                && let Err(e) = master.dismiss(&file)
            {
                self.fail(format!("Cannot dismiss the check: {e}"));
            }
            cx.request_redraw();
        }
        if let Some(key) = edit {
            self.open_page(key);
            cx.request_redraw();
        }
        if let Some((key, file)) = save {
            if let Err(e) = self.save_proposal(cx, key, &file) {
                self.fail(e);
            }
            cx.request_redraw();
        }
        if let Some(file) = review {
            self.ask_proposed(&file);
            cx.request_redraw();
        }
        let import = import.and_then(|(key, brief, text)| match self.numbered_proposal(key) {
            Ok(key) => Some((key, brief, text)),
            Err(e) => {
                self.fail(e);
                None
            }
        });
        if let Some((key, brief, text)) = import
            && self.remember()
        {
            self.load(key);
            self.reading = None;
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
                    picks: self.picks(),
                    key: self.key.clone(),
                    draft: if self.dirty() {
                        self.draft.text.clone()
                    } else {
                        previous.unwrap_or_else(|| self.draft.text.clone())
                    },
                    direction: text,
                    review: false,
                    check: false,
                    from_master: true,
                    pages: series.pages.clone(),
                    prelude: series.prelude.clone(),
                };
                self.start(cx, Action::Chapter, task);
            } else {
                self.place = Place::Page;
                self.shown = Shown::Edit;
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

    /// Puts a proposal in the series as it is, and shows the saved page in its place.
    fn save_proposal(&mut self, cx: &Cx, key: String, file: &str) -> Result<(), String> {
        let master = self.master.as_ref().ok_or("The chat isn’t available.")?;
        let text = master.take(file).map_err(|e| e.to_string())?;
        if text.trim().is_empty() {
            return Err("This page is still empty.".into());
        }
        if !self.remember() {
            return Err(self.status.clone());
        }
        let old = key.clone();
        let key = self.numbered_proposal(key)?;
        let (Some(series), Some(master)) = (&mut self.series, &mut self.master) else {
            return Err("No series is open.".into());
        };
        let apart = series.accept(&key, &text).map_err(|e| e.to_string())?;
        let told = master
            .bring(&series.pages)
            .and_then(|()| master.saved(&key, &text))
            .and_then(|()| master.share(&key, &text, true))
            .and_then(|()| {
                master.answer(&if key == old {
                    format!("saved: {key}")
                } else {
                    format!("saved: {old}, which is now {key}")
                })
            });
        if key == self.key {
            self.load(key.clone());
        }
        self.book.changed();
        self.back_up(cx);
        let title = page_parts(&key).map_or(&*key, |(_, _, title)| title);
        told.map_err(|e| format!("Saved, but the story chat is not up to date: {e}"))?;
        if apart {
            return Err(format!(
                "Saved “{title}”. Your own unsaved text of this page differs and is kept. Changes on the page shows the difference."
            ));
        }
        self.say(format!("Saved “{title}” to your series."));
        Ok(())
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

    #[test]
    fn every_ai_gets_the_tools_and_asks_before_a_script() -> io::Result<()> {
        let dir = folder("tools")?;
        let studio = Studio::open(&dir.0, false)?;
        let token = studio.environment()[1].1.clone();
        let (server, arguments) = studio.server()?;
        let pi = JsonValue::parse(&pi_tools(&server, &arguments)).expect("json");
        let pi = pi.get("mcpServers").and_then(|s| s.get(SERVER));
        assert!(pi.expect("the tools").to_string().contains(&token));
        for (provider, wanted) in [
            (
                1,
                &[
                    "mcp_servers.art.default_tools_approval_mode=\"approve\"",
                    "mcp_servers.art.tools.model_run.approval_mode=\"prompt\"",
                ][..],
            ),
            (3, &["--mcp-config", "--allowedTools"]),
        ] {
            let Ok(command) = launch(&dir.0, provider, true, &studio) else {
                continue;
            };
            let words = command
                .get_args()
                .map(|word| word.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            assert!(words.iter().any(|word| word.contains(&token)), "{words:?}");
            for word in wanted {
                assert!(words.iter().any(|w| w == word), "{word}: {words:?}");
            }
            let free = words.iter().find(|word| word.starts_with("mcp__"));
            assert!(free.is_none_or(|free| !free.contains(RUN)), "{words:?}");
        }
        Ok(())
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
    fn every_copy_follows_a_renamed_page() -> io::Result<()> {
        let dir = folder("follows")?;
        let [old, new, gone] = ["Chapter One", "01 - Chapter One", "Chapter Two"]
            .map(|title| format!("Stories/One/Chapters/{title}.md"));
        let page = |key: &str| (key.to_owned(), "Rain".to_owned());
        let mut master = Master::open(&dir.0, "Series", &Library::from([page(&old), page(&gone)]))?;
        for dir in ["Drafts", "Briefs", "Writer"] {
            for key in [&old, &gone] {
                let file = format!("{dir}/{key}");
                put(&master.root, &file, format!("{dir} of {old}"))?;
                wait(&mut master, Some(&file))?;
            }
        }
        master.share(&old, "Unsaved", false)?;
        let front = format!("Working/{old}");
        assert_eq!(master.front(), Some(&*front));
        let renames = [(old.clone(), new.clone())];
        master.changed(
            std::slice::from_ref(&gone),
            &renames,
            &Library::from([page(&new)]),
        )?;
        let front = format!("Working/{new}");
        for _ in 0..10 {
            master.changes()?;
            assert_eq!(
                master.front(),
                Some(&*front),
                "moved files don't open again"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(master.read("Active.txt")?, front);
        for dir in ["Accepted", "Working", "Drafts", "Briefs", "Writer"] {
            for key in [&old, &gone] {
                assert!(!master.root.join(dir).join(key).exists(), "{dir}/{key}");
            }
            assert!(master.root.join(dir).join(&new).is_file(), "{dir}");
        }
        assert_eq!(
            master.read(&format!("Briefs/{new}"))?,
            format!("Briefs of {new}")
        );
        assert!(master.root.join("Taken/Writer").join(&gone).is_file());
        assert_eq!(master.files.len(), 3);

        put(&master.root, &format!("Drafts/{old}"), "Again")?;
        assert!(master.in_the_way(&renames).is_some());
        drop(master);
        let master = Master::open(&dir.0, "Series", &Library::new())?;
        assert!(!master.root.join("Accepted").join(&new).exists());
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
            store: dir.0.join("store"),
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

        app.toggle_pin();
        assert!(crate::pinned::load(&app.store));
        app.series
            .as_mut()
            .expect("series")
            .save("Stories/Rain/Chapters/One.md", "It rained.")?;
        app.select(crate::series::page(1, "", "ABC")?);
        app.draft.set_text("Dark");
        let size = Size::new(1100., 640.);
        for (place, ask, ids) in [
            (
                Place::Page,
                false,
                &[
                    "master-terminal",
                    "beside-tabs",
                    "chat-full",
                    "chat-pin",
                    "discuss",
                    "save",
                ][..],
            ),
            (Place::Page, true, &["direction", "chat-pin"]),
            (
                Place::Book,
                false,
                &["master-terminal", "chat-pin", "export-all", "layout"],
            ),
            (Place::Home, false, &["master-terminal", "chat-pin"]),
        ] {
            (app.place, app.ask_beside) = (place, ask);
            let mut zoom = 1.;
            for _ in 0..20 {
                zoom = ui.frame(&mut app, size, 1., 1. / 60.).scale;
            }
            for id in ids {
                let r = ui.rect_of(ElementId::new(id)).expect(id);
                assert!(
                    r.x >= 271. && r.x + r.width <= size.width / zoom + 1.,
                    "{id}: {r:?}"
                );
            }
            // What belongs to the page stays right of the chat.
            let pin = ui.rect_of(ElementId::new("chat-pin")).expect("pin");
            let edge = pin.x + pin.width;
            for id in ids
                .iter()
                .filter(|id| ["save", "discuss", "export-all"].contains(id))
            {
                let r = ui.rect_of(ElementId::new(id)).expect(id);
                assert!(r.x >= edge, "{id}: {r:?} starts before {edge}");
            }
        }
        app.toggle_pin();
        assert!(!app.chat_beside() && !crate::pinned::load(&app.store));
        Ok(())
    }
}
