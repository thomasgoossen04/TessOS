//! `tess-gpu`, which shows the graphics cards, keeps the owner's choices and starts programs on a
//! chosen card. `tess-gpu run -- %command%` in a game's launch options in Steam puts that game on
//! the dedicated card. See `docs/gpu/index.md`.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use g1::cli::{Args, Commands};
use tess_gpu::{Choice, Config, DEVICES, cards_in};

/// Choose which graphics card programs use.
#[derive(Args)]
struct Cli {
    #[command]
    command: Option<Action>,
}

#[derive(Commands)]
enum Action {
    /// Show the cards, the mode and the choices.
    Status,
    /// Start a program on the dedicated card, or the integrated one.
    Run {
        /// Use the integrated card.
        integrated: bool,
        /// Use what is chosen for this app instead.
        app: Option<String>,
        /// The program and what it gets, after `--`.
        #[arg(positional)]
        command: Vec<OsString>,
    },
    /// Choose the card of an app: auto, integrated or dedicated.
    Set {
        /// The id of its `.desktop` file, such as `blender`.
        #[arg(positional)]
        app: String,
        #[arg(positional)]
        card: Choice,
    },
    /// Put everything on one card, or go by the choice of each app: auto, integrated or dedicated.
    Mode {
        #[arg(positional)]
        card: Choice,
    },
    /// Whether games start on the dedicated card on their own: dedicated or auto.
    Games {
        #[arg(positional)]
        card: Choice,
    },
}

fn config_file() -> Result<PathBuf, String> {
    tess_gpu::user_file().ok_or_else(|| "HOME is unset".into())
}

fn change(change: impl FnOnce(&mut Config)) -> Result<(), String> {
    let path = config_file()?;
    let mut config = Config::read(&path)?;
    change(&mut config);
    config.save(&path)
}

fn status() -> Result<(), String> {
    let config = Config::read(&config_file()?)?;
    let cards = cards_in(Path::new(DEVICES));
    let pair = tess_gpu::pair(&cards, &config);
    let mut out = std::io::stdout().lock();
    let mut print = || -> std::io::Result<()> {
        for card in &cards {
            let role = match &pair {
                Some(pair) if pair.integrated == *card => "integrated",
                Some(pair) if pair.dedicated == *card => "dedicated",
                _ => "-",
            };
            let power = match card.awake() {
                Some(true) => "awake",
                Some(false) => "asleep",
                None => "-",
            };
            writeln!(
                out,
                "{}  {role:10}  {power:6}  {} ({})",
                card.slot,
                card.name(),
                card.driver
            )?;
        }
        if pair.is_none() {
            writeln!(
                out,
                "No integrated and dedicated pair: programs stay on the desktop's card."
            )?;
        }
        write!(out, "\n{}", config.text())
    };
    print().map_err(|e| e.to_string())
}

/// Replaces this program with `command` on the chosen card.
fn run(integrated: bool, app: Option<String>, command: Vec<OsString>) -> Result<(), String> {
    let (program, args) = command
        .split_first()
        .ok_or("Name a program: tess-gpu run -- PROGRAM")?;
    let mut command = Command::new(program);
    command.args(args);
    let config = Config::load();
    let choice = match &app {
        _ if integrated => Choice::Integrated,
        Some(app) => config.choice(app, false),
        None => Choice::Dedicated,
    };
    if let Some(pair) = tess_gpu::here(&config) {
        tess_gpu::apply(&mut command, &pair, choice);
    }
    let failed = command.exec();
    Err(format!("can't run {}: {failed}", program.to_string_lossy()))
}

fn main() -> ExitCode {
    let done = match Cli::parse().command.unwrap_or(Action::Status) {
        Action::Status => status(),
        Action::Run {
            integrated,
            app,
            command,
        } => run(integrated, app, command),
        Action::Set { app, card } => change(|config| config.set(&app, card)),
        Action::Mode { card } => change(|config| config.mode = card),
        Action::Games { card } => match card {
            Choice::Integrated => Err("Games are `dedicated` or `auto`.".into()),
            card => change(|config| config.games = card == Choice::Dedicated),
        },
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "tess-gpu: {error}");
            ExitCode::FAILURE
        }
    }
}
