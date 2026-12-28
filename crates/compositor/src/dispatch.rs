//! What `hl.dispatch` does: everything under `hl.dsp`.

use smithay::backend::input::KeyState;
use smithay::input::keyboard::Keycode;
use smithay::input::pointer::MotionEvent;
use smithay::utils::IsAlive;

use crate::config::{Key, parse_key, parse_mods};
use crate::desk::{Dir, Full, Rect, WinId, Ws, reason};
use crate::pattern::Pattern;
use crate::shell::{pair, serial};
use crate::state::State;
use crate::tiling::Edges;
use crate::value::{Value, map};

type Done = Result<Value, String>;

/// `toggle`, `enable` or `disable`, in all the words there are for them. `None` for toggle.
fn switch(value: &Value) -> Result<Option<bool>, String> {
    if let Value::Bool(on) = value {
        return Ok(Some(*on));
    }
    match value.str().unwrap_or("toggle") {
        "toggle" => Ok(None),
        "enable" | "on" | "set" | "lock" | "true" => Ok(Some(true)),
        "disable" | "off" | "unset" | "unlock" | "false" => Ok(Some(false)),
        other => Err(format!(
            "invalid action \"{other}\" (expected toggle/set/unset)"
        )),
    }
}

fn direction(value: &Value) -> Result<Option<Dir>, String> {
    let Some(text) = value.text() else {
        return Ok(None);
    };
    let dir = Dir::parse(&text);
    dir.map(Some)
        .ok_or_else(|| format!("invalid direction \"{text}\" (expected left/right/up/down)"))
}

impl State {
    /// The window an argument names, or the focused one if it names none.
    fn target(&self, of: &Value) -> Result<WinId, String> {
        let window = of.get("window");
        let found = if window.is_nil() {
            self.desk.focused
        } else {
            self.window_from(window)
        };
        found.ok_or_else(|| "target window not found".into())
    }

    pub(crate) fn window_from(&self, value: &Value) -> Option<WinId> {
        match value {
            Value::Map(_) => self.find_window(&format!("address:{}", value.get("address").text()?)),
            value => self.find_window(&value.text()?),
        }
    }

    /// The window a selector such as `class:firefox` names.
    pub(crate) fn find_window(&self, selector: &str) -> Option<WinId> {
        let wins = &self.desk.wins;
        let first = |fits: &dyn Fn(&crate::desk::Win) -> bool| {
            // By last use, so that the one the owner means comes first.
            let recent = self.desk.history.iter().filter_map(|id| self.desk.win(*id));
            recent.chain(wins).find(|w| fits(w)).map(|w| w.id)
        };
        let here = self.desk.active_ws();
        match selector {
            "" | "active" | "activewindow" => return self.desk.focused,
            "last" => return self.desk.history.get(1).copied(),
            "urgent" => return wins.iter().find(|w| w.urgent).map(|w| w.id),
            "floating" => return first(&|w| w.floating && Some(&w.ws) == here.as_ref()),
            "tiled" => return first(&|w| !w.floating && Some(&w.ws) == here.as_ref()),
            _ => {}
        }
        let (kind, wanted) = selector.split_once(':').unwrap_or(("class", selector));
        match kind {
            "address" => {
                let id = u64::from_str_radix(wanted.trim_start_matches("0x"), 16).ok()?;
                return self.desk.win(id).map(|w| w.id);
            }
            "stableid" => {
                let id = u64::from_str_radix(wanted, 16).ok()?;
                return self.desk.win(id).map(|w| w.id);
            }
            "pid" => {
                let pid: i32 = wanted.parse().ok()?;
                return first(&|w| w.pid == pid);
            }
            _ => {}
        }
        let pattern = Pattern::new(wanted).ok()?;
        match kind {
            "title" => first(&|w| pattern.matches(&w.title)),
            "initialtitle" => first(&|w| pattern.matches(&w.initial_title)),
            "initialclass" => first(&|w| pattern.matches(&w.initial_class)),
            "tag" => first(&|w| w.tags.iter().any(|tag| pattern.matches(tag))),
            "class" => first(&|w| pattern.matches(&w.class)),
            _ => {
                let whole = Pattern::new(selector).ok()?;
                first(&|w| whole.matches(&w.class))
            }
        }
    }

    /// The name of the monitor that a name, a number, a direction or `desc:` names.
    pub(crate) fn find_monitor(&self, value: &Value) -> Option<String> {
        if let Value::Map(_) = value {
            return value.get("name").text();
        }
        let selector = value.text()?;
        let all = &self.desk.monitors;
        let here = self.desk.here()?;
        if selector == "current" || selector.is_empty() {
            return Some(here.name.clone());
        }
        if let Some(monitor) = self.desk.monitor(&selector) {
            return Some(monitor.name.clone());
        }
        if let Some(wanted) = selector.strip_prefix("desc:") {
            let heads = self.backend.heads();
            let mut fits = heads
                .iter()
                .filter(|h| h.description().starts_with(wanted.trim()));
            return fits.next().map(|h| h.name.clone());
        }
        if selector.starts_with(['+', '-']) {
            let by: i32 = selector.parse().ok()?;
            let at = all.iter().position(|m| m.name == here.name)? as i32;
            let to = (at + by).rem_euclid(all.len() as i32) as usize;
            return Some(all[to].name.clone());
        }
        if let Ok(id) = selector.parse::<i32>() {
            return all.iter().find(|m| m.id == id).map(|m| m.name.clone());
        }
        let dir = Dir::parse(&selector)?;
        let near = |m: &&crate::desk::Monitor| {
            m.name != here.name && crate::desk::distance(here.rect, m.rect, dir).is_some()
        };
        let far = |m: &&crate::desk::Monitor| crate::desk::distance(here.rect, m.rect, dir);
        all.iter()
            .filter(near)
            .min_by_key(far)
            .map(|m| m.name.clone())
    }

    /// The workspace a selector or a workspace of the config names.
    pub(crate) fn workspace_from(&self, value: &Value) -> Option<Ws> {
        match value {
            Value::Map(_) => self.desk.find_ws(&value.get("addressable_name").text()?),
            value => self.desk.find_ws(&value.text()?),
        }
    }

    /// Does what `hl.dsp.<name>(of)` says.
    pub(crate) fn dispatch(&mut self, name: &str, of: &Value) -> Done {
        self.changed = true;
        let done = match name.split_once('.') {
            Some(("window", rest)) => self.dispatch_window(rest, of),
            Some(("group", rest)) => self.dispatch_group(rest, of),
            Some(("workspace", rest)) => self.dispatch_workspace(rest, of),
            Some(("cursor", rest)) => self.dispatch_cursor(rest, of),
            _ => self.dispatch_other(name, of),
        };
        done.map(|()| Value::Nil)
            .map_err(|problem| format!("hl.{name}: {problem}"))
    }

    fn dispatch_other(&mut self, name: &str, of: &Value) -> Result<(), String> {
        match name {
            "exec_cmd" => {
                let (command, rules) = match of {
                    Value::Map(_) => (of.get("command").text(), of.get("rules").clone()),
                    of => (of.text(), Value::Nil),
                };
                let command = command.ok_or("expected a command")?;
                self.spawn(&command, rules);
            }
            "exec_raw" => {
                let command = of.text().ok_or("expected a command")?;
                self.spawn(&format!("exec {command}"), Value::Nil);
            }
            "exit" => self.quit(),
            "focus" => return self.dispatch_focus(of),
            "global" => {
                let name = of.text().ok_or("expected a program and its shortcut")?;
                if !self.press_global(&name, true) {
                    tracing::debug!("no program has the shortcut {name}");
                }
            }
            "layout" => {
                let message = of.text().ok_or("expected a message")?;
                return self.layout_message(&message);
            }
            "submap" => {
                let name = of.text().unwrap_or_default();
                let name = if name == "reset" { String::new() } else { name };
                if !name.is_empty() && !self.config.binds.iter().any(|b| b.submap == name) {
                    return Err(format!("there is no submap \"{name}\""));
                }
                self.submap.clone_from(&name);
                self.ipc.event("submap", &name);
                self.emit_plain("keybinds.submap", &[name.into()]);
            }
            "dpms" => {
                let action = if let Value::Map(_) = of {
                    of.get("action")
                } else {
                    of
                };
                let on = switch(action)?;
                let monitor = of.get("monitor");
                let monitor = if monitor.is_nil() {
                    None
                } else {
                    self.find_monitor(monitor)
                };
                // The shortcut that turns monitors off is let go of after them.
                self.stop_repeating();
                self.set_power(monitor.as_deref(), on);
            }
            "event" => {
                let data = of.text().unwrap_or_default();
                self.ipc.event("custom", &data);
            }
            "pass" => {
                let id = self.target(of)?;
                let Some(crate::state::Taken::Key(code)) = self.last_press else {
                    return Ok(());
                };
                let mods = self.held_mods();
                self.send_key(Some(id), mods, Keycode::new(code), &[true, false]);
            }
            "send_shortcut" | "send_key_state" => {
                let mods = parse_mods(&of.get("mods").text().unwrap_or_default());
                let key = of
                    .get("key")
                    .text()
                    .ok_or("expected a table { mods, key, window? }")?;
                let id = match of.get("window") {
                    Value::Nil => None,
                    window => Some(self.window_from(window).ok_or("target window not found")?),
                };
                let states: &[bool] = match (name, of.get("state").str()) {
                    ("send_shortcut", _) => &[true, false],
                    (_, Some("down" | "repeat")) => &[true],
                    (_, Some("up")) => &[false],
                    _ => return Err("'state' must be \"down\", \"up\", or \"repeat\"".into()),
                };
                match parse_key(&key)? {
                    Key::Button(button) => self.send_button(id, button, states),
                    key => {
                        let code = self.code_of(key).ok_or("no key gives that")?;
                        self.send_key(id, mods, code, states);
                    }
                }
            }
            "force_renderer_reload" => {
                self.apply_monitors();
                self.redraw();
            }
            "reload_config" => self.reload_soon = true,
            "no_op" | "release_input_capture" => {}
            _ => return Err("there is no such dispatcher".into()),
        }
        Ok(())
    }

    fn dispatch_focus(&mut self, of: &Value) -> Result<(), String> {
        let style = self.style();
        if let Some(dir) = direction(of.get("direction"))? {
            self.focus_beside(dir);
            return Ok(());
        }
        let ws = of.get("workspace");
        if !ws.is_nil() {
            let target = self.workspace_from(ws).ok_or("invalid workspace")?;
            if of.get("on_current_monitor").bool() == Some(true)
                && let Some(here) = self.desk.here().map(|m| m.name.clone())
                && self.desk.homes.contains_key(&target)
            {
                self.desk.move_ws_to_monitor(&target, &here);
            }
            let here = self.desk.here().map(|m| m.active.clone());
            let back = self.config.bool("binds.workspace_back_and_forth");
            let last = self.desk.here().and_then(|m| m.last.clone());
            let target = match last {
                Some(last) if back && here.as_ref() == Some(&target) => last,
                _ => target,
            };
            self.layer_focus = None;
            self.desk.show(&target, reason::KEY);
            self.warp_to_focus("cursor.warp_on_change_workspace");
            return Ok(());
        }
        let monitor = of.get("monitor");
        if !monitor.is_nil() {
            let name = self.find_monitor(monitor).ok_or("monitor not found")?;
            self.desk.focus_monitor(&name);
            let next = self
                .desk
                .active_ws()
                .and_then(|ws| self.desk.last_window(&ws));
            self.desk.focus(next, reason::KEY);
            if !self.config.bool("cursor.no_warps")
                && let Some((x, y)) = self.desk.here().map(|m| m.rect.center())
            {
                self.warp(f64::from(x), f64::from(y));
            }
            return Ok(());
        }
        let id = if of.get("urgent_or_last").bool() == Some(true) {
            self.find_window("urgent")
                .or_else(|| self.find_window("last"))
        } else if of.get("last").bool() == Some(true) {
            self.find_window("last")
        } else {
            let window = of.get("window");
            if window.is_nil() {
                return Err("expected one of: direction, monitor, window, workspace".into());
            }
            self.window_from(window)
        };
        let id = id.ok_or("target window not found")?;
        self.layer_focus = None;
        self.desk.focus(Some(id), reason::KEY);
        if self.desk.win(id).is_some_and(|w| w.floating) {
            self.desk.raise(id);
        }
        self.desk.arrange(&style);
        self.warp_to_focus("");
        Ok(())
    }

    /// Moves the focus that way, through the tabs of a group if the config says so.
    fn focus_beside(&mut self, dir: Dir) {
        let style = self.style();
        self.layer_focus = None;
        let focused = self.desk.focused;
        if self.config.bool("binds.movefocus_cycles_groupfirst")
            && let Some(id) = focused
            && let Some(at) = self.desk.tabs(id).iter().position(|tab| *tab == id)
        {
            let tabs = self.desk.tabs(id);
            let next = match dir {
                Dir::Left => at.checked_sub(1),
                Dir::Right => Some(at + 1),
                _ => None,
            };
            if let Some(next) = next.and_then(|next| tabs.get(next)) {
                self.desk.focus(Some(*next), reason::KEY);
                return;
            }
        }
        let full = focused
            .and_then(|id| self.desk.win(id))
            .map_or(Full::None, |w| w.full);
        if let Some(next) = self.desk.beside(focused, dir, &style) {
            self.desk.focus(Some(next), reason::KEY);
            let same = self.desk.win(next).map(|w| &w.ws)
                == focused.and_then(|id| self.desk.win(id)).map(|w| &w.ws);
            if full != Full::None && same {
                // The other one takes the screen over, or the focus would be out of sight.
                self.desk.set_full(next, full);
            }
            self.warp_to_focus("");
        } else if let Some(name) = self.find_monitor(&dir.name().into())
            && !self.config.bool("binds.window_direction_monitor_fallback")
        {
            self.desk.focus_monitor(&name);
            let next = self
                .desk
                .active_ws()
                .and_then(|ws| self.desk.last_window(&ws));
            self.desk.focus(next, reason::KEY);
        }
    }

    /// Takes the mouse to the focused window, unless the config has something against it.
    fn warp_to_focus(&mut self, option: &str) {
        let on = option.is_empty() || self.config.int(option) != 0;
        if !on || self.config.bool("cursor.no_warps") {
            return;
        }
        let style = self.style();
        self.desk.arrange(&style);
        let at = self.pointer.current_location();
        let win = self.desk.focused.and_then(|id| self.desk.win(id));
        if let Some(rect) = win.map(|w| w.geo).filter(|rect| !rect.contains(at.x, at.y)) {
            let (x, y) = rect.center();
            self.warp(x.into(), y.into());
        }
    }

    /// Puts the mouse somewhere without that counting as a movement.
    pub(crate) fn warp(&mut self, x: f64, y: f64) {
        self.redraw_pointer();
        let location = (x, y).into();
        let under = self.under(location).map(|u| (u.surface, u.origin));
        let time = self.now().as_millis() as u32;
        let event = MotionEvent {
            location,
            serial: serial(),
            time,
        };
        let pointer = self.pointer.clone();
        pointer.motion(self, under, &event);
        pointer.frame(self);
        self.redraw_pointer();
    }

    fn dispatch_window(&mut self, name: &str, of: &Value) -> Result<(), String> {
        let style = self.style();
        // These two hold what is under the mouse until the button is let go of.
        if name == "drag" {
            self.drag_under(false, false);
            return Ok(());
        }
        if name == "resize" && of.get("x").is_nil() && of.get("y").is_nil() {
            self.drag_under(true, of.get("keep_aspect_ratio").bool() == Some(true));
            return Ok(());
        }
        let id = self.target(of)?;
        match name {
            "close" => {
                if let Some(shell) = self.windows.get(&id) {
                    shell.close();
                }
            }
            "kill" => self.kill_window(id),
            "signal" => {
                let number = of
                    .get("signal")
                    .int()
                    .ok_or("expected a table { signal, window? }")?;
                let pid = self.desk.win(id).map_or(0, |w| w.pid);
                signal(pid, number)?;
            }
            "float" => {
                let on = switch(of.get("action"))?;
                if self.desk.win(id).is_some_and(|w| w.full != Full::None) {
                    self.desk.set_full(id, Full::None);
                }
                self.desk.set_floating(id, on, &style);
                self.desk.raise(id);
            }
            "fullscreen" => {
                let mode = match of.get("mode").text().as_deref() {
                    None | Some("fullscreen" | "0") => Full::Fullscreen,
                    Some("maximized" | "maximize" | "1") => Full::Maximized,
                    Some(other) => {
                        return Err(format!(
                            "invalid mode \"{other}\" (expected fullscreen/maximized)"
                        ));
                    }
                };
                let is = self.desk.win(id).is_some_and(|w| w.full == mode);
                let on = switch(of.get("action"))?.unwrap_or(!is);
                if on || is {
                    self.desk.set_full(id, if on { mode } else { Full::None });
                }
            }
            "fullscreen_state" => {
                let read = |value: &Value| match value.int() {
                    Some(0) => Ok(Some(Full::None)),
                    Some(1) => Ok(Some(Full::Maximized)),
                    Some(2 | 3) => Ok(Some(Full::Fullscreen)),
                    Some(-1) => Ok(None),
                    _ => Err("'internal' and 'client' are required"),
                };
                let (own, told) = (read(of.get("internal"))?, read(of.get("client"))?);
                let win = self.desk.win(id).ok_or("no window")?;
                let is = own.is_none_or(|own| win.full == own)
                    && told.is_none_or(|told| win.told_full.unwrap_or(win.full) == told);
                let on = switch(of.get("action"))?.unwrap_or(!is);
                let (own, told) = if on {
                    (own, told)
                } else {
                    (Some(Full::None), Some(Full::None))
                };
                if let Some(own) = own {
                    self.desk.set_full(id, own);
                }
                if let Some(win) = self.desk.win_mut(id) {
                    win.told_full = told.filter(|told| *told != win.full);
                }
            }
            "pseudo" => {
                let on = switch(of.get("action"))?;
                if let Some(win) = self.desk.win_mut(id) {
                    win.pseudo = on.unwrap_or(!win.pseudo);
                    if win.float.w == 0 {
                        win.float = win.geo;
                    }
                }
            }
            "pin" => {
                let on = switch(of.get("action"))?;
                if let Some(win) = self.desk.win_mut(id).filter(|w| w.floating) {
                    win.pinned = on.unwrap_or(!win.pinned);
                    let line = format!("{id:x},{}", i32::from(win.pinned));
                    self.ipc.event("pin", &line);
                    self.emit("window.pin", Some(crate::ipc::address(id)), &[]);
                }
            }
            "center" => self.desk.center(id, None, &style),
            "move" => return self.move_window(id, of),
            "resize" => return self.resize_window(id, of),
            "swap" => {
                let other = [of.get("target"), of.get("with"), of.get("other")];
                let other = other.into_iter().find(|v| !v.is_nil());
                let to = if let Some(dir) = direction(of.get("direction"))? {
                    self.desk.beside(Some(id), dir, &style)
                } else if let Some(other) = other {
                    Some(self.window_from(other).ok_or("target window not found")?)
                } else {
                    let forward = of.get("prev").bool() != Some(true);
                    self.cycle(id, forward, Some(false))
                };
                if let Some(to) = to {
                    self.desk.swap(id, to, &style);
                }
            }
            "cycle_next" => {
                let forward =
                    of.get("next").bool() != Some(false) && of.get("prev").bool() != Some(true);
                let floating = match (of.get("tiled").bool(), of.get("floating").bool()) {
                    (Some(true), _) => Some(false),
                    (_, Some(true)) => Some(true),
                    _ => None,
                };
                if let Some(next) = self.cycle(id, forward, floating) {
                    let full = self.desk.win(id).map_or(Full::None, |w| w.full);
                    self.desk.focus(Some(next), reason::KEY);
                    self.desk.raise(next);
                    if full != Full::None {
                        self.desk.set_full(next, full);
                    }
                }
            }
            "bring_to_top" => self.desk.raise(id),
            "alter_zorder" => match of.get("mode").str() {
                Some("top") => self.desk.raise(id),
                Some("bottom") => self.desk.lower(id),
                _ => return Err("expected a table { mode, window? }".into()),
            },
            "tag" => {
                let tag = of
                    .get("tag")
                    .text()
                    .ok_or("expected a table { tag, window? }")?;
                if let Some(win) = self.desk.win_mut(id) {
                    apply_tag(&mut win.tags, &tag);
                }
            }
            "clear_tags" => {
                if let Some(win) = self.desk.win_mut(id) {
                    win.tags.clear();
                }
            }
            "set_prop" => {
                let prop = of
                    .get("prop")
                    .text()
                    .ok_or("expected a table { prop, value, window? }")?;
                self.set_prop(id, &prop, of.get("value").clone());
            }
            "deny_from_group" => {
                let on = switch(of.get("action"))?;
                if let Some(win) = self.desk.win_mut(id) {
                    win.alone = on.unwrap_or(!win.alone);
                }
            }
            "toggle_swallow" => self.toggle_swallow(id),
            _ => return Err("there is no such dispatcher".into()),
        }
        Ok(())
    }

    pub(crate) fn set_prop(&mut self, id: WinId, prop: &str, value: Value) {
        if let Some(shell) = self.windows.get_mut(&id) {
            shell.props.retain(|(name, _)| name != prop);
            if !matches!(value.str(), Some("unset")) {
                shell.props.push((prop.into(), value));
            }
        }
        self.changed = true;
    }

    /// The window after or before one on its workspace.
    fn cycle(&self, id: WinId, forward: bool, floating: Option<bool>) -> Option<WinId> {
        let ws = self.desk.win(id)?.ws.clone();
        let mut all: Vec<WinId> = self
            .desk
            .windows_of(&ws)
            .filter(|w| self.desk.is_tab_shown(w))
            .filter(|w| floating.is_none_or(|floating| w.floating == floating) || w.id == id)
            .map(|w| w.id)
            .collect();
        // In an order that raising one doesn't change.
        all.sort_unstable();
        let at = all.iter().position(|other| *other == id)?;
        let step = if forward { 1 } else { all.len() - 1 };
        all.get((at + step) % all.len())
            .copied()
            .filter(|next| *next != id)
    }

    fn move_window(&mut self, id: WinId, of: &Value) -> Result<(), String> {
        let style = self.style();
        let follow =
            of.get("follow").bool() != Some(false) && of.get("silent").bool() != Some(true);
        if !of.get("workspace").is_nil() {
            let ws = self
                .workspace_from(of.get("workspace"))
                .ok_or("invalid workspace")?;
            self.desk.move_to(id, &ws, follow, &style);
            return Ok(());
        }
        if !of.get("monitor").is_nil() {
            let name = self
                .find_monitor(of.get("monitor"))
                .ok_or("monitor not found")?;
            let ws = self
                .desk
                .monitor(&name)
                .map(|m| m.active.clone())
                .ok_or("no monitor")?;
            self.desk.move_to(id, &ws, follow, &style);
            return Ok(());
        }
        if let Some(dir) = direction(of.get("into_group"))? {
            if let Some(other) = self.desk.beside(Some(id), dir, &style) {
                self.desk.join_group(id, other);
            }
            return Ok(());
        }
        if let Some(dir) = direction(of.get("into_or_create_group"))? {
            if let Some(other) = self.desk.beside(Some(id), dir, &style) {
                if self.desk.win(other).is_some_and(|w| w.group.is_none()) {
                    self.desk.toggle_group(other, &style);
                }
                self.desk.join_group(id, other);
            }
            return Ok(());
        }
        let out = of.get("out_of_group");
        if !out.is_nil() && out.bool() != Some(false) {
            self.desk.out_of_group(id, &style);
            if let Some(dir) = Dir::parse(&out.text().unwrap_or_default()) {
                self.desk.push(id, dir, &style);
            }
            return Ok(());
        }
        if let Some(dir) = direction(of.get("direction"))? {
            if of.get("group_aware").bool() == Some(true) {
                let other = self.desk.beside(Some(id), dir, &style);
                if other.is_some_and(|other| self.desk.join_group(id, other)) {
                    return Ok(());
                }
                if self.desk.tabs(id).len() > 1 {
                    self.desk.out_of_group(id, &style);
                    return Ok(());
                }
            }
            let before = self.desk.win(id).map(|w| (w.ws.clone(), w.float));
            self.desk.push(id, dir, &style);
            self.desk.arrange(&style);
            let still = self.desk.win(id).map(|w| (w.ws.clone(), w.float)) == before;
            let floating = self.desk.win(id).is_some_and(|w| w.floating);
            let alone = self.desk.beside(Some(id), dir, &style).is_none();
            if (floating && still || !floating && alone)
                && let Some(name) = self.find_monitor(&dir.name().into())
                && let Some(ws) = self.desk.monitor(&name).map(|m| m.active.clone())
                && !self.config.bool("binds.window_direction_monitor_fallback")
            {
                self.desk.move_to(id, &ws, true, &style);
            }
            return Ok(());
        }
        let area = self
            .desk
            .win(id)
            .and_then(|w| self.desk.monitor_of(&w.ws))
            .map(|m| m.rect);
        let area = area.unwrap_or_default();
        let relative = of.get("relative").bool() == Some(true);
        let Some(win) = self.desk.win_mut(id) else {
            return Ok(());
        };
        let at = map! { "x" => or_zero(of.get("x"), relative, win.float.x), "y" => or_zero(of.get("y"), relative, win.float.y) };
        let Some((x, y)) = pair(&at, (area.w, area.h)) else {
            return Err("unrecognized arguments. Expected one of: direction, x+y(+relative), workspace, into_group, out_of_group".into());
        };
        if !win.floating {
            return Ok(());
        }
        let to = if relative {
            (win.float.x + x, win.float.y + y)
        } else {
            (x, y)
        };
        let size = (win.float.w, win.float.h);
        win.float = Rect::new(to.0, to.1, size.0, size.1);
        self.settle_on_monitor(id);
        Ok(())
    }

    /// Gives a floating window to the monitor that its middle is on.
    fn settle_on_monitor(&mut self, id: WinId) {
        let Some(win) = self.desk.win(id) else {
            return;
        };
        let (x, y) = win.float.center();
        let from = self.desk.monitor_of(&win.ws).map(|m| m.name.clone());
        let to = self.desk.monitor_at(x.into(), y.into());
        if let Some(to) = to.filter(|to| Some(&to.name) != from.as_ref() && !win.ws.is_special()) {
            let ws = to.active.clone();
            self.desk.rehome(id, &ws);
        }
    }

    fn resize_window(&mut self, id: WinId, of: &Value) -> Result<(), String> {
        let style = self.style();
        let relative = of.get("relative").bool() == Some(true);
        let Some(win) = self.desk.win(id).cloned() else {
            return Ok(());
        };
        let area = self
            .desk
            .monitor_of(&win.ws)
            .map(|m| m.work())
            .unwrap_or_default();
        let size = map! {
            "x" => or_zero(of.get("x"), relative, win.geo.w),
            "y" => or_zero(of.get("y"), relative, win.geo.h),
        };
        let (w, h) = pair(&size, (area.w, area.h))
            .ok_or("expected no args, a table { x, y, relative?, window? }")?;
        let (w, h) = if relative {
            (win.geo.w + w, win.geo.h + h)
        } else {
            (w, h)
        };
        if win.floating {
            if let Some(win) = self.desk.win_mut(id) {
                (win.float.w, win.float.h) = win.limit(w, h);
            }
            return Ok(());
        }
        // The last one grows to the other side.
        let right = win.geo.right() + style.gaps_out.right + 8 >= area.right();
        let below = win.geo.bottom() + style.gaps_out.bottom + 8 >= area.bottom();
        let edges = Edges {
            left: right,
            right: !right,
            top: below,
            bottom: !below,
        };
        let (dx, dy) = (f64::from(w - win.geo.w), f64::from(h - win.geo.h));
        let (dx, dy) = (if right { -dx } else { dx }, if below { -dy } else { dy });
        self.desk.resize_tiled(id, edges, dx, dy, &style);
        Ok(())
    }

    fn dispatch_group(&mut self, name: &str, of: &Value) -> Result<(), String> {
        let style = self.style();
        let id = self.target(of)?;
        let locked = |state: &State| {
            let group = state.desk.win(id).and_then(|w| w.group);
            group
                .and_then(|n| state.desk.groups.get(&n))
                .is_some_and(|g| g.locked)
        };
        match name {
            "toggle" => self.desk.toggle_group(id, &style),
            "next" | "prev" => {
                let by = if name == "next" { 1 } else { -1 };
                if let Some(next) = self.desk.next_tab(id, by) {
                    self.desk.focus(Some(next), reason::KEY);
                }
            }
            "active" => {
                let index = of
                    .get("index")
                    .int()
                    .ok_or("expected a table { index, window? }")?;
                let tabs = self.desk.tabs(id);
                let at = if index <= 0 {
                    tabs.len() - 1
                } else {
                    index as usize - 1
                };
                if let Some(tab) = tabs.get(at) {
                    self.desk.focus(Some(*tab), reason::KEY);
                }
            }
            "lock" | "lock_active" => {
                let on = switch(of.get("action"))?.unwrap_or(!locked(self));
                let group = self.desk.win(id).and_then(|w| w.group);
                if let Some(group) = group.and_then(|n| self.desk.groups.get_mut(&n)) {
                    group.locked = on;
                }
            }
            "move_window" => {
                let forward = of.get("forward").bool() != Some(false);
                self.desk.move_tab(id, forward);
            }
            _ => return Err("there is no such dispatcher".into()),
        }
        Ok(())
    }

    fn dispatch_workspace(&mut self, name: &str, of: &Value) -> Result<(), String> {
        match name {
            "toggle_special" => {
                let name = match of {
                    Value::Map(_) => of.get("name").text(),
                    of => of.text(),
                };
                let name = name.filter(|name| !name.is_empty());
                self.desk
                    .toggle_special(name.as_deref().unwrap_or("special"));
            }
            "rename" => {
                let ws = self.workspace_from(of.get("workspace"));
                let ws = ws.ok_or("expected a table { workspace, name? }")?;
                let name = of.get("name").text();
                if let Ws::Num(n) = ws {
                    let shown = name.clone().unwrap_or_else(|| n.to_string());
                    match name {
                        Some(name) => self.desk.names.insert(n, name),
                        None => self.desk.names.remove(&n),
                    };
                    self.ipc.event("renameworkspace", &format!("{n},{shown}"));
                }
            }
            "move" => {
                let name = self.find_monitor(of.get("monitor"));
                let name = name.ok_or("expected a table, e.g. { monitor = \"DP-1\" }")?;
                let ws = match of.get("workspace") {
                    Value::Nil => self.desk.active_ws(),
                    ws => self.workspace_from(ws),
                };
                self.desk
                    .move_ws_to_monitor(&ws.ok_or("invalid workspace")?, &name);
            }
            "swap_monitors" => {
                let a = self.find_monitor(of.get("monitor1"));
                let b = self.find_monitor(of.get("monitor2"));
                let (Some(a), Some(b)) = (a, b) else {
                    return Err("expected a table { monitor1, monitor2 }".into());
                };
                self.desk.swap_monitors(&a, &b);
            }
            "change_id" => {
                let ws = self.workspace_from(of.get("workspace"));
                let id = of.get("id").int().filter(|id| *id > 0);
                let (Some(ws), Some(id)) = (ws, id) else {
                    return Err("expected a table { workspace, id }".into());
                };
                if !self.desk.renumber(&ws, id) {
                    return Err("that workspace is there already".into());
                }
            }
            _ => return Err("there is no such dispatcher".into()),
        }
        Ok(())
    }

    fn dispatch_cursor(&mut self, name: &str, of: &Value) -> Result<(), String> {
        match name {
            "move" => {
                let (Some(x), Some(y)) = (of.get("x").num(), of.get("y").num()) else {
                    return Err("expected a table { x, y }".into());
                };
                self.warp(x, y);
            }
            "move_to_corner" => {
                let rect = self
                    .desk
                    .win(self.target(of)?)
                    .map(|w| w.geo)
                    .unwrap_or_default();
                let corner = match of {
                    Value::Map(_) => of.get("corner"),
                    of => of,
                };
                let (x, y) = match corner.int() {
                    Some(0) => (rect.x, rect.bottom() - 1),
                    Some(1) => (rect.right() - 1, rect.bottom() - 1),
                    Some(2) => (rect.right() - 1, rect.y),
                    Some(3) => (rect.x, rect.y),
                    _ => return Err("Corner must be 0 - 3".into()),
                };
                self.warp(x.into(), y.into());
            }
            _ => return Err("there is no such dispatcher".into()),
        }
        Ok(())
    }

    /// Ends the program of a window that may not listen.
    pub(crate) fn kill_window(&mut self, id: WinId) {
        self.emit("window.kill", Some(crate::ipc::address(id)), &[]);
        let pid = self.desk.win(id).map_or(0, |w| w.pid);
        if let Err(problem) = signal(pid, 9) {
            tracing::warn!("a window could not be ended: {problem}");
        }
    }

    fn held_mods(&self) -> crate::config::Mods {
        let keyboard = self.seat.get_keyboard();
        keyboard
            .map(|k| crate::config::Mods::of(&k.modifier_state()))
            .unwrap_or_default()
    }

    /// The key that gives a symbol in the current layout.
    fn code_of(&mut self, key: Key) -> Option<Keycode> {
        let sym = match key {
            Key::Code(code) => return Some(Keycode::new(code)),
            Key::Sym(sym) => sym,
            _ => return None,
        };
        let keyboard = self.seat.get_keyboard()?;
        keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().ok()?;
            let layout = xkb.active_layout();
            let gives =
                |code: &Keycode| xkb.raw_syms_for_key_in_layout(*code, layout).contains(&sym);
            (8..256).map(Keycode::new).find(gives)
        })
    }

    /// Presses a key in a window with other modifiers than those held, whatever has the focus.
    fn send_key(
        &mut self,
        to: Option<WinId>,
        mods: crate::config::Mods,
        code: Keycode,
        states: &[bool],
    ) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let before = keyboard.current_focus();
        let focus = match to {
            Some(id) => self.windows.get(&id).and_then(|shell| shell.focus()),
            None => before.clone(),
        };
        if focus != before {
            keyboard.set_focus(self, focus, serial());
        }
        let held = keyboard.modifier_state();
        let with = mods.state();
        keyboard.set_modifier_state(with);
        let time = self.now().as_millis() as u32;
        for down in states {
            let state = if *down {
                KeyState::Pressed
            } else {
                KeyState::Released
            };
            keyboard.input_forward(self, code, state, serial(), time, true);
        }
        keyboard.set_modifier_state(held);
        if before.as_ref().is_none_or(IsAlive::alive) && keyboard.current_focus() != before {
            keyboard.set_focus(self, before, serial());
        }
    }

    fn send_button(&mut self, to: Option<WinId>, button: u32, states: &[bool]) {
        let back = self.pointer.current_location();
        if let Some(rect) = to.and_then(|id| self.desk.win(id)).map(|w| w.geo) {
            let (x, y) = rect.center();
            self.warp(x.into(), y.into());
        }
        let pointer = self.pointer.clone();
        for down in states {
            let state = if *down {
                smithay::backend::input::ButtonState::Pressed
            } else {
                smithay::backend::input::ButtonState::Released
            };
            let event = smithay::input::pointer::ButtonEvent {
                serial: serial(),
                time: self.now().as_millis() as u32,
                button,
                state,
            };
            pointer.button(self, &event);
            pointer.frame(self);
        }
        self.warp(back.x, back.y);
    }
}

/// A side that isn't given stays, which is no step or the place it has.
fn or_zero(value: &Value, relative: bool, own: i32) -> Value {
    if value.is_nil() {
        return if relative { 0.into() } else { own.into() };
    }
    value.clone()
}

/// `+a` adds a tag, `-a` takes it away and `a` does either.
pub(crate) fn apply_tag(tags: &mut Vec<String>, change: &str) {
    let (add, name) = match change.split_at_checked(1) {
        Some(("+", name)) => (Some(true), name),
        Some(("-", name)) => (Some(false), name),
        _ => (None, change),
    };
    let has = tags.iter().any(|tag| tag == name);
    match add.unwrap_or(!has) {
        true if !has => tags.push(name.into()),
        true => {}
        false => tags.retain(|tag| tag != name),
    }
}

/// The same from a rule, which has to come to the same end each time.
pub(crate) fn apply_tag_of_rule(tags: &mut Vec<String>, change: &str) {
    if change.starts_with(['+', '-']) {
        apply_tag(tags, change);
    } else {
        apply_tag(tags, &format!("+{change}"));
    }
}

fn signal(pid: i32, number: i32) -> Result<(), String> {
    use smithay::reexports::rustix::process::{Pid, Signal, kill_process};
    // Never 0 or less, which would mean many programs.
    let pid = Pid::from_raw(pid)
        .filter(|_| pid > 1)
        .ok_or("the window has no program")?;
    let signal = Signal::from_named_raw(number).ok_or("there is no such signal")?;
    kill_process(pid, signal).map_err(|problem| problem.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_added_taken_away_and_turned() {
        let mut tags = Vec::new();
        for change in ["+a", "+a", "b", "-c"] {
            apply_tag(&mut tags, change);
        }
        assert_eq!(tags, ["a", "b"]);
        apply_tag(&mut tags, "b");
        apply_tag(&mut tags, "-a");
        assert!(tags.is_empty());
    }

    #[test]
    fn actions_have_many_names() {
        assert_eq!(switch(&Value::Nil), Ok(None));
        assert_eq!(switch(&"unset".into()), Ok(Some(false)));
        assert!(switch(&"perhaps".into()).is_err());
        assert_eq!(direction(&"l".into()), Ok(Some(Dir::Left)));
        assert!(direction(&"in".into()).is_err());
    }
}
