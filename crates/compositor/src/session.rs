//! The session: reading the config, running programs, and what the config calls back for.

use std::ffi::CString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::rustix::fs::inotify;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::config::{Action, Config};
use crate::desk::{Full, WinId};
use crate::lua::{Host, Lua};
use crate::state::State;
use crate::tiling::Layout;
use crate::value::{Value, map};

/// The environment the compositor gives to every program it starts.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) wayland: String,
    pub(crate) x11: Option<u32>,
}

/// The owner's own config, or the one of the system.
pub(crate) fn config_path() -> PathBuf {
    let var = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = var("HOME").map(PathBuf::from).unwrap_or_default();
    let own = var("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let shared = var("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
    let all = std::env::split_paths(&shared).chain([PathBuf::from("/usr/share")]);
    let mut all = std::iter::once(own.clone())
        .chain(all)
        .map(|dir| dir.join("hypr/hyprland.lua"));
    all.find(|path| path.exists())
        .unwrap_or_else(|| own.join("hypr/hyprland.lua"))
}

fn quoted(text: &str) -> String {
    let level = "=".repeat(8);
    format!("[{level}[{text}]{level}]")
}

impl Host for State {
    fn call(&mut self, name: &str, of: Value) -> Result<Value, String> {
        if let Some(done) = self.config.call(name, &of) {
            // During a load everything is applied at the end of it.
            if self.started && !matches!(name, "get_config" | "submap") {
                self.stale = true;
                self.stale_monitors |= name == "monitor";
            }
            return done;
        }
        match name {
            "dispatch" => {
                let Action::Dispatch(name, argument) = Action::read(&of)? else {
                    return Ok(Value::Nil);
                };
                return self.dispatch(&name, &argument);
            }
            "exec_cmd" => {
                let command = match &of {
                    Value::Map(_) => of.get("command").text(),
                    of => of.text(),
                };
                let command = command.ok_or("exec_cmd needs a command")?;
                self.spawn(&command, of.get("rules").clone());
            }
            "exec_once" if !self.started => {
                let command = of.text().ok_or("exec_once needs a command")?;
                self.at_start.push(command);
            }
            "exec_once" => {}
            "plugin" => {
                let path = of.text().unwrap_or_default();
                self.set_plugin(&path, true)?;
            }
            "loaded" => self.sources.extend(of.text().map(PathBuf::from)),
            "layout" => self.layouts.extend(of.text()),
            "layout_box" => self.take_box(&of),
            "timer" => {
                let id = of.get("run").num().unwrap_or(0.) as i64;
                let wait = of.get("timeout").num().filter(|ms| *ms > 0.);
                let wait = wait.ok_or("opts.timeout must be > 0")?;
                self.start_timer(id, wait, of.get("again").bool() == Some(true));
            }
            "stop_timer" => {
                let id = of.num().unwrap_or(0.) as i64;
                if let Some(token) = self.timers.remove(&id) {
                    self.handle.remove(token);
                }
            }
            "notify" => self.notify(&of),
            "notified" => return Ok(self.is_notified(of.int().unwrap_or(-1)).into()),
            "dismiss" => self.dismiss(of.int()),
            "refresh" => self.apply_stale(),
            "clear_crashed_lockscreen" => self.clear_crashed_lock()?,
            "monitor_workspace" => {
                let name = self
                    .find_monitor(of.get("monitor"))
                    .ok_or("monitor not found")?;
                let ws = self.workspace_from(of.get("workspace"));
                let ws = ws.filter(|ws| !ws.is_special());
                self.desk
                    .show_on(&ws.ok_or("there is no such workspace")?, &name);
                self.changed = true;
            }
            "monitor_special" => {
                let name = self
                    .find_monitor(of.get("monitor"))
                    .ok_or("monitor not found")?;
                let ws = match of.get("workspace") {
                    Value::Nil => None,
                    ws => Some(
                        self.workspace_from(ws)
                            .ok_or("there is no such workspace")?,
                    ),
                };
                self.desk.set_special(&name, ws.as_ref());
                self.changed = true;
            }
            "group_add" | "group_remove" => {
                let index = of.get("index").int();
                let of = |key: &str| self.window_from(of.get(key)).ok_or("window not found");
                let (inside, id) = (of("group")?, of("window")?);
                let style = self.style();
                if name == "group_add" {
                    if !self.desk.join_group(id, inside) {
                        return Err("the group doesn't take this window".into());
                    }
                    if let Some(index) = index {
                        self.desk.set_tab(id, index);
                    }
                } else if self.desk.tabs(inside).contains(&id) {
                    self.desk.out_of_group(id, &style);
                }
                self.changed = true;
            }
            "unknown" => {
                let name = of.text().unwrap_or_default();
                self.complain(format!("{name} is not something this compositor has"));
            }
            name => return self.query(name, &of),
        }
        Ok(Value::Nil)
    }
}

impl State {
    /// Reads the config anew. What went wrong is on the screen and in `hyprctl configerrors`.
    pub(crate) fn load_config(&mut self) {
        let first = !self.started;
        self.started = false;
        if !first {
            self.emit_plain("config.unload", &[]);
        }
        let lua = match Lua::new() {
            Ok(lua) => Rc::new(lua),
            Err(problem) => return self.complain(problem),
        };
        self.lua = lua.clone();
        self.config = Config::default();
        for (_, token) in std::mem::take(&mut self.timers) {
            self.handle.remove(token);
        }
        self.sources = vec![self.config_file.clone()];
        self.layouts.clear();
        let path = self.config_file.clone();
        match std::fs::read_to_string(&path) {
            Ok(code) => {
                let folder = path.parent().unwrap_or(Path::new("/")).to_string_lossy();
                let folder = quoted(&folder);
                let set = format!(
                    "package.path = {folder} .. '/?.lua;' .. {folder} .. '/?/init.lua;' .. package.path"
                );
                let name = path.to_string_lossy();
                let done = lua
                    .run(self, &set, "paths")
                    .and_then(|_| lua.run(self, &code, &name));
                if let Err(problem) = done {
                    self.complain(problem);
                }
            }
            Err(problem) => self.complain(format!("{}: {problem}", path.display())),
        }
        self.started = true;
        self.stale = false;
        self.stale_monitors = false;
        self.watch_config();
        self.apply_config();
        self.apply_monitors();
        self.show_errors();
        self.ipc.event("configreloaded", "");
        self.emit_plain("config.reloaded", &[]);
        self.redraw();
    }

    /// Follows options that changed after the config was read, as `hyprctl eval` does.
    pub(crate) fn apply_stale(&mut self) {
        if std::mem::take(&mut self.stale) {
            self.apply_config();
        }
        if std::mem::take(&mut self.stale_monitors) {
            self.monitor_rules.clear();
            self.apply_monitors();
        }
    }

    fn apply_config(&mut self) {
        self.desk.rules.clone_from(&self.config.workspaces);
        self.desk.open_persistent();
        self.dress_layers();
        self.set_up_devices();
        self.titlebars.load();
        let env = |name: &str| {
            let own = self.config.env.get(name).cloned();
            own.or_else(|| std::env::var(name).ok())
                .filter(|text| !text.is_empty())
        };
        if self.own_cursor.is_none() {
            let theme = env("XCURSOR_THEME").unwrap_or_else(|| "default".into());
            let size = env("XCURSOR_SIZE")
                .and_then(|size| size.parse().ok())
                .unwrap_or(24);
            self.cursors.set_theme(&theme, size);
        }
        if !self
            .config
            .binds
            .iter()
            .any(|bind| bind.submap == self.submap)
        {
            self.submap.clear();
        }
        self.changed = true;
        self.redraw();
        self.emit_plain("config.props_refreshed", &[]);
    }

    fn show_errors(&mut self) {
        let text = self.config.errors.first().cloned();
        let more = self.config.errors.len();
        let shown = text
            .filter(|_| !self.config.bool("debug.suppress_errors"))
            .map(|text| {
                let first = text.lines().next().unwrap_or_default().to_owned();
                if more > 1 {
                    format!("{first} (and {} more)", more - 1)
                } else {
                    first
                }
            });
        self.set_error(shown.map(|text| (text, [1., 0.35, 0.35, 1.])));
    }

    /// Reads the config again when one of its files changes.
    fn watch_config(&mut self) {
        if let Some(token) = self.watch.take() {
            self.handle.remove(token);
        }
        if self.config.bool("misc.disable_autoreload") {
            return;
        }
        let flags = inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK;
        let Ok(watch) = inotify::init(flags) else {
            return;
        };
        let mut folders: Vec<&Path> = self.sources.iter().filter_map(|p| p.parent()).collect();
        folders.sort();
        folders.dedup();
        for folder in folders {
            let what = inotify::WatchFlags::CLOSE_WRITE | inotify::WatchFlags::MOVED_TO;
            if let Err(problem) = inotify::add_watch(&watch, folder, what) {
                tracing::debug!("{} isn't watched: {problem}", folder.display());
            }
        }
        let names = self
            .sources
            .iter()
            .filter_map(|path| CString::new(path.file_name()?.as_encoded_bytes()).ok());
        let names: Vec<CString> = names.collect();
        let source = Generic::new(watch, Interest::READ, Mode::Level);
        let watched = self.handle.insert_source(source, move |_, watch, state| {
            let mut buffer = [std::mem::MaybeUninit::uninit(); 4096];
            let mut reader = inotify::Reader::new(&**watch, &mut buffer);
            while let Ok(event) = reader.next() {
                if event
                    .file_name()
                    .is_some_and(|name| names.iter().any(|n| n.as_c_str() == name))
                {
                    state.reload_soon = true;
                }
            }
            Ok(PostAction::Continue)
        });
        self.watch = watched.ok();
    }

    /// What happens once, when the session is there.
    pub(crate) fn start_session(&mut self) {
        if !self.backend.is_headless() {
            // Services of the owner's session have to find the screen.
            let names = "DISPLAY WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE XDG_CURRENT_DESKTOP \
                         XDG_SESSION_TYPE PATH";
            self.spawn(
                &format!(
                    "systemctl --user import-environment {names}; \
                     dbus-update-activation-environment --systemd {names}"
                ),
                Value::Nil,
            );
        }
        self.emit_plain("hyprland.start", &[]);
        for command in std::mem::take(&mut self.at_start) {
            self.spawn(&command, Value::Nil);
        }
        // `tess-greeter session` goes back to Hyprland unless the owner says to stay.
        if std::env::var_os("TESS_TRIAL").is_some() {
            self.spawn(
                "[float;center;pin] exec tess-settings --keep-compositor",
                Value::Nil,
            );
        }
    }

    pub(crate) fn quit(&mut self) {
        self.emit_plain("hyprland.shutdown", &[]);
        self.signal.stop();
    }

    /// Runs a command. Its windows open as `rules` say.
    pub(crate) fn spawn(&mut self, command: &str, rules: Value) {
        self.children
            .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
        // Rules can stand before it, as in `[workspace 2 silent] firefox`.
        let mut rules = rules;
        let mut command = command.trim();
        if let Some((list, rest)) = command.strip_prefix('[').and_then(|c| c.split_once(']'))
            && rules.is_nil()
            && !list.starts_with(['[', ' '])
        {
            let pair = |rule: &str| {
                let (name, value) = rule.trim().split_once(' ').unwrap_or((rule.trim(), "true"));
                (name.to_owned(), Value::from(value))
            };
            rules = Value::Map(list.split(';').map(pair).collect());
            command = rest.trim();
        }
        let mut start = Command::new("/bin/sh");
        start
            .args(["-c", command])
            .stdin(Stdio::null())
            .process_group(0)
            .env("WAYLAND_DISPLAY", &self.names.wayland)
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env("XDG_SESSION_TYPE", "wayland")
            .env("HYPRLAND_INSTANCE_SIGNATURE", self.ipc.signature())
            .env_remove("NOTIFY_SOCKET")
            .env_remove("DISPLAY");
        if let Some(display) = self.names.x11 {
            start.env("DISPLAY", format!(":{display}"));
        }
        start.envs(&self.config.env);
        match start.spawn() {
            Ok(child) => {
                if !rules.is_nil() {
                    self.exec_rules.push((child.id() as i32, rules));
                    let many = self.exec_rules.len().saturating_sub(64);
                    self.exec_rules.drain(..many);
                }
                self.children.push(child);
            }
            Err(problem) => tracing::warn!("`{command}` did not start: {problem}"),
        }
    }

    /// The rules a program was started with, for its first window. `take` uses them up.
    pub(crate) fn exec_rules_of(&mut self, pid: i32, take: bool) -> Value {
        let mut own = pid;
        for _ in 0..16 {
            if let Some(at) = self.exec_rules.iter().position(|(other, _)| *other == own) {
                return if take {
                    self.exec_rules.remove(at).1
                } else {
                    self.exec_rules[at].1.clone()
                };
            }
            match parent_of(own) {
                Some(parent) if parent > 1 => own = parent,
                _ => break,
            }
        }
        Value::Nil
    }

    fn start_timer(&mut self, id: i64, wait: f64, again: bool) {
        let wait = Duration::from_secs_f64((wait / 1000.).clamp(0.001, 1e7));
        let timer = Timer::from_duration(wait);
        let started = self.handle.insert_source(timer, move |_, (), state| {
            if !again {
                state.timers.remove(&id);
            }
            state.run_function(id, !again);
            if again {
                TimeoutAction::ToDuration(wait)
            } else {
                TimeoutAction::Drop
            }
        });
        if let Ok(token) = started
            && let Some(old) = self.timers.insert(id, token)
        {
            self.handle.remove(old);
        }
    }

    /// TessOS's own plugin is built in; others are for Hyprland alone.
    pub(crate) fn set_plugin(&mut self, path: &str, on: bool) -> Result<(), String> {
        if !path.ends_with("tess-titlebars.so") {
            return Err(format!(
                "{path} is a plugin for Hyprland, which can't run here"
            ));
        }
        self.config.titlebars = on;
        self.changed = true;
        Ok(())
    }

    /// Lets the layouts that the config has place their windows.
    pub(crate) fn run_layouts(&mut self) {
        let style = self.style();
        let spaces = self.desk.lua_spaces(&style);
        if spaces.is_empty() {
            return;
        }
        let lua = self.lua.clone();
        self.laying = spaces.iter().map(|space| space.ws.clone()).collect();
        for (id, space) in spaces.iter().enumerate() {
            let arguments = space.arguments(id);
            if let Err(problem) = lua.call(self, c"_tess_layout", &arguments) {
                self.complain(problem);
            }
        }
        self.desk.arrange(&style);
    }

    /// A box that a layout of the config gave to one of its windows.
    fn take_box(&mut self, of: &Value) {
        let ws = of
            .get("layout")
            .int()
            .and_then(|at| self.laying.get(at as usize))
            .cloned();
        let id = of
            .get("window")
            .text()
            .and_then(|a| self.find_window(&format!("address:{a}")));
        let side = |name: &str| of.get(name).num().unwrap_or(0.).round() as i32;
        if let (Some(ws), Some(id)) = (ws, id) {
            let rect = crate::desk::Rect::new(side("x"), side("y"), side("w"), side("h"));
            self.desk.set_place(&ws, id, rect);
        }
    }

    pub(crate) fn layout_message(&mut self, message: &str) -> Result<(), String> {
        let style = self.style();
        let ws = self.desk.active_ws().ok_or("there is no monitor")?;
        if let Layout::Lua(_) = self.desk.layout_of(&ws, &style) {
            let spaces = self.desk.lua_spaces(&style);
            let Some(space) = spaces.into_iter().find(|space| space.ws == ws) else {
                return Ok(());
            };
            self.laying = vec![ws];
            let mut arguments = space.arguments(0);
            arguments.push(message.into());
            let lua = self.lua.clone();
            return lua.call(self, c"_tess_layout_message", &arguments);
        }
        self.desk.layout_message(message, &style)
    }

    /// Opens a screen again whose lock program crashed, for someone who is logged in elsewhere.
    fn clear_crashed_lock(&mut self) -> Result<(), String> {
        if !self.lock.on {
            return Err("session is not locked".into());
        }
        if self.lock.owner.as_ref().is_some_and(Resource::is_alive) {
            return Err("session is locked with a client, refusing to unlock".into());
        }
        self.lock = crate::state::Lock::default();
        self.changed = true;
        Ok(())
    }

    /// Whether a window keeps the computer awake, by itself or by a rule.
    pub(crate) fn inhibits_idle(&self, id: WinId) -> bool {
        let Some((win, shell)) = self.desk.win(id).zip(self.windows.get(&id)) else {
            return false;
        };
        let own = self
            .inhibitors
            .iter()
            .any(|surface| self.window_of(surface) == Some(id));
        own || match shell.idle_inhibit.as_str() {
            "always" => true,
            "focus" => self.desk.focused == Some(id),
            "fullscreen" => win.full == Full::Fullscreen && self.desk.is_visible(win),
            _ => false,
        }
    }

    /// Tells those that wait for the computer to be idle whether something keeps it awake.
    pub(crate) fn sync_idle(&mut self) {
        let by_rule = self
            .windows
            .iter()
            .filter(|(_, shell)| !shell.idle_inhibit.is_empty());
        let on = !self.inhibitors.is_empty()
            || by_rule.map(|(id, _)| *id).any(|id| self.inhibits_idle(id));
        if on != self.awake {
            self.awake = on;
            self.proto.idle.set_is_inhibited(on);
        }
    }

    pub(crate) fn pid_of(&self, surface: &WlSurface) -> i32 {
        let client = surface.client();
        let known = client.and_then(|client| client.get_credentials(&self.dh).ok());
        known.map_or(0, |known| known.pid)
    }

    /// The devices of the mouse, the keyboard and so on, as Lua sees them.
    pub(crate) fn device_list(&self) -> Vec<Value> {
        use smithay::reexports::input::DeviceCapability;
        let keymap = &self.keymap;
        let main = self.last_keyboard.clone();
        let all = self.backend.devices();
        // Hyprland has a main keyboard before anyone types.
        let main = if main.is_empty() {
            let first = all
                .iter()
                .find(|d| d.has_capability(DeviceCapability::Keyboard));
            first.map(crate::input::device_name).unwrap_or_default()
        } else {
            main
        };
        let found = all.iter().enumerate().filter_map(|(at, device)| {
            let has = |what| device.has_capability(what);
            let name = crate::input::device_name(device);
            let kind = if has(DeviceCapability::Keyboard) {
                "keyboard"
            } else if has(DeviceCapability::Pointer) {
                "mouse"
            } else if has(DeviceCapability::Touch) {
                "touch"
            } else if has(DeviceCapability::TabletTool) {
                "tablet"
            } else if has(DeviceCapability::Switch) {
                "switch"
            } else {
                return None;
            };
            let of = |option: &str| self.config.of_device(&name, option);
            let mods = self
                .seat
                .get_keyboard()
                .map(|k| k.modifier_state())
                .unwrap_or_default();
            Some(map! {
                "address" => format!("0x{:x}", 0xde50_0000_u64 + at as u64),
                "type" => kind,
                "name" => name.as_str(),
                "rules" => of("input.kb_rules"),
                "model" => of("input.kb_model"),
                "layout" => of("input.kb_layout"),
                "variant" => of("input.kb_variant"),
                "options" => of("input.kb_options"),
                "active_layout_index" => keymap.0,
                "active_keymap" => keymap.1.as_str(),
                "caps_lock" => mods.caps_lock,
                "num_lock" => mods.num_lock,
                "main" => main == name,
                "default_speed" => of("input.sensitivity"),
            })
        });
        found.collect()
    }
}

fn parent_of(pid: i32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name of the program stands in brackets and can have any letters.
    let rest = stat.rsplit_once(')')?.1;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// Whether `child` was started by `parent`, by itself or through others.
pub(crate) fn comes_from(child: i32, parent: i32) -> bool {
    let mut own = child;
    for _ in 0..16 {
        match parent_of(own) {
            Some(up) if up == parent => return true,
            Some(up) if up > 1 => own = up,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_has_a_parent() {
        let own = std::process::id() as i32;
        let parent = parent_of(own).expect("a parent");
        assert!(parent > 0);
        assert!(comes_from(own, parent));
        assert!(!comes_from(own, own));
    }
}
