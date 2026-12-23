//! `tess-snip`, the snipping tool (`Super+S`). It captures every monitor, covers each with its own
//! picture so the screen stands still, and copies or saves what the owner picks from it, with what
//! they drew on it. See `docs/snip/index.md`.

#![allow(clippy::print_stderr)]

mod capture;
mod marks;
mod output;
mod view;

use g1::cli::Args;
use g1::gpu::{Anchor, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ui::{AppOptions, View};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::channel;
use tess_ui::Appearance;

use capture::Shot;
use view::{Overlay, Shared};

/// Freeze the screen to capture an area, a window or a monitor, and draw on it.
#[derive(Args)]
struct Cli {
    /// Show this picture in an ordinary window instead of the screen, to try the tool out.
    picture: Option<PathBuf>,
}

/// A surface over the whole monitor, bars included.
fn cover(monitor: &str) -> WindowOptions {
    WindowOptions {
        title: "tess-snip".into(),
        size: (0, 0),
        linux: LinuxOptions {
            layer: Some(LayerOptions {
                layer: Layer::Overlay,
                anchor: Anchor {
                    top: true,
                    bottom: true,
                    left: true,
                    right: true,
                },
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::Exclusive,
                namespace: "tess-snip".into(),
                monitor: Some(monitor.into()),
                ..LayerOptions::default()
            }),
            ..LinuxOptions::default()
        },
        ..WindowOptions::default()
    }
}

fn window(shot: &Shot) -> WindowOptions {
    let fit = (1280.0 / shot.image.width() as f32).min(1.0);
    let side = |pixels: u32| ((pixels as f32 * fit) as u32).max(1);
    WindowOptions {
        title: "Snipping tool".into(),
        size: (side(shot.image.width()), side(shot.image.height())),
        ..WindowOptions::default()
    }
}

fn show(view: &mut dyn View, window: WindowOptions) -> Result<(), String> {
    let options = AppOptions {
        window,
        ..AppOptions::default()
    };
    g1::ui::run(view, options).map_err(|e| format!("can't show the screen: {e}"))
}

fn run(cli: &Cli) -> Result<(), String> {
    // Pressing the shortcut again while the screen is frozen changes nothing.
    let lock = g1::fs::FileLock::try_exclusive(output::runtime().join("tess-snip.lock"))
        .map_err(|e| e.to_string())?;
    if lock.is_none() {
        return Ok(());
    }
    // It may start the program again, so it comes before the capture and the threads.
    tess_ui::avoid_broken_vulkan()?;
    let look = Appearance::load();
    let shots = match &cli.picture {
        Some(path) => vec![capture::picture(path)?],
        None => capture::screen(look.titlebar_theme().map_or(0.0, |t| t.style.height))?,
    };

    let (jobs, queue) = channel();
    let shared = Arc::new(Shared::new(jobs));
    let worker = {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || output::work(queue, &shared))
    };
    let shown: Vec<Result<(), String>> = std::thread::scope(|scope| {
        let windows: Vec<_> = shots
            .into_iter()
            .enumerate()
            .map(|(index, shot)| {
                let shared = Arc::clone(&shared);
                let options = if cli.picture.is_some() {
                    window(&shot)
                } else {
                    cover(&shot.monitor)
                };
                scope.spawn(move || {
                    let result = show(
                        &mut Overlay::new(index, shot, look, Arc::clone(&shared)),
                        options,
                    );
                    // The compositor can close one, such as when its monitor is unplugged.
                    if result.is_ok() {
                        shared.close();
                    }
                    result
                })
            })
            .collect();
        windows
            .into_iter()
            .map(|w| w.join().unwrap_or_else(|_| Err("a window crashed".into())))
            .collect()
    });
    shared.finish_jobs();
    // The copy or the file is made after the screen is free again.
    let _ = worker.join();
    if shown.iter().any(Result::is_ok) {
        for error in shown.into_iter().filter_map(Result::err) {
            eprintln!("tess-snip: {error}");
        }
        return Ok(());
    }
    shown.into_iter().collect()
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-snip: {e}");
            // Started by a shortcut, nobody sees its output.
            output::notify("The screen can't be captured", &e);
            ExitCode::FAILURE
        }
    }
}
