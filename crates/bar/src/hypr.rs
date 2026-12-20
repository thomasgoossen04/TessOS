//! Hyprland IPC client for workspaces, open windows and layout mode toggling.

use g1::llm::DeJson;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LayoutMode {
    #[default]
    Floating,
    Tiled,
    Scrolling,
}

impl LayoutMode {
    pub(crate) fn label(self) -> &'static str {
        match self {
            LayoutMode::Floating => "Float",
            LayoutMode::Tiled => "Tile",
            LayoutMode::Scrolling => "Scroll",
        }
    }

    pub(crate) fn next(self) -> LayoutMode {
        match self {
            LayoutMode::Floating => LayoutMode::Tiled,
            LayoutMode::Tiled => LayoutMode::Scrolling,
            LayoutMode::Scrolling => LayoutMode::Floating,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Workspace {
    pub(crate) id: i32,
    pub(crate) name: String,
    pub(crate) monitor: String,
    pub(crate) windows: i32,
    pub(crate) active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowItem {
    pub(crate) address: String,
    pub(crate) title: String,
    pub(crate) class: String,
    pub(crate) workspace_id: i32,
    pub(crate) monitor: String,
    pub(crate) floating: bool,
    pub(crate) focused: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HyprState {
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) windows: Vec<WindowItem>,
    pub(crate) active_workspace: i32,
    pub(crate) layout: LayoutMode,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawWorkspace {
    id: i32,
    #[nserde(default)]
    name: String,
    #[nserde(default)]
    monitor: String,
    #[nserde(default)]
    windows: i32,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawMonitor {
    #[nserde(default)]
    id: i32,
    #[nserde(default)]
    name: String,
    #[nserde(default)]
    focused: bool,
    #[nserde(default, rename = "activeWorkspace")]
    active_workspace: RawWorkspaceRef,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawWorkspaceRef {
    #[nserde(default)]
    id: i32,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawClient {
    #[nserde(default)]
    address: String,
    #[nserde(default)]
    title: String,
    #[nserde(default)]
    class: String,
    #[nserde(default)]
    workspace: RawWorkspaceRef,
    #[nserde(default)]
    monitor: i32,
    #[nserde(default)]
    floating: bool,
    #[nserde(default)]
    mapped: bool,
    #[nserde(default)]
    hidden: bool,
    #[nserde(default, rename = "focusHistoryID")]
    focus_history_id: i32,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawOption {
    #[nserde(default)]
    str: String,
}

fn socket_path(name: &str) -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(PathBuf::from(runtime).join("hypr").join(sig).join(name))
}

/// Sends one command over Hyprland's `.socket.sock` and returns the raw reply.
pub(crate) fn request(command: &str) -> Result<String, String> {
    let path = socket_path(".socket.sock").ok_or("Hyprland socket is not available")?;
    let mut stream = UnixStream::connect(&path).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream
        .write_all(command.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream
        .read_to_string(&mut reply)
        .map_err(|e| e.to_string())?;
    Ok(reply)
}

/// Parses Hyprland's JSON replies into a snapshot for `monitor_filter`.
fn parse_state(
    workspaces_json: &str,
    monitors_json: &str,
    clients_json: &str,
    layout_json: &str,
    monitor_filter: Option<&str>,
    floating_override: Option<bool>,
) -> HyprState {
    let monitors: Vec<RawMonitor> = DeJson::deserialize_json(monitors_json).unwrap_or_default();
    let active_ws = monitor_filter
        .and_then(|name| monitors.iter().find(|m| m.name == name))
        .or_else(|| monitors.iter().find(|m| m.focused))
        .map_or(1, |m| m.active_workspace.id);

    let raw_workspaces: Vec<RawWorkspace> =
        DeJson::deserialize_json(workspaces_json).unwrap_or_default();
    let mut workspaces: Vec<Workspace> = raw_workspaces
        .into_iter()
        .filter(|w| w.id > 0)
        .map(|w| Workspace {
            active: w.id == active_ws,
            id: w.id,
            name: if w.name.is_empty() {
                w.id.to_string()
            } else {
                w.name
            },
            monitor: w.monitor,
            windows: w.windows,
        })
        .collect();
    workspaces.sort_by_key(|w| w.id);

    let clients: Vec<RawClient> = DeJson::deserialize_json(clients_json).unwrap_or_default();
    let windows: Vec<WindowItem> = clients
        .into_iter()
        .filter(|c| c.mapped && !c.hidden && c.workspace.id > 0)
        .map(|c| {
            let monitor = monitors
                .iter()
                .find(|m| m.id == c.monitor)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            WindowItem {
                address: c.address,
                title: c.title,
                class: c.class,
                workspace_id: c.workspace.id,
                monitor,
                floating: c.floating,
                focused: c.focus_history_id == 0,
            }
        })
        .collect();

    let raw_layout = RawOption::deserialize_json(layout_json)
        .map(|o| o.str)
        .unwrap_or_default();
    let layout = if raw_layout == "scrolling" {
        LayoutMode::Scrolling
    } else if floating_override
        .unwrap_or_else(|| !windows.is_empty() && windows.iter().all(|w| w.floating))
    {
        LayoutMode::Floating
    } else {
        LayoutMode::Tiled
    };

    HyprState {
        workspaces,
        windows,
        active_workspace: active_ws,
        layout,
    }
}

/// Queries current Hyprland state over IPC.
pub(crate) fn snapshot(
    monitor_filter: Option<&str>,
    floating_override: Option<bool>,
) -> Option<HyprState> {
    let workspaces = request("j/workspaces").ok()?;
    let monitors = request("j/monitors").ok()?;
    let clients = request("j/clients").ok()?;
    let layout = request("j/getoption general:layout").unwrap_or_default();
    Some(parse_state(
        &workspaces,
        &monitors,
        &clients,
        &layout,
        monitor_filter,
        floating_override,
    ))
}

/// Listens to Hyprland's event stream (`.socket2.sock`) and invokes `on_event` whenever state
/// changes. Returns when the socket closes or is unavailable.
pub(crate) fn watch_events(mut on_event: impl FnMut()) {
    let Some(path) = socket_path(".socket2.sock") else {
        return;
    };
    let Ok(stream) = UnixStream::connect(path) else {
        return;
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(event) = line else {
            break;
        };
        let relevant = event.starts_with("workspace")
            || event.starts_with("focusedmon")
            || event.starts_with("activewindow")
            || event.starts_with("openwindow")
            || event.starts_with("closewindow")
            || event.starts_with("movewindow")
            || event.starts_with("changefloatingmode")
            || event.starts_with("windowtitle")
            || event.starts_with("createworkspace")
            || event.starts_with("destroyworkspace");
        if relevant {
            on_event();
        }
    }
}

pub(crate) fn switch_workspace(id: i32) {
    let _ = request(&format!("dispatch workspace {id}"));
}

pub(crate) fn focus_window(address: &str) {
    let _ = request(&format!("dispatch focuswindow address:{address}"));
}

pub(crate) fn close_window(address: &str) {
    let _ = request(&format!("dispatch closewindow address:{address}"));
}

/// Applies `mode` to the running Hyprland session.
pub(crate) fn apply_layout(mode: LayoutMode) {
    match mode {
        LayoutMode::Floating => {
            let _ = request("keyword general:layout dwindle");
            let _ = request("dispatch workspaceopt allfloat");
        }
        LayoutMode::Tiled => {
            let _ = request("keyword general:layout dwindle");
            let _ = request("dispatch workspaceopt allfloat");
        }
        LayoutMode::Scrolling => {
            let _ = request("keyword general:layout scrolling");
        }
    }
}

/// Sample state for `--simulate` mode when Hyprland is not running.
pub(crate) fn simulated_state() -> HyprState {
    HyprState {
        workspaces: vec![
            Workspace {
                id: 1,
                name: "1".into(),
                monitor: "sim-1".into(),
                windows: 2,
                active: true,
            },
            Workspace {
                id: 2,
                name: "2".into(),
                monitor: "sim-1".into(),
                windows: 1,
                active: false,
            },
            Workspace {
                id: 3,
                name: "3".into(),
                monitor: "sim-1".into(),
                windows: 0,
                active: false,
            },
        ],
        windows: vec![
            WindowItem {
                address: "0x1".into(),
                title: "Ghostty — tessos".into(),
                class: "com.mitchellh.ghostty".into(),
                workspace_id: 1,
                monitor: "sim-1".into(),
                floating: true,
                focused: true,
            },
            WindowItem {
                address: "0x2".into(),
                title: "Firefox".into(),
                class: "firefox".into(),
                workspace_id: 1,
                monitor: "sim-1".into(),
                floating: true,
                focused: false,
            },
        ],
        active_workspace: 1,
        layout: LayoutMode::Floating,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hyprland_json_snapshot() {
        let workspaces = r#"[{"id":2,"name":"2","monitor":"DP-1","windows":1},{"id":1,"name":"1","monitor":"DP-1","windows":2},{"id":-99,"name":"special","monitor":"DP-1","windows":1}]"#;
        let monitors = r#"[{"id":0,"name":"DP-1","focused":true,"activeWorkspace":{"id":1}}]"#;
        let clients = r#"[{"address":"0xabc","title":"Terminal","class":"ghostty","workspace":{"id":1},"monitor":0,"floating":false,"mapped":true,"hidden":false,"focusHistoryID":0}]"#;
        let layout = r#"{"str":"scrolling"}"#;

        let state = parse_state(workspaces, monitors, clients, layout, Some("DP-1"), None);
        assert_eq!(state.workspaces.len(), 2);
        assert_eq!(state.workspaces[0].id, 1);
        assert!(state.workspaces[0].active);
        assert_eq!(state.windows.len(), 1);
        assert_eq!(state.windows[0].title, "Terminal");
        assert!(state.windows[0].focused);
        assert_eq!(state.layout, LayoutMode::Scrolling);
    }

    #[test]
    fn layout_cycles_through_all_three_modes() {
        assert_eq!(LayoutMode::Floating.next(), LayoutMode::Tiled);
        assert_eq!(LayoutMode::Tiled.next(), LayoutMode::Scrolling);
        assert_eq!(LayoutMode::Scrolling.next(), LayoutMode::Floating);
    }
}
