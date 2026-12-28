//! `tess-store`, the TessOS App Store: discover, search, install, remove and update packages.
//! See `docs/store/index.md`.

mod auth;
mod view;
mod work;

use g1::cli::Args;
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use g1::uic::tr;
use tess_ui::Appearance;

use view::{AppStore, CONTENT_MIN, Page, SIDEBAR_WIDTH};

/// Discover, search, install, remove and update applications and packages.
#[derive(Args)]
struct Cli {
    /// Show realistic sample data and change nothing on this computer.
    simulate: bool,
    /// Like --simulate, and every action fails.
    simulate_failure: bool,
    /// The page to open: discover, plugins, search, installed or updates.
    page: Option<Page>,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    tess_ui::i18n::init();
    let simulate = cli.simulate || cli.simulate_failure;
    let look = if simulate {
        Appearance::default()
    } else {
        Appearance::load()
    };
    let mut app = AppStore::new(simulate, look, cli.page.unwrap_or(Page::Discover));
    if cli.simulate_failure {
        app.simulate_failure();
    }
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("App Store"),
            size: (1140, 740),
            min_size: Some(((SIDEBAR_WIDTH + CONTENT_MIN) as u32, 520)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-store".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut app, options).map_err(|e| e.to_string())
}
