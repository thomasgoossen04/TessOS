//! First-login setup for the owner's TessOS desktop.

mod bash;
mod choices;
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
    /// Preview setup with no persistent changes.
    simulate: bool,
    /// Show the wallpaper at login and resume unfinished setup.
    startup: bool,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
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
            tess_wallpaper::start()?;
            if home.load("completed.json")?.is_some() {
                return Ok(());
            }
            if !system::is_admin() {
                // Applying the wizard's choices takes sudo.
                return home.use_defaults();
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
    tess_ui::i18n::init();
    let mut wizard = view::Wizard::new(home, choices);
    let options = AppOptions {
        window: WindowOptions {
            // English: the installer's Hyprland rule finds the window by it.
            title: "Make TessOS yours".into(),
            size: (1120, 780),
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut wizard, options).map_err(|e| e.to_string())
}
