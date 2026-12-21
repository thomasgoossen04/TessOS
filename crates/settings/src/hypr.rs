//! Requests to the running Hyprland over its `.socket.sock`.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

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
        UnixStream::connect(&path).map_err(|e| format!("can't reach Hyprland: {e}"))?;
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
