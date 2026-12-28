//! The owner's Windows apps: a folder for each, with its settings, its icon and a Windows of its
//! own, and the launcher that shows it among the other programs.

use std::path::{Path, PathBuf};

use g1::uic::tr;

/// One app, as its `app.conf` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct App {
    /// The name of its folder.
    pub id: String,
    pub name: String,
    /// The program, or nothing while none was found or chosen.
    pub exe: Option<PathBuf>,
    /// What the program gets, written as on a command line.
    pub arguments: String,
    /// The folder the owner added, for a program that came without an installer.
    pub folder: Option<PathBuf>,
    /// The Proton it uses: the name of its folder, or empty for the newest GE-Proton.
    pub proton: String,
    /// Whether it gets the whole computer: GameMode, and the graphics card without the AI on it.
    pub game: bool,
    /// Whether MangoHud shows frames per second over it.
    pub overlay: bool,
    /// Whether it is among the other programs in Spotlight and the start menu.
    pub listed: bool,
}

/// `text` on one line, for a file with a value on each.
fn line(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.trim().to_owned()
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl App {
    fn parse(id: &str, text: &str) -> App {
        let mut app = App {
            id: id.into(),
            name: id.into(),
            ..App::default()
        };
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let value = value.trim();
            let path = || Some(PathBuf::from(value)).filter(|path| path.is_absolute());
            match key.trim() {
                "name" if !value.is_empty() => app.name = value.into(),
                "exe" => app.exe = path(),
                "arguments" => app.arguments = value.into(),
                "folder" => app.folder = path(),
                "proton" if !value.contains('/') && !value.starts_with('.') => {
                    app.proton = value.into();
                }
                "game" => app.game = value == "yes",
                "overlay" => app.overlay = value == "yes",
                "listed" => app.listed = value == "yes",
                _ => {}
            }
        }
        app
    }

    fn text(&self) -> String {
        let path = |path: &Option<PathBuf>| {
            path.as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let yes = |on: bool| if on { "yes" } else { "no" }.to_owned();
        [
            ("name", self.name.clone()),
            ("exe", path(&self.exe)),
            ("arguments", self.arguments.clone()),
            ("folder", path(&self.folder)),
            ("proton", self.proton.clone()),
            ("game", yes(self.game)),
            ("overlay", yes(self.overlay)),
            ("listed", yes(self.listed)),
        ]
        .iter()
        .map(|(key, value)| format!("{key} = {}\n", line(value)))
        .collect()
    }

    /// What its windows call themselves, by which the dock finds its icon.
    pub(crate) fn window_class(&self) -> String {
        format!("steam_app_{}", self.id)
    }

    fn launcher(&self, icon: &Path) -> String {
        let escape = |text: &str| line(text).replace('\\', "\\\\");
        let icon = if icon.is_file() {
            escape(&icon.to_string_lossy())
        } else {
            "applications-games".into()
        };
        let category = if self.game { "Game" } else { "Utility" };
        format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment=Windows app\n\
             Exec=tess-proton --launch {}\nIcon={icon}\nStartupWMClass={}\nCategories={category};\n",
            escape(&self.name),
            self.id,
            self.window_class(),
        )
    }
}

/// Where the apps are.
#[derive(Debug, Clone)]
pub(crate) struct Library {
    /// `~/.local/share`.
    pub data: PathBuf,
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

impl Library {
    pub(crate) fn new(home: &Path) -> Library {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        Library {
            data: data
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(".local/share")),
        }
    }

    fn root(&self) -> PathBuf {
        self.data.join("tessos/windows")
    }

    pub(crate) fn dir(&self, app: &App) -> PathBuf {
        self.root().join(&app.id)
    }

    /// The Windows of the app, which Wine calls a prefix.
    pub(crate) fn prefix(&self, app: &App) -> PathBuf {
        self.dir(app).join("windows")
    }

    pub(crate) fn icon(&self, app: &App) -> PathBuf {
        self.dir(app).join("icon.png")
    }

    /// What the last run printed.
    pub(crate) fn log(&self, app: &App) -> PathBuf {
        self.dir(app).join("log")
    }

    /// Is there once the owner stopped the app, so that its end is no failure.
    pub(crate) fn stopped(&self, app: &App) -> PathBuf {
        self.dir(app).join("stopped")
    }

    fn launcher(&self, app: &App) -> PathBuf {
        let name = format!("tessos-windows-{}.desktop", app.id);
        self.data.join("applications").join(name)
    }

    pub(crate) fn find(&self, id: &str) -> Option<App> {
        if !valid_id(id) {
            return None;
        }
        let text = std::fs::read_to_string(self.root().join(id).join("app.conf")).ok()?;
        Some(App::parse(id, &text))
    }

    /// All apps, by name.
    pub(crate) fn apps(&self) -> Vec<App> {
        let mut apps: Vec<App> = std::fs::read_dir(self.root())
            .into_iter()
            .flatten()
            .filter_map(|entry| self.find(entry.ok()?.file_name().to_str()?))
            .collect();
        apps.sort_by_key(|app| (app.name.to_lowercase(), app.id.clone()));
        apps
    }

    /// Makes the folder of a new app, whose id comes from its name.
    pub(crate) fn add(&self, mut app: App) -> Result<App, String> {
        app.name = line(&app.name);
        let mut base = String::new();
        for c in app.name.to_lowercase().chars() {
            if c.is_ascii_alphanumeric() {
                base.push(c);
            } else if !base.is_empty() && !base.ends_with('_') {
                base.push('_');
            }
        }
        base.truncate(40);
        let base = match base.trim_matches('_') {
            "" => "app",
            base => base,
        };
        let root = self.root();
        std::fs::create_dir_all(&root).map_err(failed(&root))?;
        for number in 1.. {
            app.id = if number == 1 {
                base.to_owned()
            } else {
                format!("{base}_{number}")
            };
            let dir = self.dir(&app);
            match std::fs::create_dir(&dir) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(&dir)(e)),
            }
        }
        self.save(&app)?;
        Ok(app)
    }

    /// Writes the app's settings, and its launcher or the lack of one.
    pub(crate) fn save(&self, app: &App) -> Result<(), String> {
        let write = |path: &Path, text: String| {
            g1::fs::write_atomic(path, text.as_bytes()).map_err(|e| {
                tr!(
                    "can't write {path}: {error}",
                    path = path.display(),
                    error = e
                )
            })
        };
        write(&self.dir(app).join("app.conf"), app.text())?;
        let launcher = self.launcher(app);
        if app.listed && app.exe.is_some() {
            write(&launcher, app.launcher(&self.icon(app)))
        } else {
            remove_file(&launcher)
        }
    }

    /// Deletes the app with its Windows. A folder the owner added stays.
    pub(crate) fn remove(&self, app: &App) -> Result<(), String> {
        if !valid_id(&app.id) {
            return Err(tr!("There is no such app."));
        }
        remove_file(&self.launcher(app))?;
        let dir = self.dir(app);
        std::fs::remove_dir_all(&dir).map_err(failed(&dir))
    }
}

pub(crate) fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(path)(e)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_kept_listed_and_removed() {
        let data = std::env::temp_dir().join(format!("tess-proton-apps-{}", std::process::id()));
        let library = Library { data: data.clone() };
        let game = data.join("Games/It's = here");
        std::fs::create_dir_all(&game).expect("scratch");
        let new = App {
            name: "Süper Game\nExec=evil".into(),
            exe: Some(game.join("play.exe")),
            folder: Some(game.clone()),
            game: true,
            listed: true,
            ..App::default()
        };
        let app = library.add(new.clone()).expect("added");
        assert_eq!(app.id, "s_per_game_exec_evil");
        assert!(valid_id(&app.id));
        let second = library.add(new).expect("a second one");
        assert_eq!(second.id, "s_per_game_exec_evil_2");

        let read = library.find(&app.id).expect("kept");
        assert_eq!(read.exe, app.exe);
        assert_eq!(read.name, "Süper Game Exec=evil");
        assert!(read.game && read.listed && !read.overlay);
        let launcher = library.launcher(&app);
        let text = std::fs::read_to_string(&launcher).expect("launcher");
        assert_eq!(text.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
        assert!(text.contains("\nExec=tess-proton --launch s_per_game_exec_evil\n"));
        library
            .save(&App {
                listed: false,
                ..read
            })
            .expect("unlisted");
        assert!(!launcher.exists());

        // Wine links the whole computer into a prefix, which a removal must leave alone.
        let devices = library.prefix(&app).join("dosdevices");
        std::fs::create_dir_all(&devices).expect("prefix");
        std::os::unix::fs::symlink(&game, devices.join("z:")).expect("link");
        std::fs::write(game.join("play.exe"), "MZ").expect("game");
        library.remove(&app).expect("removed");
        assert!(game.join("play.exe").exists());
        assert_eq!(library.apps(), [second]);
        for id in ["", "..", "a/b", "A"] {
            assert!(library.find(id).is_none());
            let bad = App {
                id: id.into(),
                ..App::default()
            };
            assert!(library.remove(&bad).is_err(), "{id}");
        }
        std::fs::remove_dir_all(data).expect("remove scratch");
    }
}
