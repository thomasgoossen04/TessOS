//! `tess-firefox`: gives Firefox the desktop theme. The hooks of the plugin run it to write the
//! stylesheets into the owner's profiles, and Firefox runs it for the extension, which it tells the
//! colors. See `docs/firefox/index.md`.

#![allow(clippy::print_stderr)]

mod host;
mod profiles;
mod theme;

use g1::cli::{Args, Commands};
use std::path::PathBuf;
use std::process::ExitCode;
use tess_ui::Appearance;

/// The id of the extension in `files/extension/manifest.json`.
const EXTENSION: &str = "theme@tessos.org";

/// Give Firefox the theme of the desktop.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Write the theme's stylesheets into your Firefox profiles. The plugin runs this when it is
    /// turned on and when the theme changes.
    Theme,
    /// Take the stylesheets out of your Firefox profiles.
    Off,
}

fn run() -> Result<(), String> {
    let home: PathBuf = std::env::var_os("HOME").ok_or("HOME is unset")?.into();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let profiles = profiles::find(&home, &config);
    // Firefox starts a native messaging host with the path of its manifest and the extension's id.
    if std::env::args().nth(2).is_some_and(|id| id == EXTENSION) {
        return host::run(&home, &profiles).map_err(|e| e.to_string());
    }
    match Cli::parse().command {
        Action::Theme => profiles::install(&profiles, Appearance::load()),
        Action::Off => profiles::remove(&profiles),
    }
    .map_err(|e| format!("can't change the Firefox profile: {e}"))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tess-firefox: {error}");
            ExitCode::FAILURE
        }
    }
}
