//! `tess-vm`, virtual machines in a few clicks. See `docs/vm/index.md`.

mod view;
mod virt;

use g1::cli::Args;
use g1::ui::{AppOptions, WindowOptions};
use tess_ui::Appearance;

/// Create and run virtual machines.
#[derive(Args)]
struct Cli {
    /// Show sample machines and change nothing on this computer.
    simulate: bool,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    tess_ui::avoid_broken_vulkan()?;
    let (home, look) = if cli.simulate {
        (None, Appearance::default())
    } else {
        let home = std::env::var_os("HOME").ok_or("HOME is unset")?;
        (Some(home.into()), Appearance::load())
    };
    let options = AppOptions {
        window: WindowOptions {
            title: "Virtual machines".into(),
            size: (860, 680),
            min_size: Some((640, 480)),
            transparent: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut view::Machines::new(home, look), options).map_err(|e| e.to_string())
}
