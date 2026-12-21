//! Hyprland IPC client for workspaces, open windows and layout mode toggling.

use g1::llm::DeJson;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tess_bar::Layout;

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
    pub(crate) minimized: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HyprState {
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) windows: Vec<WindowItem>,
    pub(crate) active_workspace: i32,
    pub(crate) layout: Layout,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawWorkspace {
    #[nserde(default)]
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
    address: String,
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
    desktop: Option<Layout>,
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
        .filter(|c| c.mapped && !c.hidden)
        .filter_map(|c| {
            let origin = tess_shell::windows::minimized_from(&c.workspace.address);
            let workspace_id = origin.unwrap_or(c.workspace.id);
            if workspace_id <= 0 {
                return None;
            }
            let monitor = monitors
                .iter()
                .find(|m| m.id == c.monitor)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            Some(WindowItem {
                address: c.address,
                title: c.title,
                class: c.class,
                workspace_id,
                monitor,
                floating: c.floating,
                focused: origin.is_none() && c.focus_history_id == 0,
                minimized: origin.is_some(),
            })
        })
        .collect();

    let raw_layout = RawOption::deserialize_json(layout_json)
        .map(|o| o.str)
        .unwrap_or_default();
    let layout = if raw_layout == "scrolling" {
        Layout::Scrolling
    } else {
        match desktop {
            Some(Layout::Floating) => Layout::Floating,
            Some(_) => Layout::Tiled,
            None if !windows.is_empty() && windows.iter().all(|w| w.floating) => Layout::Floating,
            None => Layout::Tiled,
        }
    };

    HyprState {
        workspaces,
        windows,
        active_workspace: active_ws,
        layout,
    }
}

/// Queries current Hyprland state over IPC.
pub(crate) fn snapshot(monitor_filter: Option<&str>) -> Option<HyprState> {
    let workspaces = request("j/workspaces").ok()?;
    let monitors = request("j/monitors").ok()?;
    let clients = request("j/clients").ok()?;
    let layout = request("j/getoption general:layout").unwrap_or_default();
    let desktop = desktop_lua()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| tess_bar::desktop_layout(&text));
    Some(parse_state(
        &workspaces,
        &monitors,
        &clients,
        &layout,
        monitor_filter,
        desktop,
    ))
}

fn desktop_lua() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/tessos/desktop.lua"))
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

/// Runs a Lua dispatcher (`hl.dsp...`) the way `hyprctl dispatch` does with a Lua config.
fn dispatch(lua: &str) {
    let _ = request(&format!("dispatch {lua}"));
}

pub(crate) fn switch_workspace(id: i32) {
    dispatch(&format!("hl.dsp.focus({{ workspace = {id} }})"));
}

/// Moves to the workspace before or after the active one, for the wheel over the workspaces.
pub(crate) fn step_workspace(forward: bool) {
    let target = if forward { "e+1" } else { "e-1" };
    dispatch(&format!("hl.dsp.focus({{ workspace = \"{target}\" }})"));
}

/// A window selector for an address from `j/clients`, which is plain hex.
fn window(address: &str) -> String {
    let hex: String = address
        .trim_start_matches("0x")
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect();
    format!("\"address:0x{hex}\"")
}

pub(crate) fn activate_window(win: &WindowItem, toggle: bool) {
    if let Some(command) = tess_shell::windows::activate_window(&win.address, toggle) {
        std::thread::spawn(move || {
            let _ = request(&command);
        });
    }
}

pub(crate) fn close_window(address: &str) {
    dispatch(&format!(
        "hl.dsp.window.close({{ window = {} }})",
        window(address)
    ));
}

/// The Lua that switches the running session to `layout`: the layout itself, the float rule for
/// new windows, and the windows already open.
fn layout_lua(layout: Layout) -> String {
    let floating = layout == Layout::Floating;
    let action = if floating { "enable" } else { "disable" };
    format!(
        "hl.config({{ general = {{ layout = \"{}\" }} }}) \
         {} \
         for _, w in ipairs(hl.get_windows()) do \
         hl.dispatch(hl.dsp.window.float({{ action = \"{action}\", window = w }})) end",
        layout.hypr_layout(),
        tess_bar::float_rule_lua(floating).trim_end(),
    )
}

/// Switches the running session to `layout` and keeps it in `desktop.lua` for the next login.
/// The title bar plugin is loaded for floating windows only, when the theme has title bars.
pub(crate) fn apply_layout(layout: Layout, titlebars: bool) {
    let _ = request(&format!("eval {}", layout_lua(layout)));
    let plugin = if layout == Layout::Floating && titlebars {
        "load"
    } else {
        "unload"
    };
    let _ = request(&format!("plugin {plugin} {}", tess_bar::TITLEBARS_PLUGIN));
    if let Some(path) = desktop_lua() {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::write(
            &path,
            tess_bar::set_desktop_layout(&text, layout, titlebars),
        );
        if let Some(home) = std::env::var_os("HOME") {
            let _ = tess_ui::follow_titlebars(Path::new(&home));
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
                minimized: false,
                focused: true,
            },
            WindowItem {
                address: "0x2".into(),
                title: "Firefox".into(),
                class: "firefox".into(),
                workspace_id: 1,
                monitor: "sim-1".into(),
                floating: true,
                minimized: false,
                focused: false,
            },
        ],
        active_workspace: 1,
        layout: Layout::Floating,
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
        assert_eq!(state.layout, Layout::Scrolling);
    }

    #[test]
    fn minimized_clients_stay_on_the_taskbar_without_exposing_special_workspaces() {
        let workspaces = r#"[{"id":2},{"address":"special:tess-minimized-2"}]"#;
        let clients = r#"[
            {"address":"0x1","workspace":{"address":"special:tess-minimized-2"},"mapped":true,"focusHistoryID":0},
            {"address":"0x2","workspace":{"address":"special:music"},"mapped":true},
            {"address":"0x3","workspace":{"id":2},"mapped":true}
        ]"#;
        let state = parse_state(workspaces, "[]", clients, "{}", None, None);
        assert_eq!(state.workspaces.len(), 1);
        assert_eq!(state.windows.len(), 2);
        let first = &state.windows[0];
        assert_eq!(first.workspace_id, 2);
        assert!(first.minimized && !first.focused);
        assert!(!state.windows[1].minimized);
    }

    #[test]
    fn layout_follows_desktop_lua_unless_scrolling() {
        let clients = r#"[{"address":"0xabc","title":"T","class":"c","workspace":{"id":1},"monitor":0,"floating":false,"mapped":true,"hidden":false,"focusHistoryID":0}]"#;
        let dwindle = r#"{"str":"dwindle"}"#;
        let state = parse_state("[]", "[]", clients, dwindle, None, Some(Layout::Floating));
        assert_eq!(state.layout, Layout::Floating);
        let state = parse_state("[]", "[]", clients, dwindle, None, None);
        assert_eq!(state.layout, Layout::Tiled);
    }

    #[test]
    fn dispatchers_are_lua() {
        assert_eq!(window("0x55aa"), "\"address:0x55aa\"");
        assert_eq!(window("0x5\"); os.exit()"), "\"address:0x5e\"");
        let lua = layout_lua(Layout::Tiled);
        assert!(lua.contains("layout = \"dwindle\""));
        assert!(lua.contains("enabled = false"));
        assert!(lua.contains("action = \"disable\""));
        assert!(layout_lua(Layout::Floating).contains("action = \"enable\""));
    }
}
