//! Which program opens a file: file types from the shared MIME database, programs from their
//! `.desktop` files and the owner's choices from `mimeapps.list`.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use crate::paths;

/// What the file types and their programs are read from, once.
struct Types {
    /// Endings after the first dot, such as `tar.gz`, with the weight of each.
    endings: HashMap<String, (u32, String)>,
    names: HashMap<String, String>,
    /// What each type also is.
    parents: HashMap<String, Vec<String>>,
}

fn types() -> &'static Types {
    static TYPES: OnceLock<Types> = OnceLock::new();
    TYPES.get_or_init(|| {
        let read = |name: &str| {
            paths::data_dirs()
                .iter()
                .filter_map(|dir| fs::read_to_string(dir.join("mime").join(name)).ok())
                .collect::<Vec<_>>()
                .join("\n")
        };
        Types::parse(&read("globs2"), &read("subclasses"))
    })
}

impl Types {
    fn parse(globs: &str, subclasses: &str) -> Types {
        let mut types = Types {
            endings: HashMap::new(),
            names: HashMap::new(),
            parents: HashMap::new(),
        };
        for line in globs.lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.split(':');
            let (Some(weight), Some(mime), Some(glob)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let weight = weight.parse().unwrap_or(50);
            let glob = glob.to_lowercase();
            if let Some(ending) = glob.strip_prefix("*.") {
                if !ending.contains(['*', '?', '[']) {
                    let known = types.endings.get(ending).map_or(0, |(w, _)| *w);
                    if weight > known {
                        types.endings.insert(ending.into(), (weight, mime.into()));
                    }
                }
            } else if !glob.contains(['*', '?', '[']) {
                types.names.entry(glob).or_insert_with(|| mime.into());
            }
        }
        for line in subclasses.lines() {
            if let Some((child, parent)) = line.split_once(' ') {
                let list = types.parents.entry(child.into()).or_default();
                list.push(parent.into());
            }
        }
        types
    }

    fn by_name(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        if let Some(mime) = self.names.get(&name) {
            return Some(mime);
        }
        // The longest ending wins: `tar.gz` before `gz`.
        name.match_indices('.')
            .find_map(|(dot, _)| self.endings.get(&name[dot + 1..]))
            .map(|(_, mime)| mime.as_str())
    }

    /// `mime` and everything it also is, the nearest first.
    fn lineage(&self, mime: &str) -> Vec<String> {
        let mut all = vec![mime.to_owned()];
        let mut at = 0;
        while at < all.len() {
            for parent in self.parents.get(&all[at]).into_iter().flatten() {
                if !all.contains(parent) {
                    all.push(parent.clone());
                }
            }
            at += 1;
        }
        if mime.starts_with("text/") && !all.iter().any(|m| m == "text/plain") {
            all.push("text/plain".into());
        }
        all
    }
}

/// The MIME type of `path`, by its name and otherwise by whether it holds text.
pub(crate) fn mime(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".into();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if let Some(mime) = types().by_name(&name) {
        return mime.into();
    }
    if is_text(path) {
        "text/plain".into()
    } else {
        "application/octet-stream".into()
    }
}

pub(crate) fn is_text(path: &Path) -> bool {
    // Reading a pipe or a device could wait forever.
    if !path.is_file() {
        return false;
    }
    let mut start = Vec::new();
    let read = fs::File::open(path).and_then(|f| f.take(1024).read_to_end(&mut start));
    read.is_ok() && !start.is_empty() && !start.contains(&0)
}

/// A program that can open files.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct App {
    /// The name of its `.desktop` file.
    pub(crate) id: String,
    pub(crate) name: String,
    exec: String,
    terminal: bool,
    shown: bool,
    mimes: Vec<String>,
}

impl App {
    fn parse(id: &str, text: &str) -> Option<App> {
        let mut app = App {
            id: id.into(),
            name: String::new(),
            exec: String::new(),
            terminal: false,
            shown: true,
            mimes: Vec::new(),
        };
        let mut kind = "";
        let entry = text
            .lines()
            .skip_while(|l| l.trim() != "[Desktop Entry]")
            .skip(1)
            .take_while(|l| !l.starts_with('['));
        for (key, value) in entry.filter_map(|l| l.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "Type" => kind = value,
                "Name" => app.name = value.into(),
                "Exec" => app.exec = value.into(),
                "Terminal" => app.terminal = value == "true",
                "NoDisplay" => app.shown &= value != "true",
                "Hidden" if value == "true" => return None,
                "MimeType" => {
                    app.mimes = value
                        .split(';')
                        .filter(|m| !m.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
                _ => {}
            }
        }
        (kind == "Application" && !app.name.is_empty() && !app.exec.is_empty()).then_some(app)
    }

    /// The commands that open `files`: one for all of them where the program takes several.
    fn commands(&self, files: &[PathBuf]) -> Vec<Vec<String>> {
        let words = words(&self.exec);
        let many = words.iter().any(|w| w == "%F" || w == "%U");
        let groups: Vec<&[PathBuf]> = if many {
            vec![files]
        } else {
            files.chunks(1).collect()
        };
        let text = |p: &PathBuf| p.to_string_lossy().into_owned();
        groups
            .into_iter()
            .map(|group| {
                let mut command = Vec::new();
                let mut placed = false;
                for word in &words {
                    match word.as_str() {
                        "%f" | "%F" => {
                            placed = true;
                            command.extend(group.iter().map(text));
                        }
                        "%u" | "%U" => {
                            placed = true;
                            command.extend(group.iter().map(|p| paths::uri(p)));
                        }
                        "%c" => command.push(self.name.clone()),
                        "%i" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
                        word => command.push(word.replace("%%", "%")),
                    }
                }
                if !placed {
                    command.extend(group.iter().map(text));
                }
                command
            })
            .collect()
    }

    pub(crate) fn open(&self, files: &[PathBuf]) -> Result<(), String> {
        let dir = files.first().and_then(|f| f.parent());
        for command in self.commands(files) {
            if self.terminal {
                terminal(dir, &command)?;
            } else {
                let (program, args) = command.split_first().ok_or("It has no command.")?;
                start(Command::new(program).args(args), dir)?;
            }
        }
        Ok(())
    }
}

/// Splits an `Exec` line, where quotes keep spaces together and a backslash keeps a sign.
fn words(exec: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' => word.extend(chars.next()),
            ' ' | '\t' if !quoted => {
                if any || !word.is_empty() {
                    all.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => word.push(c),
        }
    }
    if any || !word.is_empty() {
        all.push(word);
    }
    all
}

/// Starts a program that outlives the window.
fn start(command: &mut Command, dir: Option<&Path>) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if let Some(dir) = dir.filter(|d| d.is_dir()) {
        command.current_dir(dir);
    }
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("{name} can't start: {e}"))?;
    // Waiting for it keeps ended programs from piling up.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Opens Ghostty in `dir`, running `command` unless it is empty.
pub(crate) fn terminal(dir: Option<&Path>, command: &[String]) -> Result<(), String> {
    let mut ghostty = Command::new("ghostty");
    if let Some(dir) = dir {
        let mut option = std::ffi::OsString::from("--working-directory=");
        option.push(dir);
        ghostty.arg(option);
    }
    if !command.is_empty() {
        ghostty.arg("-e").args(command);
    }
    // A virtio GPU offers an older OpenGL than Ghostty needs.
    let virtio = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|card| fs::read_to_string(card.path().join("device/vendor")).ok())
        .any(|vendor| vendor.trim() == "0x1af4");
    if virtio {
        ghostty.env("LIBGL_ALWAYS_SOFTWARE", "1");
    }
    start(&mut ghostty, dir)
}

/// Runs a program file itself.
pub(crate) fn run(path: &Path) -> Result<(), String> {
    start(&mut Command::new(path), path.parent())
}

/// Another window on `dir`.
pub(crate) fn window(dir: &Path) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    start(Command::new(program).arg(dir), None)
}

/// The page of the settings with the wallpaper and the icons of the desktop.
pub(crate) fn wallpaper() -> Result<(), String> {
    start(
        Command::new("tess-settings").args(["--page", "wallpaper"]),
        None,
    )
}

/// A window with `files` selected in their folder.
pub(crate) fn show(files: &[PathBuf]) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(program);
    command.arg("--select");
    match files.first() {
        Some(file) => start(command.arg(file), None),
        None => Ok(()),
    }
}

/// `mime` and everything it also is.
pub(crate) fn lineage(mime: &str) -> Vec<String> {
    types().lineage(mime)
}

/// Every installed program, by name. The owner's own `.desktop` files hide the system's.
pub(crate) fn all() -> Vec<App> {
    let mut found: HashMap<String, Option<App>> = HashMap::new();
    for dir in paths::data_dirs() {
        collect(&dir.join("applications"), "", &mut found);
    }
    let mut apps: Vec<App> = found.into_values().flatten().collect();
    apps.sort_by_key(|app| (app.name.to_lowercase(), app.id.clone()));
    apps
}

fn collect(dir: &Path, prefix: &str, found: &mut HashMap<String, Option<App>>) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let path = file.path();
        if path.is_dir() {
            // A subfolder's name is part of the id.
            if prefix.len() < 200 {
                collect(&path, &format!("{prefix}{name}-"), found);
            }
        } else if name.ends_with(".desktop") {
            let id = format!("{prefix}{name}");
            if !found.contains_key(&id) {
                let text = fs::read_to_string(&path).unwrap_or_default();
                found.insert(id.clone(), App::parse(&id, &text));
            }
        }
    }
}

/// What `mimeapps.list` files say.
#[derive(Debug, Default)]
struct Choices {
    defaults: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
    removed: HashMap<String, Vec<String>>,
}

impl Choices {
    fn load() -> Choices {
        let mut choices = Choices::default();
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let mut dirs = vec![paths::config(), "/etc/xdg".into()];
        dirs.extend(paths::data_dirs().iter().map(|d| d.join("applications")));
        for dir in dirs {
            for desktop in desktops.split(':').filter(|d| !d.is_empty()) {
                let name = format!("{}-mimeapps.list", desktop.to_lowercase());
                choices.add(&fs::read_to_string(dir.join(name)).unwrap_or_default());
            }
            choices.add(&fs::read_to_string(dir.join("mimeapps.list")).unwrap_or_default());
        }
        choices
    }

    /// Files read earlier count more, so theirs come first.
    fn add(&mut self, text: &str) {
        let mut section = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line;
            } else if let Some((mime, ids)) = line.split_once('=') {
                let map = match section {
                    "[Default Applications]" => &mut self.defaults,
                    "[Added Associations]" => &mut self.added,
                    "[Removed Associations]" => &mut self.removed,
                    _ => continue,
                };
                map.entry(mime.trim().into())
                    .or_default()
                    .extend(ids.split(';').filter(|i| !i.is_empty()).map(str::to_owned));
            }
        }
    }
}

/// The programs for `mime`, the one that opens it first.
pub(crate) fn for_mime(mime: &str) -> Vec<App> {
    rank(mime, &all(), &Choices::load(), types())
}

fn rank(mime: &str, apps: &[App], choices: &Choices, types: &Types) -> Vec<App> {
    let mut ranked: Vec<App> = Vec::new();
    let lineage = types.lineage(mime);
    for mime in &lineage {
        let removed = choices.removed.get(mime);
        let chosen = [&choices.defaults, &choices.added]
            .into_iter()
            .filter_map(|map| map.get(mime))
            .flatten()
            .filter_map(|id| apps.iter().find(|a| a.id == *id));
        let able = apps
            .iter()
            .filter(|a| a.shown && a.mimes.contains(mime))
            .filter(|a| !removed.is_some_and(|ids| ids.contains(&a.id)));
        for app in chosen.chain(able) {
            if !ranked.iter().any(|a| a.id == app.id) {
                ranked.push(app.clone());
            }
        }
    }
    ranked
}

/// The programs an owner can pick for any file.
pub(crate) fn pickable() -> Vec<App> {
    all().into_iter().filter(|a| a.shown).collect()
}

/// Makes `app` the one that opens `mime`.
pub(crate) fn set_default(mime: &str, app: &App) -> Result<(), String> {
    let out = Command::new("xdg-mime")
        .args(["default", &app.id, mime])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("xdg-mime can't run: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{} could not be made the default.", app.name))
    }
}

/// Opens `files` with the program for each. The error is the first file no program opens.
pub(crate) fn open(files: &[PathBuf]) -> Result<(), Unopened> {
    let mut groups: Vec<(App, Vec<PathBuf>)> = Vec::new();
    for file in files {
        let app = for_mime(&mime(file)).into_iter().next();
        let app = app.ok_or_else(|| Unopened::NoApp(file.clone()))?;
        match groups.iter_mut().find(|(known, _)| known.id == app.id) {
            Some((_, list)) => list.push(file.clone()),
            None => groups.push((app, vec![file.clone()])),
        }
    }
    for (app, files) in groups {
        app.open(&files).map_err(Unopened::Failed)?;
    }
    Ok(())
}

pub(crate) enum Unopened {
    NoApp(PathBuf),
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, exec: &str, mimes: &str) -> App {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={id}\nExec={exec}\nMimeType={mimes}\n\
             [Desktop Action new]\nName=No\nExec=no\n"
        );
        App::parse(id, &text).expect("app")
    }

    #[test]
    fn the_longest_ending_names_the_type() {
        let types = Types::parse(
            "50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n\
             50:text/x-makefile:Makefile\n10:text/weak:*.rs\n50:text/rust:*.rs\n",
            "text/rust text/code\n",
        );
        assert_eq!(
            types.by_name("a.b.tar.GZ"),
            Some("application/x-compressed-tar")
        );
        assert_eq!(types.by_name("x.gz"), Some("application/gzip"));
        assert_eq!(types.by_name("makefile"), Some("text/x-makefile"));
        assert_eq!(types.by_name("main.rs"), Some("text/rust"));
        assert_eq!(types.by_name("README"), None);
        assert_eq!(
            types.lineage("text/rust"),
            ["text/rust", "text/code", "text/plain"]
        );
    }

    #[test]
    fn exec_lines_become_commands() {
        let files = [PathBuf::from("/a b"), PathBuf::from("/c")];
        let one = app("one", r#""/opt/my app/run" --at=100%% %f"#, "");
        assert_eq!(
            one.commands(&files),
            [
                ["/opt/my app/run", "--at=100%", "/a b"],
                ["/opt/my app/run", "--at=100%", "/c"]
            ]
        );
        assert_eq!(
            app("many", "see %U", "").commands(&files),
            [["see", "file:///a%20b", "file:///c"]]
        );
        assert_eq!(
            app("none", "see", "").commands(&files[1..]),
            [["see", "/c"]]
        );
    }

    #[test]
    fn the_owners_choice_comes_first() {
        let types = Types::parse("", "text/rust text/plain\n");
        let apps = [
            app("a.desktop", "a", "text/plain;"),
            app("b.desktop", "b", "text/rust;"),
            app("c.desktop", "c", "image/png;"),
        ];
        let ids = |choices: &str| -> Vec<String> {
            let mut c = Choices::default();
            c.add(choices);
            let ranked = rank("text/rust", &apps, &c, &types);
            ranked.into_iter().map(|a| a.id).collect()
        };
        assert_eq!(ids(""), ["b.desktop", "a.desktop"]);
        assert_eq!(
            ids("[Default Applications]\ntext/rust=gone.desktop;c.desktop\n"),
            ["c.desktop", "b.desktop", "a.desktop"]
        );
        assert_eq!(
            ids("[Removed Associations]\ntext/rust=b.desktop;\n"),
            ["a.desktop"]
        );
    }
}
