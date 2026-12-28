//! `tess-vault`, the owner's Bitwarden or Vaultwarden passwords in every program. See
//! `docs/vault/index.md`.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod agent;
mod ask;
mod bw;
mod conf;
mod ctap;
mod hand;
mod hid;
mod local;
mod passkey;
mod view;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use g1::cli::{Args, Commands};
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use g1::uic::tr;
use tess_ui::Appearance;

use bw::Stop;
use conf::{Conf, Server};

/// Find, type and copy what is in your vault.
#[derive(Args)]
struct Cli {
    /// Show a sample vault and change nothing on this computer.
    simulate: bool,
    #[command]
    command: Option<Action>,
}

#[derive(Commands)]
enum Action {
    /// Connect to a server, or change to another one.
    Setup,
    /// Lock the vault, so that it asks for the master password again.
    Lock,
    /// Save a copy of the vault on this computer in a folder.
    Backup {
        #[arg(positional)]
        folder: PathBuf,
    },
    /// Turn on what runs in the background. The plugin does this.
    Enable,
    /// Turn it off again. The plugin does this.
    Disable,
    /// Begin a session, with a locked vault unless it never locks. The desktop does this.
    Start,
    /// Lock the vault if it follows the screen. The lock screen does this.
    ScreenLocked,
    /// Hold the open vault, for which the key is on stdin. The window does this.
    Agent,
    /// Ask before a passkey is used, with the question on stdin. The agent does this.
    Passkey,
}

fn window(home: Option<&Path>, setup: bool) -> Result<(), String> {
    tess_ui::i18n::init();
    let look = Appearance::load();
    // Asked before this program has a window of its own.
    let target = home.and_then(|_| hand::Window::active());
    let mut vault = view::Vault::new(home.map(Into::into), look, target.clone(), setup);
    let options = AppOptions {
        window: WindowOptions {
            // English: a Hyprland rule finds the window by it.
            title: "Passwords".into(),
            size: (620, 660),
            min_size: Some((480, 420)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-vault".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut vault, options).map_err(|e| e.to_string())?;
    if let (Some(text), Some(target)) = (vault.to_type, target)
        && let Err(error) = target.type_text(&text)
    {
        hand::notify(&tr!("Nothing was typed"), &error);
        return Err(error);
    }
    Ok(())
}

fn run(cli: Cli) -> Result<(), String> {
    if cli.simulate {
        return match cli.command {
            None => window(None, false),
            Some(Action::Setup) => window(None, true),
            Some(Action::Passkey) => ask::run(true).map(drop),
            Some(_) => Err("--simulate shows only the windows".into()),
        };
    }
    let home: PathBuf = std::env::var_os("HOME").ok_or("HOME is unset")?.into();
    let conf = Conf::load(&home);
    let done = match cli.command {
        None => return window(Some(&home), false),
        Some(Action::Setup) => return window(Some(&home), true),
        Some(Action::Agent) => return agent::run(&home),
        Some(Action::Passkey) => {
            if let Some(chosen) = ask::run(false)? {
                println!("{chosen}");
            }
            return Ok(());
        }
        Some(Action::Backup { folder }) => {
            if conf.server != Server::Local {
                return Err(format!("your vault is on {}", conf.place()));
            }
            println!("{}", local::backup(&home, &folder)?.display());
            return Ok(());
        }
        Some(Action::Enable) => {
            if !conf.ready() {
                return open_setup();
            }
            if conf.server == Server::Local {
                local::start(&home)?;
            }
            Ok(())
        }
        Some(Action::Disable) => {
            if conf.server == Server::Local && conf.ready() {
                local::stop()?;
            }
            agent::lock_up(&home)
        }
        Some(Action::Start) => agent::lock().and_then(|()| agent::resume(&home)),
        Some(Action::Lock) => agent::lock_up(&home),
        Some(Action::ScreenLocked) if conf.lock_with_screen => agent::lock_up(&home),
        Some(Action::ScreenLocked) => Ok(()),
    };
    match done {
        Err(Stop::Failed(error)) => Err(error),
        _ => Ok(()),
    }
}

/// Opens the setup in a process of its own, as whatever turns the plugin on waits for this one.
fn open_setup() -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Ok(());
    }
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(program)
        .arg("setup")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
        .map_err(|e| format!("can't open the setup: {e}"))
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tess-vault: {error}");
            ExitCode::FAILURE
        }
    }
}
