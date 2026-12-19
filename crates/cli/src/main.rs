//! `tess`: forks TessOS apps, rebuilds the forks and keeps them through updates.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod apps;
mod source;

use g1::cli::{Args, Commands};
use source::{Rebase, Source};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Where the `tess-source` package puts the source.
const SHIPPED: &str = "/usr/share/tessos/source";

/// How many conflicting commits of one update the AI is asked about.
const ROUNDS: usize = 8;

/// Fork TessOS apps and keep the forks updated.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Build an app from your copy of the source and install it in place of the shipped one.
    Fork {
        #[arg(positional)]
        app: String,
    },
    /// Build and install your forks again after editing them, or one of them.
    Build {
        #[arg(positional)]
        app: Option<String>,
    },
    /// Update the system, replay your changes on the new source and rebuild the forks.
    Update,
    /// Return an app to the shipped version and drop your changes to it.
    Reset {
        #[arg(positional)]
        app: String,
    },
    /// Go on with an update after resolving its conflicts.
    Continue,
    /// Give up a conflicting update and keep your forks as they are.
    Keep,
    /// Show the forked apps and the state of the source.
    Status,
    /// Choose whether the AI resolves conflicts: `on` or `off`.
    Ai {
        #[arg(positional)]
        state: String,
    },
}

struct Paths {
    source: Source,
    settings: PathBuf,
    cache: PathBuf,
}

impl Paths {
    fn of(home: &Path) -> Paths {
        Paths {
            source: Source {
                shipped: SHIPPED.into(),
                dir: home.join(".local/share/tessos/source"),
            },
            settings: home.join(".config/tessos/fork.conf"),
            cache: home.join(".cache/tessos/fork"),
        }
    }
}

/// Runs a program on the terminal.
fn run(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|e| format!("can't run {name}: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("{name} failed: {status}"))
}

fn sudo(args: &[&str]) -> Result<(), String> {
    run(Command::new("sudo").args(args))
}

fn forked() -> Result<Vec<String>, String> {
    let out = Command::new("pacman")
        .arg("-Q")
        .output()
        .map_err(|e| format!("can't run pacman: {e}"))?;
    out.status
        .success()
        .then(|| apps::forked(&String::from_utf8_lossy(&out.stdout)))
        .ok_or_else(|| "pacman can't list the installed packages".into())
}

/// Builds the forked package of `package` from the owner's source and installs it.
fn install(paths: &Paths, package: &str) -> Result<(), String> {
    let source = &paths.source.dir;
    apps::fork_recipe(source, package)?;
    let out = paths.cache.join(package);
    match std::fs::remove_dir_all(&out) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("can't remove {}: {e}", out.display()));
        }
        _ => {}
    }
    std::fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;
    run(Command::new("makepkg")
        .args(["-p", "PKGBUILD.fork", "--force", "--syncdeps"])
        .current_dir(source.join("pkg").join(package))
        .env("PKGDEST", &out)
        .env("SRCDEST", &out)
        .env("BUILDDIR", out.join("build")))?;
    let archive = apps::built(&out, package)?;
    sudo(&["pacman", "-U", &archive.to_string_lossy()])
}

/// Builds every fork, going on past one that fails.
fn rebuild(paths: &Paths, packages: &[String]) -> Result<(), String> {
    let mut failed = Vec::new();
    for package in packages {
        if let Err(e) = install(paths, package) {
            eprintln!("tess: {package}: {e}");
            failed.push(package.as_str());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "these forks keep their old build: {}",
            failed.join(", ")
        ))
    }
}

fn ai_on(paths: &Paths) -> bool {
    std::fs::read_to_string(&paths.settings).is_ok_and(|text| text.lines().any(|l| l == "ai=on"))
}

/// Lets the AI resolve the conflicts, if the owner turned that on. Stops with what to do when they
/// are left.
fn settle(paths: &Paths, mut rebase: Rebase) -> Result<(), String> {
    for _ in 0..ROUNDS {
        let Rebase::Conflict(files) = &rebase else {
            return Ok(());
        };
        if !ai_on(paths) {
            break;
        }
        let request = format!(
            "Resolve the git merge conflicts in these files: {}. Between <<<<<<< and ======= is \
             the new TessOS release, between ======= and >>>>>>> is the owner's change. Keep what \
             the owner's change does, adapted to the release, and remove every conflict marker. \
             Change nothing else and run no git command that changes the repository.",
            files.join(", ")
        );
        if let Err(e) = run(Command::new("tess-agent")
            .arg("--")
            .arg(&request)
            .current_dir(&paths.source.dir))
        {
            eprintln!("tess: {e}");
            break;
        }
        let next = paths.source.resume()?;
        if next == rebase {
            break;
        }
        rebase = next;
    }
    match rebase {
        Rebase::Done => Ok(()),
        Rebase::Conflict(files) => Err(format!(
            "your changes conflict with the release in {}:\n  {}\nYour forks keep their old \
             build. Edit the files and run `tess continue`, run `tess keep` to stay on them, or \
             `tess reset <app>` to return to the shipped version.",
            paths.source.dir.display(),
            files.join("\n  ")
        )),
    }
}

fn status(paths: &Paths) -> Result<(), String> {
    let forks = forked()?;
    if forks.is_empty() {
        println!("No app is forked.");
    } else {
        println!("Forked: {}", forks.join(", "));
        println!("Source: {}", paths.source.dir.display());
    }
    println!(
        "AI resolves conflicts: {}",
        if ai_on(paths) { "on" } else { "off" }
    );
    if paths.source.rebasing() {
        println!("An update is stopped at a conflict.");
    }
    Ok(())
}

fn act(action: Action, paths: &Paths) -> Result<(), String> {
    let source = &paths.source;
    match action {
        Action::Fork { app } => {
            sudo(&["pacman", "-S", "--needed", "base-devel", "git", "rust"])?;
            settle(paths, source.sync()?)?;
            install(paths, &apps::package(&source.dir, &app)?)
        }
        Action::Build { app } => {
            // The copy is built as it is, so that a fork kept back from an update can still change.
            if source.rebasing() {
                return Err(
                    "an update is stopped at a conflict: run `tess continue` or `tess keep`".into(),
                );
            }
            if !source.dir.is_dir() {
                return Err("nothing is forked: run `tess fork <app>`".into());
            }
            let forks = forked()?;
            let chosen = match app {
                Some(app) => {
                    let package = apps::package(&source.dir, &app)?;
                    if !forks.contains(&package) {
                        return Err(format!("{app} is not forked: run `tess fork {app}`"));
                    }
                    vec![package]
                }
                None => forks,
            };
            rebuild(paths, &chosen)
        }
        Action::Update => {
            sudo(&["pacman", "-Syu"])?;
            let forks = forked()?;
            if forks.is_empty() && !source.dir.is_dir() {
                return Ok(());
            }
            settle(paths, source.sync()?)?;
            rebuild(paths, &forks)
        }
        Action::Reset { app } => {
            // The shipped source names the apps even before there is a copy of it.
            let package = apps::package(&source.shipped, &app)?;
            let forks = forked()?;
            if forks.contains(&package) {
                // Naming the repository lets pacman go back from the fork's higher version.
                sudo(&["pacman", "-S", &format!("tessos/{package}")])?;
            }
            // With the only fork go the edits outside its own folders.
            let last = forks == [package.clone()];
            source.reset(&apps::paths(&package), last)
        }
        Action::Continue => {
            settle(paths, source.resume()?)?;
            rebuild(paths, &forked()?)
        }
        Action::Keep => source.abort(),
        Action::Status => status(paths),
        Action::Ai { state } => {
            if state != "on" && state != "off" {
                return Err("say `on` or `off`".into());
            }
            let file = &paths.settings;
            g1::fs::write_atomic(file, format!("ai={state}\n").as_bytes())
                .map_err(|e| format!("can't write {}: {e}", file.display()))
        }
    }
}

fn start(cli: Cli) -> Result<(), String> {
    let uid = std::fs::metadata("/proc/self")
        .map_err(|e| e.to_string())?
        .uid();
    if uid == 0 {
        return Err("run tess as the owner, without sudo".into());
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    act(cli.command, &Paths::of(Path::new(&home)))
}

fn main() -> ExitCode {
    match start(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess: {e}");
            ExitCode::FAILURE
        }
    }
}
