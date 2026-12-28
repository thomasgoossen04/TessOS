//! Requests to the running Hyprland over its `.socket.sock`, and the blocks of `desktop.lua` that
//! keep what the pages change.

use g1::uic::tr;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tess_bar::Block;

fn socket() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(signature)
            .join(".socket.sock"),
    )
}

/// Sends `command` (`j/monitors all`, `eval <lua>`, `reload`) and returns Hyprland's reply.
pub(crate) fn request(command: &str) -> Result<String, String> {
    let path = socket().ok_or("Hyprland is not running")?;
    let mut stream =
        UnixStream::connect(&path).map_err(|e| tr!("can't reach Hyprland: {e}", e = e))?;
    let timeout = Some(Duration::from_secs(3));
    stream
        .set_read_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .write_all(command.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream
        .read_to_string(&mut reply)
        .map_err(|e| e.to_string())?;
    Ok(reply)
}

/// Runs Lua in the running session. A reply that reports an error is one.
pub(crate) fn eval(lua: &str) -> Result<(), String> {
    let reply = request(&format!("eval {lua}"))?;
    let lower = reply.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("failed") {
        return Err(format!("Hyprland: {}", reply.trim()));
    }
    Ok(())
}

/// Held while `desktop.lua` is changed: pages save from threads of their own.
pub(crate) fn writing() -> MutexGuard<'static, ()> {
    static WRITING: Mutex<()> = Mutex::new(());
    WRITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Puts `lua` into its block of the owner's `desktop.lua` and keeps the rest of the file.
pub(crate) fn save_block(home: &Path, block: Block, lua: &str) -> Result<(), String> {
    let _writing = writing();
    let path = home.join(".config/tessos/desktop.lua");
    let text = desktop_lua(home)?;
    g1::fs::write_atomic(&path, block.set(&text, lua).as_bytes())
        .map_err(|e| tr!("can't write {path}: {e}", path = path.display(), e = e))
}

/// The owner's `desktop.lua`, empty when there is none.
pub(crate) fn desktop_lua(home: &Path) -> Result<String, String> {
    let path = home.join(".config/tessos/desktop.lua");
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(tr!("can't read {path}: {e}", path = path.display(), e = e)),
    }
}
