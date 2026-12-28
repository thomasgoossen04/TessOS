//! `tess-settings`, the system settings app: a window with a page for each part of the system.
//! The bar's quick settings and the start menu open it. See `docs/settings/index.md`.

mod about;
mod accounts;
mod admin;
mod ai;
mod appearance;
mod arrange;
mod bar;
mod bluetooth;
mod channel;
mod compositor;
mod datetime;
mod default_apps;
mod displays;
mod fan_chart;
mod fan_page;
mod graphics;
mod hardware;
mod headset;
mod hypr;
mod input;
mod json;
mod keep;
mod keybinds;
mod memory;
mod models;
mod music;
mod network;
mod oled;
mod people;
mod plugins;
mod power;
mod snapshots;
mod sound;
mod startup;
mod syncthing;
mod tailscale;
mod updates;
mod view;
mod vpn;
mod wallpaper;
mod widgets;
mod words;
mod work;

use g1::cli::Args;
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use tess_ui::Appearance;

use view::{Page, Settings};
use work::Work;

/// Change the appearance, displays, sound and the rest of TessOS.
#[derive(Args)]
struct Cli {
    /// Show the app with sample data and change nothing on this computer.
    simulate: bool,
    /// The page to open: accounts, appearance, wallpaper, bar, displays, graphics, sound, network, bluetooth, input,
    /// power, fans, memory, keybinds, default-apps, widgets, updates, ai or about.
    page: Option<Page>,
    /// Ask whether to stay with Tess Compositor. `tess-compositor` starts this.
    keep_compositor: bool,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    tess_ui::i18n::init();
    let (home, look) = if cli.simulate {
        (None, Appearance::default())
    } else {
        if !std::path::Path::new(tess_ui::THEME_FILE).is_file() {
            return Err("Use --simulate outside an installed TessOS system.".into());
        }
        let home = std::env::var_os("HOME").ok_or("HOME is unset")?;
        (Some(home.into()), Appearance::load())
    };
    if cli.keep_compositor {
        return keep::run(home.ok_or("--simulate has nothing to keep")?, look);
    }
    let work = Work {
        home,
        waker: Default::default(),
    };
    let mut settings = Settings::new(work, look, cli.page.unwrap_or(Page::Appearance));
    let options = AppOptions {
        window: WindowOptions {
            title: "Settings".into(),
            size: (1000, 700),
            min_size: Some(((view::SIDEBAR + view::CONTENT_MIN) as u32, 480)),
            // Always, since the theme can change to Glass while the window is open.
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-settings".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut settings, options).map_err(|e| e.to_string())
}
