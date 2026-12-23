//! `tess-disks`, the disk manager: the drives of the computer, their partitions, what is on them and
//! what takes up the space. See `docs/disks/index.md`.

mod model;
mod ops;
mod sample;
mod usage;
mod view;
mod work;

use g1::cli::Args;
use g1::ui::{AppOptions, WindowOptions};
use tess_ui::Appearance;

use view::{CONTENT_MIN, Disks, SIDEBAR};

/// Manage drives and partitions, and see what takes up the space.
#[derive(Args)]
struct Cli {
    /// Show sample drives and change nothing.
    simulate: bool,
    /// Show what takes up the space.
    usage: bool,
    /// The drive to open, such as /dev/sda.
    #[arg(positional)]
    drive: Option<String>,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let look = if cli.simulate {
        Appearance::default()
    } else {
        Appearance::load()
    };
    let mut app = Disks::new(cli.simulate, look, cli.usage, cli.drive);
    tess_ui::avoid_broken_vulkan()?;
    let options = AppOptions {
        window: WindowOptions {
            title: "Disk Manager".into(),
            size: (1080, 760),
            min_size: Some(((SIDEBAR + CONTENT_MIN) as u32, 520)),
            transparent: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut app, options).map_err(|e| e.to_string())
}
