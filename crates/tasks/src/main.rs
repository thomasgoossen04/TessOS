//! `tess-tasks`, the TessOS task manager and system monitor: processes, live performance graphs,
//! systemd services and detailed process inspection. See `docs/tasks/index.md`.

mod chart;
mod format;
mod sample;
mod sys;
mod view;
mod work;

use g1::cli::Args;
use g1::ui::{AppOptions, WindowOptions};
use tess_ui::Appearance;

use view::{CONTENT_MIN, Page, SIDEBAR_WIDTH, TaskManager};

/// Monitor processes, CPU, memory, disks, network, GPU and services.
#[derive(Args)]
struct Cli {
    /// Show realistic sample data and change nothing on this computer.
    simulate: bool,
    /// The page to open: processes, performance, services or details.
    page: Option<Page>,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    tess_ui::avoid_broken_vulkan()?;
    let look = if cli.simulate {
        Appearance::default()
    } else {
        Appearance::load()
    };
    let mut app = TaskManager::new(cli.simulate, look, cli.page.unwrap_or(Page::Processes));
    let options = AppOptions {
        window: WindowOptions {
            title: "Task Manager".into(),
            size: (1140, 740),
            min_size: Some(((SIDEBAR_WIDTH + CONTENT_MIN) as u32, 520)),
            transparent: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut app, options).map_err(|e| e.to_string())
}
