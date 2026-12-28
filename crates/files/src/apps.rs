//! Which program opens a file: file types from the shared MIME database, programs from their
//! `.desktop` files and the owner's choices from `mimeapps.list`.

use g1::uic::tr;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use crate::paths;

/// The shared MIME database.
#[derive(Debug, Default)]
struct Types {
    /// Endings after the first dot, such as `tar.gz`, with the weight of each.
    endings: HashMap<String, (u32, String)>,
    names: HashMap<String, String>,
    /// What each type also is.
    parents: HashMap<String, Vec<String>>,
}

fn types() -> &'static Types {
    static TYPES: OnceLock<Types> = OnceLock::new();
    TYPES.get_or_init(Types::load)
}

impl Types {
    fn load() -> Types {
        let read = |name: &str| {
            paths::data_dirs()
                .iter()
                .filter_map(|dir| fs::read_to_string(dir.join("mime").join(name)).ok())
                .collect::<Vec<_>>()
                .join("\n")
        };
        Types::parse(&read("globs2"), &read("subclasses"))
    }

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
pub fn mime(path: &Path) -> String {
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

pub fn is_text(path: &Path) -> bool {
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
pub struct App {
    /// The name of its `.desktop` file.
    pub id: String,
    pub name: String,
    exec: String,
    /// The folder it wants to start in.
    dir: Option<PathBuf>,
    terminal: bool,
    shown: bool,
    mimes: Vec<String>,
    /// Whether it starts on the dedicated graphics card (`tess_gpu::demanding`).
    pub demanding: bool,
}

impl App {
    /// The program of a `.desktop` file, unless it is hidden or no program.
    pub fn parse(id: &str, text: &str) -> Option<App> {
        let mut app = App {
            id: id.into(),
            name: String::new(),
            exec: String::new(),
            dir: None,
            terminal: false,
            shown: true,
            mimes: Vec::new(),
            demanding: tess_gpu::demanding(text),
        };
        let mut kind = "";
        for (key, value) in settings(text) {
            match key {
                "Type" => kind = value,
                "Name" => app.name = value.into(),
                "Exec" => app.exec = unescape(value),
                "Path" if !value.is_empty() => app.dir = Some(value.into()),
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
        let groups: Vec<&[PathBuf]> = if many || files.is_empty() {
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

    /// Whether it is among the programs that menus list.
    pub fn listed(&self) -> bool {
        self.shown
    }

    pub fn open(&self, files: &[PathBuf]) -> Result<(), String> {
        self.start_in(files, files.first().and_then(|f| f.parent()))
    }

    /// Starts the program by itself.
    pub fn launch(&self) -> Result<(), String> {
        let home = paths::home();
        self.start_in(&[], Some(self.dir.as_deref().unwrap_or(&home)))
    }

    /// The command line it starts, to show to the owner.
    pub fn command(&self) -> String {
        let commands = self.commands(&[]);
        commands.first().map(|c| c.join(" ")).unwrap_or_default()
    }

    fn start_in(&self, files: &[PathBuf], dir: Option<&Path>) -> Result<(), String> {
        for command in self.commands(files) {
            let mut command = if self.terminal {
                ghostty(dir, &command)
            } else {
                let (program, args) = command
                    .split_first()
                    .ok_or_else(|| tr!("It has no command."))?;
                let mut process = Command::new(program);
                process.args(args);
                process
            };
            tess_gpu::prepare(&mut command, &self.id, self.demanding);
            start(&mut command, dir)?;
        }
        Ok(())
    }
}

/// The settings in the `[Desktop Entry]` part of a `.desktop` file.
fn settings(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .skip_while(|l| l.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
}

/// A value of a `.desktop` file without its escapes. An `Exec` line has its own below them, which
/// [`words`] reads.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') | None => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
        }
    }
    out
}

/// Whether a file is a shortcut to a program by its name.
pub fn is_shortcut(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".desktop")
}

/// The program that a shortcut starts.
pub fn shortcut(path: &Path) -> Option<App> {
    let name = path.file_name()?.to_string_lossy();
    if !is_shortcut(&name) {
        return None;
    }
    App::parse(&name, &fs::read_to_string(path).ok()?)
}

/// Whether a shortcut starts without a question: the owner made it executable, as programs do that
/// put one on the desktop, or it is the system's. A download is neither.
pub fn trusted(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).is_ok_and(|m| m.mode() & 0o100 != 0 || m.uid() == 0)
}

/// Lets a shortcut start without a question from now on.
pub fn trust(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path).map_err(|e| e.to_string())?.permissions();
    let mode = fs::Permissions::from_mode(mode.mode() | 0o100);
    fs::set_permissions(path, mode).map_err(|e| e.to_string())
}

/// The name of the program a shortcut stands for when it is a copy of an installed one in `dirs`,
/// whose file is named by its id, such as `org.kde.kate.desktop`. Others are named by their file.
pub fn installed_name(file: &str, dirs: &[PathBuf]) -> Option<String> {
    is_shortcut(file).then_some(())?;
    dirs.iter()
        .find_map(|dir| fs::read_to_string(dir.join("applications").join(file)).ok())
        .and_then(|text| App::parse(file, &text))
        .map(|app| app.name)
}

/// The picture of the icon a shortcut names.
pub fn shortcut_icon(path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(path).ok()?;
    let (_, icon) = settings(&text).find(|(key, _)| *key == "Icon")?;
    tess_bar::icons::find_icon_file(icon).or_else(|| {
        // Some name the picture's file instead of the icon.
        let (name, ext) = icon.rsplit_once('.')?;
        ["png", "svg", "xpm"]
            .contains(&ext)
            .then(|| tess_bar::icons::find_icon_file(name))?
    })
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
        .map_err(|e| tr!("{name} can't start: {error}", name = name, error = e))?;
    // Waiting for it keeps ended programs from piling up.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Opens Ghostty in `dir`, running `command` unless it is empty.
pub fn terminal(dir: Option<&Path>, command: &[String]) -> Result<(), String> {
    start(&mut ghostty(dir, command), dir)
}

fn ghostty(dir: Option<&Path>, command: &[String]) -> Command {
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
    ghostty
}

/// Another window on `dir`.
pub fn window(dir: &Path) -> Result<(), String> {
    let program = g1::current_exe().map_err(|e| e.to_string())?;
    start(Command::new(program).arg(dir), None)
}

/// A file in a window that only shows it.
pub fn preview(file: &Path) -> Result<(), String> {
    start(Command::new("tess-preview").arg(file), None)
}

/// The page of the settings with the wallpaper and the icons of the desktop.
pub fn wallpaper() -> Result<(), String> {
    start(
        Command::new("tess-settings").args(["--page", "wallpaper"]),
        None,
    )
}

/// A window with `files` selected in their folder.
pub fn show(files: &[PathBuf]) -> Result<(), String> {
    let program = g1::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(program);
    command.arg("--select");
    match files.first() {
        Some(file) => start(command.arg(file), None),
        None => Ok(()),
    }
}

/// `mime` and everything it also is.
pub fn lineage(mime: &str) -> Vec<String> {
    types().lineage(mime)
}

/// Every installed program, by name. The owner's own `.desktop` files hide the system's.
pub fn all() -> Vec<App> {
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
pub fn for_mime(mime: &str) -> Vec<App> {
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
pub fn pickable() -> Vec<App> {
    all().into_iter().filter(|a| a.shown).collect()
}

/// Makes `app` the one that opens `mimes`.
pub fn set_default(mimes: &[&str], app: &App) -> Result<(), String> {
    let out = Command::new("xdg-mime")
        .args(["default", &app.id])
        .args(mimes)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("xdg-mime can't run: {error}", error = e))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(tr!(
            "{name} could not be made the default.",
            name = app.name
        ))
    }
}

/// The installed programs, the owner's choices and the file types, read once, for looking up many
/// types.
#[derive(Debug, Default)]
pub struct Programs {
    apps: Vec<App>,
    choices: Choices,
    types: Types,
}

impl Programs {
    pub fn load() -> Programs {
        Programs {
            apps: all(),
            choices: Choices::load(),
            types: Types::load(),
        }
    }

    /// Programs that aren't read from the computer, with file types as lines of `globs2`.
    pub fn new(apps: Vec<App>, globs: &str) -> Programs {
        Programs {
            apps,
            choices: Choices::default(),
            types: Types::parse(globs, ""),
        }
    }

    /// The programs for `mime`, the one that opens it first.
    pub fn able(&self, mime: &str) -> Vec<App> {
        rank(mime, &self.apps, &self.choices, &self.types)
    }

    /// Whether the owner or the system chose a program for exactly `mime`, which then comes first
    /// in [`Programs::able`].
    pub fn is_chosen(&self, mime: &str) -> bool {
        let ids = self.choices.defaults.get(mime);
        ids.is_some_and(|ids| ids.iter().any(|id| self.apps.iter().any(|a| a.id == *id)))
    }

    /// Every program an owner can pick.
    pub fn pickable(&self) -> impl Iterator<Item = &App> {
        self.apps.iter().filter(|a| a.shown)
    }

    /// The type of files whose name ends in `ending`, such as `jpg`, `.jpg` or `tar.gz`.
    pub fn type_of(&self, ending: &str) -> Option<&str> {
        let ending = ending
            .trim()
            .trim_start_matches('*')
            .trim_start_matches('.');
        self.types.by_name(&format!("x.{ending}"))
    }

    /// Whether `app` says it opens `mime` or something `mime` also is.
    pub fn handles(&self, app: &App, mime: &str) -> bool {
        let lineage = self.types.lineage(mime);
        lineage.iter().any(|mime| app.mimes.contains(mime))
    }

    /// Notes that `app` opens `mimes`, as [`set_default`] keeps it.
    pub fn choose(&mut self, mimes: &[&str], app: &App) {
        for mime in mimes {
            let ids = vec![app.id.clone()];
            self.choices.defaults.insert((*mime).to_owned(), ids);
        }
    }
}

/// Opens `files` with the program for each. The error is the first file no program opens.
pub fn open(files: &[PathBuf]) -> Result<(), Unopened> {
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

pub enum Unopened {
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
    fn a_shortcut_starts_its_program_without_files() {
        let text = "[Desktop Entry]\nType=Application\nName=Zelda\nPath=/games\n\
                    Exec=env WINEPREFIX=\"/home/a b\" wine C:\\\\\\\\Start\\\\ Menu\\\\\\\\Zelda.lnk %u\n";
        let app = App::parse("zelda.desktop", text).expect("app");
        assert_eq!(app.dir.as_deref(), Some(Path::new("/games")));
        let want = [
            "env",
            "WINEPREFIX=/home/a b",
            "wine",
            "C:\\Start Menu\\Zelda.lnk",
        ];
        assert_eq!(app.commands(&[]), [want]);
    }

    #[test]
    fn only_executable_shortcuts_are_trusted_and_ids_get_names() {
        let dir = std::env::temp_dir().join(format!("tess-shortcut-{}", std::process::id()));
        let apps = dir.join("applications");
        fs::create_dir_all(&apps).expect("folder");
        let file = apps.join("steam.desktop");
        fs::write(
            &file,
            "[Desktop Entry]\nType=Application\nName=Steam\nExec=steam\n",
        )
        .expect("file");
        let dirs = [dir.clone()];
        assert_eq!(installed_name("steam.desktop", &dirs), Some("Steam".into()));
        assert_eq!(installed_name("Half-Life 2.desktop", &dirs), None);
        // The tests may run as root, whose files are the system's.
        if !trusted(&file) {
            trust(&file).expect("trust");
        }
        assert!(trusted(&file));
        fs::remove_dir_all(dir).expect("clean up");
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

    #[test]
    fn a_choice_counts_for_its_type_only() {
        let apps = vec![
            app("a.desktop", "a", "image/png;"),
            app("b.desktop", "b", "image/png;image/jpeg;"),
        ];
        let mut programs = Programs::new(apps, "50:image/png:*.png\n50:x/tar:*.tar.gz\n");
        assert_eq!(programs.type_of(".PNG"), Some("image/png"));
        assert_eq!(programs.type_of("tar.gz"), Some("x/tar"));
        assert_eq!(programs.type_of("nope"), None);
        assert!(!programs.is_chosen("image/png"));
        let b = programs.able("image/jpeg").remove(0);
        assert!(programs.handles(&b, "image/png") && !programs.handles(&b, "x/tar"));
        programs.choose(&["image/png"], &b);
        assert!(programs.is_chosen("image/png") && !programs.is_chosen("image/jpeg"));
        assert_eq!(programs.able("image/png")[0], b);
    }
}
