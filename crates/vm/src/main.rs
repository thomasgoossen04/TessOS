//! `tess-vm`, virtual machines in a few clicks. See `docs/vm/index.md`.

#![allow(clippy::print_stderr)]

mod cards;
mod view;
mod virt;
mod windows;

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::ExitCode;

use g1::cli::{Args, Commands};
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use g1::uic::tr;
use tess_ui::Appearance;

/// Create and run virtual machines.
#[derive(Args)]
struct Cli {
    /// Show sample machines and change nothing on this computer.
    simulate: bool,
    #[command]
    command: Option<Action>,
}

#[derive(Commands)]
enum Action {
    /// Run a program with the graphics card that is set aside for machines.
    WithCard {
        #[arg(positional)]
        program: Vec<String>,
    },
    /// Let the desktop use the card again. Turning the plugin off does this.
    GiveBack,
}

fn run(cli: Cli) -> Result<(), String> {
    let home = || -> Result<PathBuf, String> {
        Ok(std::env::var_os("HOME").ok_or("HOME is unset")?.into())
    };
    match cli.command {
        Some(Action::WithCard { program }) => {
            let error = cards::with_card(&program)?.exec();
            return Err(format!("can't run {}: {error}", program[0]));
        }
        Some(Action::GiveBack) => return cards::give_back(&home()?),
        None => {}
    }
    let (home, look) = if cli.simulate {
        (None, Appearance::default())
    } else {
        (Some(home()?), Appearance::load())
    };
    tess_ui::i18n::init();
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("Virtual machines"),
            size: (860, 680),
            min_size: Some((640, 480)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-vm".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut view::Machines::new(home, look), options).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tess-vm: {error}");
            ExitCode::FAILURE
        }
    }
}
