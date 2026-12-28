//! The apps the owner added, each an AppImage in `~/Applications` with a launcher, and the files
//! that start without a question. The launcher holds everything about an app.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::uic::tr;

use crate::bundle::Bundle;
use crate::run;

const PREFIX: &str = "tessos-appimage-";
/// The key in a launcher that has the path of the AppImage as it is, without the escapes of `Exec`.
const FILE: &str = "X-TessOS-AppImage";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    pub id: String,
    pub name: String,
    pub version: String,
    pub file: PathBuf,
}

/// The settings in the `[Desktop Entry]` part of a `.desktop` file.
pub(crate) fn settings(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
}

/// An id from a name, safe as a part of a file's name.
pub(crate) fn id_of(name: &str) -> String {
    let id: String = name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '.' | '-' => c,
            _ => '_',
        })
        .take(80)
        .collect();
    let id = id.trim_matches(['.', '_', '-']);
    if id.is_empty() { "app" } else { id }.to_owned()
}

/// `text` on one line, for a file with a value on each.
fn line(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.trim().to_owned()
}

/// A path as one word of an `Exec` line.
fn quoted(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            // Once for the word and once for the value of a .desktop file.
            '\\' => out.push_str("\\\\\\\\"),
            '"' | '`' | '$' => out.extend(['\\', '\\', c]),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out + "\""
}

/// What follows the program in an `Exec` line, such as `--no-sandbox %U`.
fn arguments(exec: &str) -> &str {
    let mut quoted = false;
    let end = exec.find(|c: char| {
        quoted ^= c == '"';
        c.is_whitespace() && !quoted
    });
    let (program, rest) = exec.split_at(end.unwrap_or(exec.len()));
    // Behind `env` comes another program, which isn't the AppImage.
    if program.ends_with("env") {
        ""
    } else {
        rest.trim()
    }
}

/// The launcher of an app: what its own one says, but starting the AppImage at `file`.
fn launcher(bundle: &Bundle, file: &Path, icon: Option<&Path>) -> String {
    let file = file.to_string_lossy();
    let icon = icon.map_or("application-x-executable".into(), |icon| {
        icon.to_string_lossy().replace('\\', "\\\\")
    });
    let mut exec = "";
    let mut class = &*bundle.stem;
    let mut named = false;
    let mut kept = String::new();
    for (key, value) in settings(&bundle.desktop) {
        match key.split('[').next().unwrap_or_default() {
            "Exec" => exec = arguments(value),
            "StartupWMClass" if !value.is_empty() => class = value,
            "Name" | "GenericName" | "Comment" | "Categories" | "MimeType" | "Keywords"
            | "Terminal" | "StartupNotify" | "X-AppImage-Version" => {
                named |= key == "Name";
                kept += &format!("{key}={}\n", line(value));
            }
            _ => {}
        }
    }
    if !named {
        kept += &format!("Name={}\n", line(&bundle.name).replace('\\', "\\\\"));
    }
    let exec = format!("{} {}", quoted(&file), line(exec));
    format!(
        "[Desktop Entry]\nType=Application\n{kept}Exec={}\nIcon={icon}\nStartupWMClass={}\n\
         {FILE}={file}\n",
        exec.trim_end(),
        line(class),
    )
}

#[derive(Debug, Clone)]
pub(crate) struct Library {
    pub home: PathBuf,
    data: PathBuf,
    state: PathBuf,
    cache: PathBuf,
}

fn failed(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| {
        tr!(
            "can't change {path}: {error}",
            path = path.display(),
            error = e
        )
    }
}

fn remove_file(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(path)(e)),
        _ => Ok(()),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    g1::fs::write_atomic(path, bytes).map_err(|e| {
        tr!(
            "can't write {path}: {error}",
            path = path.display(),
            error = e
        )
    })
}

/// Moves a file, also to another drive. A file that can't be deleted there stays.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if from == to || fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let part = to.with_extension("part");
    let copied = fs::copy(from, &part).and_then(|_| fs::rename(&part, to));
    if let Err(e) = copied {
        let _ = fs::remove_file(&part);
        return Err(failed(to)(e));
    }
    let _ = fs::remove_file(from);
    Ok(())
}

/// How the list of trusted files names one. Another file at the same place has another size or
/// date, and asks again.
fn mark(file: &Path) -> Option<String> {
    let path = file.to_str().filter(|p| !p.contains(char::is_control))?;
    let data = fs::metadata(file).ok()?;
    Some(format!("{} {} {path}", data.len(), data.mtime()))
}

impl Library {
    pub(crate) fn new(home: &Path) -> Library {
        let dir = |name: &str, or: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(or))
        };
        Library {
            home: home.into(),
            data: dir("XDG_DATA_HOME", ".local/share"),
            state: dir("XDG_STATE_HOME", ".local/state"),
            cache: dir("XDG_CACHE_HOME", ".cache"),
        }
    }

    #[cfg(test)]
    pub(crate) fn at(home: &Path) -> Library {
        Library {
            home: home.into(),
            data: home.join("data"),
            state: home.join("state"),
            cache: home.join("cache"),
        }
    }

    /// What the last program printed.
    pub(crate) fn log(&self) -> PathBuf {
        self.cache.join("tessos/appimage.log")
    }

    pub(crate) fn scratch(&self) -> PathBuf {
        let name = format!("tessos/appimage-{}", std::process::id());
        self.cache.join(name)
    }

    fn launchers(&self) -> PathBuf {
        self.data.join("applications")
    }

    fn launcher(&self, id: &str) -> PathBuf {
        self.launchers().join(format!("{PREFIX}{id}.desktop"))
    }

    pub(crate) fn icon(&self, id: &str) -> PathBuf {
        self.data.join(format!("tessos/appimages/{id}.png"))
    }

    /// The added apps, by name.
    pub(crate) fn apps(&self) -> Vec<App> {
        let mut apps: Vec<App> = fs::read_dir(self.launchers())
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().into_string().ok()?;
                let id = name.strip_prefix(PREFIX)?.strip_suffix(".desktop")?;
                let text = fs::read_to_string(entry.path()).ok()?;
                let get = |key| settings(&text).find(|(k, _)| *k == key).map(|(_, v)| v);
                Some(App {
                    id: id.into(),
                    name: get("Name")?.into(),
                    version: get("X-AppImage-Version").unwrap_or_default().into(),
                    file: get(FILE)?.into(),
                })
            })
            .collect();
        apps.sort_by_key(|app| (app.name.to_lowercase(), app.id.clone()));
        apps
    }

    /// Moves the AppImage to the owner's apps and gives it a launcher. It takes the place of
    /// another version of the same app.
    pub(crate) fn add(&self, bundle: &Bundle, file: &Path) -> Result<App, String> {
        let dir = self.home.join("Applications");
        fs::create_dir_all(&dir).map_err(failed(&dir))?;
        let before = self.apps().into_iter().find(|app| app.id == bundle.id);
        let place = match before {
            Some(app) if self.owns(&app.file) => app.file,
            _ => self.place(&dir, &bundle.name, file),
        };
        move_file(file, &place)?;
        run::allow(&place)?;
        let icon = self.icon(&bundle.id);
        if bundle.icon.is_empty() {
            remove_file(&icon)?;
        } else {
            write(&icon, &bundle.icon)?;
        }
        let shown = (!bundle.icon.is_empty()).then_some(&*icon);
        let text = launcher(bundle, &place, shown);
        write(&self.launcher(&bundle.id), text.as_bytes())?;
        self.refresh();
        Ok(App {
            id: bundle.id.clone(),
            name: bundle.name.clone(),
            version: bundle.version.clone(),
            file: place,
        })
    }

    /// A free path in `dir`, or the one `file` has. The name has no version in it, so that apps
    /// that update themselves replace the file instead of adding one that no launcher knows.
    fn place(&self, dir: &Path, name: &str, file: &Path) -> PathBuf {
        let name: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .take(60)
            .collect();
        let name = match name.trim_matches('-') {
            "" => "App",
            name => name,
        };
        (1..)
            .map(|n| match n {
                1 => dir.join(format!("{name}.AppImage")),
                n => dir.join(format!("{name}-{n}.AppImage")),
            })
            .find(|path| path == file || !path.exists())
            .unwrap_or_else(|| file.to_owned())
    }

    /// Whether the file is one that this put there. What a launcher names could be anything.
    fn owns(&self, file: &Path) -> bool {
        file.parent() == Some(&self.home.join("Applications"))
            && file.extension().is_some_and(|e| e == "AppImage")
    }

    /// Deletes the app. What it saved elsewhere stays.
    pub(crate) fn remove(&self, app: &App) -> Result<(), String> {
        if self.owns(&app.file) {
            remove_file(&app.file)?;
        }
        remove_file(&self.icon(&app.id))?;
        remove_file(&self.launcher(&app.id))?;
        self.refresh();
        Ok(())
    }

    /// Tells other programs which files and links the apps open.
    fn refresh(&self) {
        let _ = Command::new("update-desktop-database")
            .arg("-q")
            .arg(self.launchers())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn list(&self) -> PathBuf {
        self.state.join("tessos/appimages")
    }

    fn marks(&self) -> Vec<String> {
        let text = fs::read_to_string(self.list()).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// The files that start without a question.
    pub(crate) fn trusted(&self) -> Vec<PathBuf> {
        self.marks()
            .iter()
            .filter_map(|mark| mark.splitn(3, ' ').nth(2))
            .map(PathBuf::from)
            .collect()
    }

    /// Starts the file without a question from now on, or asks again.
    pub(crate) fn trust(&self, file: &Path, on: bool) -> Result<(), String> {
        let mut marks = self.marks();
        marks.retain(|mark| mark.splitn(3, ' ').nth(2).map(Path::new) != Some(file));
        if on {
            marks.push(mark(file).ok_or_else(|| tr!("This file can't be remembered."))?);
        }
        let text: String = marks.iter().map(|mark| format!("{mark}\n")).collect();
        write(&self.list(), text.as_bytes())
    }

    /// Whether opening the file starts it: an added app, or one the owner trusts.
    pub(crate) fn starts(&self, file: &Path) -> bool {
        mark(file).is_some_and(|mark| self.marks().contains(&mark))
            || self.apps().iter().any(|app| app.file == file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> (PathBuf, Library) {
        let home = std::env::temp_dir().join(format!("tess-{name}-{}", std::process::id()));
        fs::create_dir_all(home.join("Downloads")).expect("scratch");
        let library = Library::at(&home);
        (home, library)
    }

    fn bundle(version: &str) -> Bundle {
        Bundle {
            id: "org.my.tool".into(),
            name: "My Tool".into(),
            version: version.into(),
            stem: "org.my.Tool".into(),
            desktop: format!(
                "[Desktop Entry]\nName=My Tool\nName[nl]=Gereedschap\nExec=AppRun --flag %U\n\
                 TryExec=tool\nMimeType=x-scheme-handler/tool;\nX-AppImage-Version={version}\n\
                 Actions=x;\n[Desktop Action x]\nExec=evil\n"
            ),
            icon: b"\x89PNG".to_vec(),
            ..Bundle::default()
        }
    }

    #[test]
    fn an_app_is_added_updated_and_removed() {
        let (home, library) = scratch("appimage-add");
        let download = home.join("Downloads/tool-1.0.AppImage");
        fs::write(&download, "one").expect("file");
        let app = library.add(&bundle("1.0"), &download).expect("added");
        assert_eq!(app.file, home.join("Applications/My-Tool.AppImage"));
        assert!(!download.exists() && library.starts(&app.file));
        let mode = fs::metadata(&app.file).expect("it").permissions().mode();
        assert_eq!(mode & 0o100, 0o100);
        let text = fs::read_to_string(library.launcher(&app.id)).expect("launcher");
        let exec = format!("\nExec=\"{}\" --flag %U\n", app.file.display());
        assert!(text.contains(&exec), "{text}");
        assert!(text.contains("\nName[nl]=Gereedschap\n") && !text.contains("evil"));
        assert!(text.contains("\nStartupWMClass=org.my.Tool\n") && !text.contains("TryExec"));
        assert!(library.icon(&app.id).exists());

        fs::write(&download, "two").expect("file");
        let newer = library.add(&bundle("2.0"), &download).expect("updated");
        assert_eq!(library.apps(), std::slice::from_ref(&newer));
        assert_eq!((&*newer.version, &newer.file), ("2.0", &app.file));
        assert_eq!(fs::read_to_string(&app.file).expect("it"), "two");

        // Another app of the same name gets a file of its own.
        fs::write(&download, "other").expect("file");
        let other = Bundle {
            id: "other".into(),
            ..bundle("1.0")
        };
        let other = library.add(&other, &download).expect("added");
        assert_eq!(other.file, home.join("Applications/My-Tool-2.AppImage"));

        library.remove(&newer).expect("removed");
        assert!(!newer.file.exists() && !library.icon(&newer.id).exists());
        assert_eq!(library.apps(), [other]);
        fs::remove_dir_all(home).expect("remove scratch");
    }

    #[test]
    fn only_files_of_its_own_are_deleted() {
        let (home, library) = scratch("appimage-own");
        let precious = home.join("Downloads/thesis.AppImage");
        fs::write(&precious, "mine").expect("file");
        let app = App {
            id: "x".into(),
            name: "X".into(),
            version: String::new(),
            file: precious.clone(),
        };
        library.remove(&app).expect("nothing to do");
        assert!(precious.exists());
        fs::remove_dir_all(home).expect("remove scratch");
    }

    #[test]
    fn a_trusted_file_starts_until_it_changes() {
        let (home, library) = scratch("appimage-trust");
        let file = home.join("Downloads/a tool.AppImage");
        fs::write(&file, "one").expect("file");
        assert!(!library.starts(&file));
        library.trust(&file, true).expect("trusted");
        library.trust(&file, true).expect("twice");
        assert!(library.starts(&file));
        assert_eq!(library.trusted(), std::slice::from_ref(&file));
        fs::write(&file, "another").expect("file");
        assert!(!library.starts(&file));
        library.trust(&file, false).expect("forgotten");
        assert!(library.trusted().is_empty());
        fs::remove_dir_all(home).expect("remove scratch");
    }

    #[test]
    fn launchers_escape_what_they_quote() {
        assert_eq!(quoted("/a b/50%$x"), "\"/a b/50%%\\\\$x\"");
        assert_eq!(arguments("\"my app\" --x %U"), "--x %U");
        assert_eq!(arguments("env A=1 tool %U"), "");
        assert_eq!(arguments("tool"), "");
        assert_eq!(id_of("../Ünï Tool"), "n__tool");
        assert_eq!(id_of("../"), "app");
        let plain = Bundle {
            name: "Tool\nExec=evil".into(),
            ..Bundle::default()
        };
        let text = launcher(&plain, Path::new("/x.AppImage"), None);
        assert_eq!(text.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
    }
}
