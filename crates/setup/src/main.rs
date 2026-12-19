//! First-login setup for the owner's TessOS desktop.

mod bash;
mod chat;
mod choices;
mod model;
mod reopen;
mod system;
mod view;

use choices::Choices;
use g1::cli::Args;
use g1::ui::{AppOptions, WindowOptions};
use std::os::unix::fs::MetadataExt;
use system::Home;
use tess_ui::Appearance;

/// Personalize the desktop and choose apps.
#[derive(Args)]
struct Cli {
    /// Preview setup with sample conversations and no persistent changes.
    simulate: bool,
    /// Resume unfinished setup at login or restore the wallpaper.
    startup: bool,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    // Before the theme is applied, which renders with the GPU.
    tess_ui::avoid_broken_vulkan()?;
    let (home, choices) = if cli.simulate {
        (None, Choices::new(Appearance::default()))
    } else {
        if !std::path::Path::new(tess_ui::THEME_FILE).is_file() {
            return Err("Use --simulate outside an installed TessOS system.".into());
        }
        if std::fs::metadata("/proc/self")
            .map_err(|e| e.to_string())?
            .uid()
            == 0
        {
            return Err("Start setup as the desktop owner.".into());
        }
        let home = Home(std::env::var_os("HOME").ok_or("HOME is unset")?.into());
        if cli.startup {
            // Every login, so GTK, Qt and the terminal match the theme before setup is done. A
            // theming failure must not keep the owner out of setup.
            if let Err(error) = Appearance::load().apply_desktop(&home.0) {
                #[allow(clippy::print_stderr)]
                {
                    eprintln!("tess-setup: desktop theme: {error}");
                }
            }
        }
        if cli.startup {
            if let Some(done) = home.load("completed.json")? {
                return home.wallpaper(&done);
            }
            let program = std::env::current_exe().map_err(|e| e.to_string())?;
            return reopen::until_done(&mut std::process::Command::new(program), || {
                Ok(home.load("completed.json")?.is_some())
            });
        }
        let choices = home
            .load("setup.json")?
            .unwrap_or_else(|| Choices::new(Appearance::load()));
        (Some(home), choices)
    };
    let model = match &home {
        Some(home) => model::Download::follow(&home.0),
        None => Some(model::Download::simulated()),
    };
    let mut wizard = view::Wizard::new(home, choices).with_model(model);
    let options = AppOptions {
        window: WindowOptions {
            title: "Make TessOS yours".into(),
            size: (1120, 780),
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut wizard, options).map_err(|e| e.to_string())
}
