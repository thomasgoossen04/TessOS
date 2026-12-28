//! Running Windows programs with Proton through `umu-run`, which downloads what it needs.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use g1::uic::tr;

use crate::apps::{App, Library};

/// What `umu-run` takes for the newest version, which it then downloads.
pub(crate) const NEWEST: [&str; 2] = ["GE-Proton", "UMU-Proton"];

/// What to run in the Windows of an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Task {
    /// The app's own program.
    Program,
    /// An `.exe` or `.msi` that installs it.
    Install(PathBuf),
    /// One of [`PARTS`].
    Part(&'static str),
    /// Only gets Proton and Windows ready.
    Prepare,
}

/// Parts of Windows that programs may miss: what the owner sees, and winetricks' name for it.
pub(crate) const PARTS: [(&str, &str); 6] = [
    ("Visual C++", "vcrun2022"),
    (".NET Framework 4.8", "dotnet48"),
    (".NET Desktop 8", "dotnetdesktop8"),
    ("DirectX 9", "d3dx9"),
    ("Direct3D compiler", "d3dcompiler_47"),
    ("Microsoft fonts", "corefonts"),
];

/// The numbers in a version, for comparing `GE-Proton9-27` with `GE-Proton10-4`.
fn numbers(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

/// The names and folders of the Protons there are, the newest first.
pub(crate) fn protons(library: &Library) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for dir in ["umu/compatibilitytools", "Steam/compatibilitytools.d"] {
        for entry in std::fs::read_dir(library.data.join(dir))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let known = found.iter().any(|(other, _)| *other == name);
            if !known && entry.path().join("proton").is_file() {
                found.push((name, entry.path()));
            }
        }
    }
    found.sort_by(|a, b| numbers(&b.0).cmp(&numbers(&a.0)).then(a.0.cmp(&b.0)));
    found
}

/// The newest downloaded version of `family`, one of [`NEWEST`].
pub(crate) fn newest(library: &Library, family: &str) -> Option<String> {
    let mut all = protons(library).into_iter().map(|(name, _)| name);
    all.find(|name| name.starts_with(family))
}

/// What `umu-run` is told to use. A version that is gone makes way for the newest of its family.
fn proton(library: &Library, chosen: &str) -> String {
    let family = if chosen.starts_with(NEWEST[1]) {
        NEWEST[1]
    } else {
        NEWEST[0]
    };
    let found = protons(library)
        .into_iter()
        .find(|(name, _)| name == chosen);
    match found {
        Some((_, dir)) => dir.to_string_lossy().into_owned(),
        None => family.into(),
    }
}

/// Splits a line of arguments as Windows does: at spaces outside of quotes.
fn split(arguments: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in arguments.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ' ' if !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// The command for `task`. `beside` is whether the app runs already: Proton otherwise waits for it
/// to end.
fn command(library: &Library, app: &App, task: &Task, beside: bool) -> Result<Command, String> {
    let game = app.game && *task == Task::Program;
    let mut command = if game {
        let mut command = Command::new("gamemoderun");
        command.arg("umu-run");
        command
    } else {
        Command::new("umu-run")
    };
    command
        .env("WINEPREFIX", library.prefix(app))
        // Its windows are named after this, as `App::window_class` says.
        .env("GAMEID", format!("umu-{}", app.id))
        .env("PROTONPATH", proton(library, &app.proton))
        .env_remove("STORE")
        .stdin(Stdio::null());
    // Without Vulkan the window of this program draws with OpenGL, which it says for itself only.
    if std::env::var_os("VK_DRIVER_FILES").is_some_and(|files| files == "/dev/null") {
        command.env_remove("VK_DRIVER_FILES");
    }
    // A graphics card set aside for virtual machines is hidden from the session. A game gets it.
    if game && std::env::var_os("TESSOS_VM_CARD").is_some() {
        for hiding in [
            "TESSOS_VM_CARD",
            "VK_LOADER_DRIVERS_DISABLE",
            "__EGL_VENDOR_LIBRARY_FILENAMES",
        ] {
            command.env_remove(hiding);
        }
    }
    if !game {
        // For `tess-strata`, which gives the graphics card to everything that Steam's names are on.
        command.env("TESSOS_NO_GAME", "1");
    }
    if beside {
        command.env("PROTON_VERB", "run");
    }
    let dir = match task {
        Task::Program => {
            let exe = app
                .exe
                .as_ref()
                .ok_or_else(|| tr!("Choose its program first."))?;
            if !exe.is_file() {
                return Err(tr!("{path} is gone.", path = exe.display()));
            }
            if app.overlay {
                command.env("MANGOHUD", "1");
            }
            command.arg(exe).args(split(&app.arguments));
            exe.parent()
        }
        Task::Install(file) => {
            if !file.is_file() {
                return Err(tr!("{path} is gone.", path = file.display()));
            }
            if file
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("msi"))
            {
                let windows = file.to_string_lossy().replace('/', "\\");
                command.args(["msiexec", "/i"]).arg(format!("Z:{windows}"));
                command.env(
                    "STEAM_COMPAT_INSTALL_PATH",
                    file.parent().unwrap_or(Path::new("/")),
                );
            } else {
                command.arg(file);
            }
            file.parent()
        }
        Task::Part(verb) => {
            command.args(["winetricks", verb]);
            None
        }
        Task::Prepare => {
            command.arg("createprefix");
            None
        }
    };
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    Ok(command)
}

/// Runs `task` until it ends. What it prints goes to the app's log.
pub(crate) fn run(library: &Library, app: &App, task: &Task) -> Result<ExitStatus, String> {
    let beside = is_running(&library.prefix(app));
    let mut command = command(library, app, task, beside)?;
    if !beside && let Some(scale) = tess_gpu::x11_scale() {
        // Windows would show a game that doesn't know of scales in a lower resolution.
        let dpi = if app.game { 96 } else { tess_gpu::dpi(scale) };
        crate::dpi::set(&library.prefix(app), dpi)?;
    }
    if *task == Task::Program {
        // The id of its launcher, under which the owner chooses a graphics card.
        let id = format!("tessos-windows-{}", app.id);
        tess_gpu::prepare(&mut command, &id, app.game);
    }
    let path = library.log(app);
    let open = || {
        let mut options = File::options();
        options.create(true).append(true);
        if beside {
            return options.open(&path);
        }
        File::create(&path)?;
        options.open(&path)
    };
    let log = open().map_err(|e| {
        tr!(
            "can't write {path}: {error}",
            path = path.display(),
            error = e
        )
    })?;
    let copy = log.try_clone().map_err(|e| e.to_string())?;
    command.stdout(log).stderr(copy).status().map_err(|e| {
        let program = command.get_program().to_string_lossy();
        tr!("can't run {program}: {error}", program = program, error = e)
    })
}

/// The last `count` lines of the log.
pub(crate) fn log_end(library: &Library, app: &App, count: usize) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(library.log(app))?;
        let end = file.metadata()?.len();
        file.seek(SeekFrom::Start(end.saturating_sub(16 << 10)))?;
        let mut tail = Vec::new();
        file.take(16 << 10).read_to_end(&mut tail)?;
        Ok(tail)
    };
    let tail = read().unwrap_or_default();
    let text = String::from_utf8_lossy(&tail);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

/// Whether the end of the log is about a download and not yet about the program.
pub(crate) fn is_downloading(log: &str) -> bool {
    let last = log.lines().rev().find(|line| !line.trim().is_empty());
    last.is_some_and(|line| {
        [
            "Downloading",
            "Extracting",
            "Setting up",
            "Updating",
            "SHA",
            "Verifying",
        ]
        .iter()
        .any(|word| line.contains(word))
    })
}

/// Whether the environment of a process says that it belongs to `prefix`.
fn belongs(environ: &[u8], prefix: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    environ
        .split(|&b| b == 0)
        .filter_map(|var| var.strip_prefix(b"WINEPREFIX="))
        // Proton adds a folder of its own to it.
        .any(|value| Path::new(std::ffi::OsStr::from_bytes(value)).starts_with(prefix))
}

/// The processes in `prefix`.
fn processes(prefix: &Path) -> Vec<String> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().into_string().ok()?;
            if !pid.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let environ = std::fs::read(entry.path().join("environ")).ok()?;
            belongs(&environ, prefix).then_some(pid)
        })
        .collect()
}

pub(crate) fn is_running(prefix: &Path) -> bool {
    !processes(prefix).is_empty()
}

/// Ends everything in `prefix`: asks first, and insists after a few seconds.
pub(crate) fn stop(prefix: &Path) -> Result<(), String> {
    for signal in ["-TERM", "-KILL"] {
        for _ in 0..15 {
            let pids = processes(prefix);
            if pids.is_empty() {
                return Ok(());
            }
            // One that has ended in the meantime makes `kill` complain, so the next look decides.
            let _ = Command::new("/usr/bin/kill")
                .arg(signal)
                .arg("--")
                .args(pids)
                .stderr(Stdio::null())
                .status();
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    Err(tr!("It doesn't stop."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("tess-proton-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("scratch");
            Scratch(dir)
        }

        fn library(&self) -> Library {
            Library {
                data: self.0.clone(),
            }
        }

        fn proton(&self, dir: &str, name: &str) {
            let dir = self.0.join(dir).join(name);
            std::fs::create_dir_all(&dir).expect("proton");
            std::fs::write(dir.join("proton"), "").expect("proton");
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn words(command: &Command) -> Vec<String> {
        std::iter::once(command.get_program())
            .chain(command.get_args())
            .map(|word| word.to_string_lossy().into_owned())
            .collect()
    }

    fn env(command: &Command, key: &str) -> Option<String> {
        let mut all = command.get_envs();
        let (_, value) = all.find(|(name, _)| *name == OsStr::new(key))?;
        value.map(|value| value.to_string_lossy().into_owned())
    }

    #[test]
    fn a_game_gets_the_computer_and_an_app_does_not() {
        let scratch = Scratch::new("run");
        let library = scratch.library();
        let exe = scratch.0.join("play it.exe");
        std::fs::write(&exe, "MZ").expect("exe");
        let mut app = App {
            id: "play_it".into(),
            exe: Some(exe.clone()),
            arguments: "-w \"a b\"".into(),
            game: true,
            overlay: true,
            ..App::default()
        };
        let exe = exe.to_string_lossy().into_owned();
        let game = command(&library, &app, &Task::Program, false).expect("command");
        assert_eq!(words(&game), ["gamemoderun", "umu-run", &exe, "-w", "a b"]);
        assert_eq!(env(&game, "GAMEID").as_deref(), Some("umu-play_it"));
        assert_eq!(app.window_class(), "steam_app_play_it");
        assert_eq!(env(&game, "PROTONPATH").as_deref(), Some("GE-Proton"));
        assert_eq!(env(&game, "MANGOHUD").as_deref(), Some("1"));
        assert_eq!(env(&game, "TESSOS_NO_GAME"), None);

        app.game = false;
        let plain = command(&library, &app, &Task::Program, true).expect("command");
        assert_eq!(words(&plain)[0], "umu-run");
        assert_eq!(env(&plain, "TESSOS_NO_GAME").as_deref(), Some("1"));
        assert_eq!(env(&plain, "PROTON_VERB").as_deref(), Some("run"));

        let msi = scratch.0.join("tool.MSI");
        std::fs::write(&msi, "").expect("msi");
        let install = command(&library, &app, &Task::Install(msi), false).expect("command");
        let words = words(&install);
        assert_eq!(words[1..3], ["msiexec", "/i"]);
        assert!(words[3].starts_with("Z:\\") && words[3].ends_with("\\tool.MSI"));

        app.exe = Some(scratch.0.join("gone.exe"));
        assert!(command(&library, &app, &Task::Program, false).is_err());
    }

    #[test]
    fn an_app_keeps_its_proton() {
        let scratch = Scratch::new("versions");
        let library = scratch.library();
        assert_eq!(proton(&library, ""), "GE-Proton");
        assert_eq!(proton(&library, "UMU-Proton-9.0-4"), "UMU-Proton");
        scratch.proton("umu/compatibilitytools", "GE-Proton9-27");
        scratch.proton("umu/compatibilitytools", "GE-Proton10-4");
        scratch.proton("Steam/compatibilitytools.d", "UMU-Proton-9.0-4");
        assert_eq!(
            newest(&library, NEWEST[0]).as_deref(),
            Some("GE-Proton10-4")
        );
        assert_eq!(
            newest(&library, NEWEST[1]).as_deref(),
            Some("UMU-Proton-9.0-4")
        );
        assert!(proton(&library, "GE-Proton9-27").ends_with("/GE-Proton9-27"));
        assert_eq!(proton(&library, "GE-Proton8-1"), "GE-Proton");
    }

    #[test]
    fn a_process_belongs_to_one_prefix() {
        let prefix = Path::new("/data/windows/app/windows");
        let env = |value: &str| format!("HOME=/\0WINEPREFIX={value}\0").into_bytes();
        assert!(belongs(&env("/data/windows/app/windows"), prefix));
        assert!(belongs(&env("/data/windows/app/windows/pfx/"), prefix));
        assert!(!belongs(&env("/data/windows/app/windows2"), prefix));
        assert!(!belongs(b"", prefix));
    }

    #[test]
    fn everything_in_a_prefix_is_stopped() {
        let scratch = Scratch::new("stop");
        let mut child = Command::new("sleep")
            .arg("60")
            .env("WINEPREFIX", scratch.0.join("pfx"))
            .spawn()
            .expect("sleep");
        // Collects the child, which stays in /proc until then.
        let wait = std::thread::spawn(move || child.wait());
        // Its environment reads as empty for a moment after `spawn` returns.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !is_running(&scratch.0) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(is_running(&scratch.0));
        stop(&scratch.0).expect("stopped");
        assert!(!wait.join().expect("thread").expect("status").success());
        assert!(!is_running(&scratch.0));
    }
}
