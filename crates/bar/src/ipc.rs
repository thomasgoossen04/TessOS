//! Local IPC for `tess-bar refresh [module]` so external scripts can push immediate updates.

use g1::ipc::{Conn, Listener};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

const PREFIX: &str = "tess-bar-";

fn runtime_dir() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "XDG_RUNTIME_DIR is not set".into())
}

fn instance_socket(section: &str, monitor: Option<&str>) -> Result<PathBuf, String> {
    let dir = runtime_dir()?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let mon = monitor.unwrap_or("any");
    let pid = std::process::id();
    Ok(dir.join(format!("{PREFIX}{display}-{section}-{mon}-{pid}.sock")))
}

/// Starts a background listener that forwards refresh targets (`""` = all, or module name).
/// Returns the socket path so the caller can remove it on exit.
pub(crate) fn listen(
    section: &str,
    monitor: Option<&str>,
    send: Sender<String>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Option<PathBuf> {
    let path = instance_socket(section, monitor).ok()?;
    let _ = std::fs::remove_file(&path);
    let listener = Listener::bind(&path).ok()?;
    let wake = std::sync::Arc::new(wake);
    std::thread::spawn(move || {
        while let Ok(conn) = listener.accept() {
            let send = send.clone();
            let wake = wake.clone();
            std::thread::spawn(move || {
                while let Some(call) = conn.next_call() {
                    if let Ok(Some(target)) = call.recv::<String>() {
                        let _ = send.send(target);
                        wake();
                        let _ = call.reply(&String::new());
                    }
                }
            });
        }
    });
    Some(path)
}

/// Sends a refresh request (`""` for all modules, or a specific module name) to every running
/// `tess-bar` instance in `$XDG_RUNTIME_DIR`.
pub(crate) fn broadcast_refresh(target: &str) -> Result<usize, String> {
    let dir = runtime_dir()?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let prefix = format!("{PREFIX}{display}-");
    let mut reached = 0;
    let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || !name.ends_with(".sock") {
            continue;
        }
        let path: PathBuf = Path::new(&dir).join(name);
        if let Ok(conn) = Conn::connect(&path) {
            if conn.request::<String, String>(&target.to_owned()).is_ok() {
                reached += 1;
            }
        } else {
            // Stale socket from a crashed instance.
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(reached)
}
