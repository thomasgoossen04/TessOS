//! `tess-proton`, Windows apps and games with Proton. See `docs/proton/index.md`.

mod apps;
mod dpi;
mod find;
mod icon;
mod run;
mod view;
mod work;

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use g1::cli::Args;
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use g1::uic::tr;
use tess_ui::Appearance;

use apps::Library;
use view::Windows;

/// Open Windows programs and games.
#[derive(Args)]
struct Cli {
    /// Start the app with this id, as its launcher does.
    launch: Option<String>,
    /// Show the app with this id, which didn't start.
    failed: Option<String>,
    /// Why it didn't start.
    why: Option<String>,
    /// Show sample apps and change nothing on this computer.
    simulate: bool,
    /// The .exe or .msi file to open.
    #[arg(positional)]
    file: Option<PathBuf>,
}

/// Becomes the window with the app that didn't start. Opening the window can start the program
/// again with the same options, which must not start the app once more.
fn show_failed(id: &str, error: &str) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let failed = Command::new(program)
        .args(["--failed", id, "--why", error])
        .exec();
    Err(format!("{error} ({failed})"))
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    tess_ui::i18n::init();
    let mut window = if cli.simulate {
        Windows::new(None, Appearance::default())
    } else {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is unset")?);
        let library = Library::new(&home);
        let file = match cli.file {
            Some(file) => {
                Some(std::path::absolute(&file).map_err(|e| format!("{}: {e}", file.display()))?)
            }
            None => None,
        };
        let app = match (&cli.launch, &file) {
            (Some(id), _) => Some(library.find(id).ok_or("This app was removed.")?),
            (None, Some(file)) => work::known(&library, file),
            (None, None) => None,
        };
        if let Some(app) = app {
            return work::play(&library, &app).or_else(|error| show_failed(&app.id, &error));
        }
        let mut window = Windows::new(Some(library), Appearance::load());
        if let Some(id) = cli.failed {
            window.show_failed(id, cli.why.unwrap_or_default());
        } else if let Some(file) = file {
            window.open(file);
        }
        window
    };
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("Windows apps"),
            size: (860, 700),
            min_size: Some((640, 480)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-proton".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut window, options).map_err(|e| e.to_string())
}
