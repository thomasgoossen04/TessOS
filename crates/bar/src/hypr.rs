//! Hyprland IPC client for workspaces, open windows and layout mode toggling.

use crate::presence::{Answer, Area, Question};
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
    #[nserde(default)]
    width: f32,
    #[nserde(default)]
    height: f32,
    #[nserde(default)]
    scale: f32,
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
    #[nserde(default)]
    pid: i32,
    #[nserde(default)]
    xwayland: bool,
    /// Hexadecimal, and higher for a window that opened later.
    #[nserde(default, rename = "stableId")]
    stable_id: String,
}

impl RawClient {
    /// Whether this is a menu of a program that has a real window, such as those Steam opens under
    /// the mouse: X11 programs may show them as windows, which have no title.
    fn is_menu(&self, clients: &[RawClient]) -> bool {
        self.xwayland
            && self.title.is_empty()
            && clients
                .iter()
                .any(|c| c.mapped && c.pid == self.pid && !c.title.is_empty())
    }
}

/// The windows to list, in the order they opened: Hyprland's own order changes when one is raised.
/// While a menu has the focus, the window of its program that was used last counts as focused.
fn listed(mut clients: Vec<RawClient>) -> Vec<RawClient> {
    clients.retain(|c| c.mapped && !c.hidden);
    let menus: Vec<bool> = clients.iter().map(|c| c.is_menu(&clients)).collect();
    let focused_menu = clients
        .iter()
        .zip(&menus)
        .find(|(c, menu)| **menu && c.focus_history_id == 0)
        .map(|(c, _)| c.pid);
    let mut menus = menus.into_iter();
    clients.retain(|_| !menus.next().unwrap_or(false));
    if let Some(pid) = focused_menu
        && let Some(owner) = clients
            .iter_mut()
            .filter(|c| c.pid == pid)
            .min_by_key(|c| c.focus_history_id)
    {
        owner.focus_history_id = 0;
    }
    clients.sort_by_key(|c| u64::from_str_radix(&c.stable_id, 16).unwrap_or(0));
    clients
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

/// The focused monitor's name and logical size.
pub(crate) fn focused_monitor() -> Option<(String, f32, f32)> {
    let monitors = request("j/monitors").ok()?;
    let monitors: Vec<RawMonitor> = DeJson::deserialize_json(&monitors).ok()?;
    let m = monitors.into_iter().find(|m| m.focused)?;
    let scale = if m.scale > 0.0 { m.scale } else { 1.0 };
    Some((m.name, m.width / scale, m.height / scale))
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
    let windows: Vec<WindowItem> = listed(clients)
        .into_iter()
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

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Point {
    x: f64,
    y: f64,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Screen {
    id: i64,
    name: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale: f64,
    #[nserde(default)]
    transform: i32,
    #[nserde(rename = "activeWorkspace")]
    workspace: RawWorkspaceRef,
    #[nserde(default, rename = "specialWorkspace")]
    special: RawWorkspaceRef,
}

impl Screen {
    fn area(&self) -> Area {
        let scale = self.scale.max(0.1);
        let (width, height) = (self.width / scale, self.height / scale);
        // The odd transforms are the ones on their side.
        if self.transform % 2 == 1 {
            [self.x, self.y, height, width]
        } else {
            [self.x, self.y, width, height]
        }
    }
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Placed {
    #[nserde(default)]
    mapped: bool,
    #[nserde(default)]
    hidden: bool,
    at: Vec<f64>,
    size: Vec<f64>,
    workspace: RawWorkspaceRef,
    monitor: i64,
    #[nserde(default)]
    floating: bool,
    #[nserde(default)]
    pinned: bool,
}

/// Whether the mouse, or a window that shows, is where `question` asks on the monitor `name`.
fn answer(
    name: &str,
    question: &Question,
    monitors: &str,
    cursor: Option<&str>,
    clients: Option<&str>,
) -> Option<Answer> {
    let screens = Vec::<Screen>::deserialize_json(monitors).ok()?;
    let screen = screens.iter().find(|s| s.name == name)?;
    let mouse = question.mouse.zip(cursor).is_some_and(|(place, cursor)| {
        let [x, y, width, height] = place.area(screen.area());
        Point::deserialize_json(cursor)
            .is_ok_and(|p| p.x >= x && p.x < x + width && p.y >= y && p.y < y + height)
    });
    let covered = question.windows.zip(clients).is_some_and(|(place, json)| {
        let [x, y, width, height] = place.area(screen.area());
        let windows = Vec::<Placed>::deserialize_json(json).unwrap_or_default();
        windows.iter().any(|w| {
            let (&[left, top], &[wide, high]) = (w.at.as_slice(), w.size.as_slice()) else {
                return false;
            };
            let title = if w.floating { question.title } else { 0.0 };
            let id = w.workspace.id;
            let here = w.pinned
                || id == screen.workspace.id
                || (screen.special.id != 0 && id == screen.special.id);
            w.mapped
                && !w.hidden
                && w.monitor == screen.id
                && here
                && left < x + width
                && left + wide > x
                && top - title < y + height
                && top + high > y
        })
    });
    Some(Answer { mouse, covered })
}

/// Asks Hyprland what `question` needs. None without an answer.
pub(crate) fn look(monitor: &str, question: &Question) -> Option<Answer> {
    let monitors = request("j/monitors").ok()?;
    let ask = |needed: bool, command| needed.then(|| request(command).ok()).flatten();
    let cursor = ask(question.mouse.is_some(), "j/cursorpos");
    let clients = ask(question.windows.is_some(), "j/clients");
    answer(
        monitor,
        question,
        &monitors,
        cursor.as_deref(),
        clients.as_deref(),
    )
}

/// Listens to Hyprland's event stream (`.socket2.sock`) and invokes `on_event` whenever state
/// changes. Returns when the socket closes or is unavailable. Reading its config again makes
/// Hyprland forget the gaps, so it gets them back here.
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
        if event.starts_with("configreloaded") {
            set_float_gaps();
        }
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

/// Has maximized floating windows line up with the bars.
pub(crate) fn set_float_gaps() {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(lua) = home.and_then(|home| tess_bar::float_gaps_lua(&home)) {
        let _ = request(&format!("eval {lua}"));
    }
}

/// Runs a Lua dispatcher (`hl.dsp...`) the way `hyprctl dispatch` does with a Lua config.
fn dispatch(lua: &str) {
    let _ = request(&format!("dispatch {lua}"));
}

pub(crate) fn switch_workspace(id: i32) {
    std::thread::spawn(move || {
        dispatch(&format!("hl.dsp.focus({{ workspace = {id} }})"));
    });
}

/// Moves to the workspace before or after the active one, for the wheel over the workspaces.
pub(crate) fn step_workspace(forward: bool) {
    let target = if forward { "e+1" } else { "e-1" };
    std::thread::spawn(move || {
        dispatch(&format!("hl.dsp.focus({{ workspace = \"{target}\" }})"));
    });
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

/// The window of the player `app`: the one whose title names what plays, or else any of its own.
fn player_window<'a>(windows: &'a [WindowItem], app: &str, title: &str) -> Option<&'a WindowItem> {
    let own = |win: &&WindowItem| {
        let class = win.class.to_lowercase();
        class == app || class.rsplit('.').next() == Some(app)
    };
    let mut windows = windows.iter().filter(own);
    let first = windows.next()?;
    let names = |win: &&WindowItem| !title.is_empty() && win.title.contains(title);
    if names(&first) {
        return Some(first);
    }
    Some(windows.find(names).unwrap_or(first))
}

/// Shows the window of a player. One without a window that Hyprland knows is asked to do it itself.
pub(crate) fn show_player(player: &tess_music::Player) {
    let state = snapshot(None).unwrap_or_default();
    match player_window(&state.windows, &player.app, &player.track.title) {
        Some(window) => activate_window(window, false),
        None if player.can_raise => {
            let _ = tess_music::players::send(player, tess_music::Command::Raise);
        }
        None => {}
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
         hl.dispatch(hl.dsp.window.float({{ action = \"{action}\", window = w }})) \
         if tess_fit then tess_fit(w) end end",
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

/// `tess-bar layout <name>`, which does what the bar's layout button does.
pub(crate) fn set_layout(name: &str) -> Result<(), String> {
    let layout = tess_bar::Layout::ALL
        .into_iter()
        .find(|l| l.label().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("there is no layout `{name}`"))?;
    request("j/monitors")?;
    apply_layout(
        layout,
        tess_ui::Appearance::load().titlebar != tess_ui::Titlebar::Off,
    );
    Ok(())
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
    fn menus_of_x11_programs_are_not_windows() {
        let steam = |address: &str, title: &str, focus: i32, id: &str| {
            format!(
                r#"{{"address":"{address}","class":"steam","title":"{title}","workspace":{{"id":1}},
                "mapped":true,"xwayland":true,"pid":7,"focusHistoryID":{focus},"stableId":"{id}"}}"#
            )
        };
        let state = |clients: &[String]| {
            let clients = format!("[{}]", clients.join(","));
            parse_state("[]", "[]", &clients, "{}", None, None).windows
        };
        let windows = state(&[
            steam("0x3", "", 0, "1800001c"),
            steam("0x2", "Friends List", 2, "1800000a"),
            steam("0x1", "Steam", 1, "18000009"),
        ]);
        let shown: Vec<(&str, bool)> = windows
            .iter()
            .map(|w| (w.address.as_str(), w.focused))
            .collect();
        assert_eq!(shown, [("0x1", true), ("0x2", false)]);
        // A program that never gives its only window a title stays in the bar.
        assert_eq!(state(&[steam("0x3", "", 0, "1")]).len(), 1);
    }

    #[test]
    fn the_mouse_and_windows_count_on_their_own_monitor() {
        use crate::presence::Place;
        use tess_bar::Edge;
        // The second one is on its side and scaled.
        let monitors = r#"[
            {"id":0,"name":"DP-1","x":0,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":0,
             "activeWorkspace":{"id":1,"name":"1"},"specialWorkspace":{"id":0,"name":""}},
            {"id":1,"name":"DP-2","x":1920,"y":0,"width":3840,"height":2160,"scale":2.0,"transform":1,
             "activeWorkspace":{"id":2,"name":"2"},"specialWorkspace":{"id":-98,"name":"special:music"}}]"#;
        let place = Place {
            edge: Edge::Bottom,
            depth: 66.0,
            length: Some(400.0),
        };
        let question = Question {
            mouse: Some(place),
            windows: Some(place),
            title: 30.0,
        };
        let ask = |monitor: &str, cursor: &str, clients: &str| {
            answer(monitor, &question, monitors, Some(cursor), Some(clients)).expect("a monitor")
        };
        let window = |at: &str, size: &str, workspace: i32, monitor: i32| {
            format!(
                r#"[{{"mapped":true,"hidden":false,"at":[{at}],"size":[{size}],"floating":true,
                "workspace":{{"id":{workspace},"name":"w"}},"monitor":{monitor}}}]"#
            )
        };
        // DP-2 is 1080 by 1920 at 1920, so its dock is 2260 to 2660 and 1854 to 1920.
        assert!(ask("DP-2", r#"{"x": 2300, "y": 1919}"#, "[]").mouse);
        assert!(!ask("DP-2", r#"{"x": 2300, "y": 1853}"#, "[]").mouse);
        assert!(!ask("DP-1", r#"{"x": 2300, "y": 1919}"#, "[]").mouse);
        let covered = |clients: String| ask("DP-2", r#"{"x":0,"y":0}"#, &clients).covered;
        assert!(covered(window("2000,1000", "600,900", 2, 1)));
        assert!(!covered(window("2000,1000", "600,800", 2, 1)));
        // Beside the dock.
        assert!(!covered(window("2700,1000", "200,900", 2, 1)));
        assert!(
            !covered(window("2000,1000", "600,900", 5, 1)),
            "another workspace"
        );
        assert!(
            covered(window("2000,1000", "600,900", -98, 1)),
            "shown special"
        );
        assert!(
            !covered(window("2000,1000", "600,900", 2, 0)),
            "another monitor"
        );
        assert!(answer("DP-3", &question, monitors, None, None).is_none());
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

    #[test]
    fn a_player_is_shown_by_the_window_that_names_its_song() {
        let window = |address: &str, class: &str, title: &str| WindowItem {
            address: address.into(),
            title: title.into(),
            class: class.into(),
            workspace_id: 1,
            monitor: String::new(),
            floating: false,
            focused: false,
            minimized: false,
        };
        let windows = [
            window("1", "ghostty", "A song"),
            window("2", "firefox", "News"),
            window("3", "org.mozilla.firefox", "A song - YouTube"),
        ];
        let find = |app, title| player_window(&windows, app, title).map(|w| w.address.as_str());
        assert_eq!(find("firefox", "A song"), Some("3"));
        assert_eq!(find("firefox", "Other"), Some("2"));
        assert_eq!(find("spotify", "A song"), None);
    }
}
