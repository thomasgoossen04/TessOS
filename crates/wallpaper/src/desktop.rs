//! What Hyprland and the computer say about whether anyone can see a wallpaper move.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use g1::llm::DeJson;

/// How much of a monitor one window covers when the wallpaper counts as hidden. Gaps and the bar
/// around a tiled window leave this much.
const COVERED: f64 = 0.88;

#[derive(Debug, Clone, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Workspace {
    id: i64,
}

#[derive(Debug, Clone, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Monitor {
    id: i64,
    name: String,
    width: f64,
    height: f64,
    scale: f64,
    #[nserde(rename = "activeWorkspace")]
    workspace: Workspace,
    #[nserde(rename = "dpmsStatus")]
    #[nserde(default = "true")]
    on: bool,
}

#[derive(Debug, Clone, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Window {
    #[nserde(default = "true")]
    mapped: bool,
    #[nserde(default)]
    hidden: bool,
    size: Vec<f64>,
    workspace: Workspace,
    monitor: i64,
    #[nserde(default)]
    pinned: bool,
    #[nserde(default)]
    fullscreen: i64,
}

fn socket() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let folder = PathBuf::from(runtime).join("hypr").join(signature);
    Some(folder.join(".socket.sock"))
}

fn request(command: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket()?).ok()?;
    let timeout = Some(Duration::from_secs(2));
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    stream.write_all(command.as_bytes()).ok()?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).ok()?;
    Some(String::from_utf8_lossy(&reply).into_owned())
}

/// The monitors whose wallpaper can't be seen: behind a window that fills them, or turned off.
fn hidden(monitors: &str, windows: &str) -> Option<Vec<String>> {
    let monitors = Vec::<Monitor>::deserialize_json(monitors).ok()?;
    let windows = Vec::<Window>::deserialize_json(windows).ok()?;
    let behind = |monitor: &Monitor| {
        let area = monitor.width * monitor.height / (monitor.scale * monitor.scale).max(0.01);
        windows.iter().any(|w| {
            let shown = w.mapped && !w.hidden && w.monitor == monitor.id;
            let here = w.pinned || w.workspace.id == monitor.workspace.id;
            let size: f64 = w.size.iter().product();
            shown && here && (w.fullscreen != 0 || size >= area * COVERED)
        })
    };
    Some(
        monitors
            .iter()
            .filter(|m| !m.on || behind(m))
            .map(|m| m.name.clone())
            .collect(),
    )
}

/// The monitors on which nobody can see the wallpaper. Under another compositor none are known.
pub(crate) fn covered() -> Vec<String> {
    let ask = || hidden(&request("j/monitors")?, &request("j/clients")?);
    ask().unwrap_or_default()
}

/// Whether the session is locked, as far as Hyprland says.
pub(crate) fn locked() -> bool {
    request("j/locked").is_some_and(|reply| reply.contains("true"))
}

/// Whether a battery of the computer itself is being emptied.
pub(crate) fn on_battery() -> bool {
    drained(Path::new("/sys/class/power_supply"))
}

fn drained(folder: &Path) -> bool {
    let supplies = std::fs::read_dir(folder).into_iter().flatten().flatten();
    supplies.map(|s| s.path()).any(|supply| {
        let read = |name: &str| std::fs::read_to_string(supply.join(name)).unwrap_or_default();
        // A mouse or headset has the scope "Device".
        read("type").trim() == "Battery"
            && read("scope").trim() != "Device"
            && read("status").trim() == "Discharging"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: &str = r#"[
        {"id":0,"name":"DP-1","width":3840,"height":2160,"refreshRate":60.0,"scale":2.00,
         "transform":0,"activeWorkspace":{"id":1,"name":"1"},"dpmsStatus":true},
        {"id":1,"name":"DP-2","width":1920,"height":1080,"scale":1.00,"transform":0,
         "activeWorkspace":{"id":2,"name":"2"},"dpmsStatus":true}]"#;

    fn window(size: &str, workspace: i64, monitor: i64, fullscreen: i64) -> String {
        format!(
            r#"[{{"address":"0x1","mapped":true,"hidden":false,"at":[0,0],"size":{size},
            "workspace":{{"id":{workspace},"name":"x"}},"floating":false,"monitor":{monitor},
            "pinned":false,"fullscreen":{fullscreen},"title":"a \"b\""}}]"#
        )
    }

    #[test]
    fn a_window_that_fills_its_monitor_hides_the_wallpaper() {
        let on = |windows: &str| hidden(MONITORS, windows).expect("replies");
        assert!(on("[]").is_empty());
        // Sizes are in logical pixels, 1920 by 1080 on both.
        assert_eq!(on(&window("[1896,1020]", 1, 0, 0)), ["DP-1"]);
        assert!(on(&window("[940,1020]", 1, 0, 0)).is_empty());
        assert_eq!(on(&window("[800,600]", 2, 1, 2)), ["DP-2"]);
        // On a workspace that isn't shown.
        assert!(on(&window("[1920,1080]", 5, 1, 2)).is_empty());
        assert_eq!(hidden("unknown request", "[]"), None);
    }

    #[test]
    fn a_monitor_that_is_off_shows_nothing() {
        let off = MONITORS.replacen("\"dpmsStatus\":true", "\"dpmsStatus\":false", 1);
        assert_eq!(hidden(&off, "[]").expect("replies"), ["DP-1"]);
    }

    #[test]
    fn only_the_computers_own_battery_counts() {
        let root = std::env::temp_dir().join(format!("tess-wall-power-{}", std::process::id()));
        let supply = |name: &str, scope: &str, status: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).expect("a folder");
            for (file, text) in [("type", "Battery"), ("scope", scope), ("status", status)] {
                std::fs::write(dir.join(file), format!("{text}\n")).expect("a file");
            }
        };
        supply("mouse", "Device", "Discharging");
        supply("BAT0", "System", "Charging");
        assert!(!drained(&root));
        supply("BAT0", "System", "Discharging");
        assert!(drained(&root));
        std::fs::remove_dir_all(&root).expect("clean");
    }
}
