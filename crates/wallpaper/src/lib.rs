//! What the wallpaper service and the apps that change the wallpaper share: the config, the live
//! scenes, the catalog of videos and the wallpapers of Wallpaper Engine. See `docs/wallpaper/index.md`.

pub mod catalog;
pub mod config;
pub mod engine;
pub mod scenes;

use std::process::{Command, Stdio};

pub use config::{Config, Source};

/// Starts the service unless it runs. A second one ends at once by itself.
pub fn start() -> Result<(), String> {
    let mut child = Command::new("tess-wallpaper")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't start tess-wallpaper: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
