//! `tess-appimage`, which opens AppImage files. See `docs/appimage/index.md`.

mod bundle;
mod library;
mod run;
mod view;

use std::path::PathBuf;

use g1::cli::Args;
use g1::ui::{AppOptions, WindowOptions};
use tess_ui::Appearance;

use library::Library;
use view::AppImages;

/// Run AppImage files and add them to your apps.
#[derive(Args)]
struct Cli {
    /// Show samples and change nothing on this computer.
    simulate: bool,
    /// The AppImage to open. Without one, the window lists the added apps.
    #[arg(positional)]
    file: Option<PathBuf>,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let mut window = if cli.simulate {
        AppImages::new(None, Appearance::default(), cli.file)
    } else {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is unset")?);
        let library = Library::new(&home);
        // The file itself, so that a link to it is the same app.
        let file = cli
            .file
            .map(|file| {
                std::fs::canonicalize(&file).map_err(|e| format!("{}: {e}", file.display()))
            })
            .transpose()?;
        let mut error = String::new();
        if let Some(file) = &file
            && library.starts(file)
        {
            match run::start(file, &library) {
                Ok(()) => return Ok(()),
                Err(why) => error = why,
            }
        }
        let mut window = AppImages::new(Some(library), Appearance::load(), file);
        window.error = error;
        window
    };
    tess_ui::avoid_broken_vulkan()?;
    let options = AppOptions {
        window: WindowOptions {
            title: "Open AppImage".into(),
            size: (600, 560),
            min_size: Some((460, 420)),
            transparent: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut window, options).map_err(|e| e.to_string())
}
