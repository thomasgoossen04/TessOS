//! What the config and other programs can ask about the desktop.

use smithay::desktop::layer_map_for_output;

use crate::desk::{Full, Win, WinId, Ws};
use crate::ipc::address;
use crate::state::State;
use crate::value::{Value, map};

/// A number for workspaces without one, below zero as in Hyprland.
pub(crate) fn number(ws: &Ws) -> i32 {
    let sum = |name: &str| {
        let add = |sum: i32, byte: u8| (sum * 31 + i32::from(byte)) % 100_000;
        name.bytes().fold(7, add)
    };
    match ws {
        Ws::Num(n) => *n,
        Ws::Special(name) if name == "special" => -99,
        Ws::Special(name) => -200_000 - sum(name),
        Ws::Named(name) => -1337 - sum(name),
    }
}

pub(crate) fn full_number(full: Full) -> i32 {
    match full {
        Full::None => 0,
        Full::Maximized => 1,
        Full::Fullscreen => 2,
    }
}

fn point(x: impl Into<Value>, y: impl Into<Value>) -> Value {
    Value::Map(vec![("x".into(), x.into()), ("y".into(), y.into())])
}

impl State {
    fn is_hidden(&self, win: &Win) -> bool {
        !self.desk.is_tab_shown(win)
    }

    fn focus_order(&self, id: WinId) -> i32 {
        let at = self.desk.history.iter().position(|other| *other == id);
        at.map_or(-1, |at| at as i32)
    }

    /// A window as Lua sees it.
    pub(crate) fn window_info(&self, id: WinId) -> Value {
        let Some(win) = self.desk.win(id) else {
            return Value::Nil;
        };
        let monitor = self.desk.monitor_of(&win.ws).map(|m| m.name.clone());
        let monitor = monitor.map_or(Value::Nil, |name| self.monitor_info(&name));
        let told = win.told_full.unwrap_or(win.full);
        let group = win
            .group
            .and_then(|n| self.desk.groups.get(&n))
            .map(|group| {
                let members = group.wins.iter().map(|id| Value::from(address(*id)));
                map! {
                    "locked" => group.locked,
                    "denied" => win.alone,
                    "size" => group.wins.len() as i32,
                    "current_index" => group.shown as i32 + 1,
                    "current" => group.wins.get(group.shown).map(|id| address(*id)),
                    "members" => members.collect::<Vec<Value>>(),
                }
            });
        let shell = self.windows.get(&id);
        map! {
            "address" => address(id),
            "stable_id" => format!("{id:x}"),
            "class" => win.class.as_str(),
            "title" => win.title.as_str(),
            "initial_class" => win.initial_class.as_str(),
            "initial_title" => win.initial_title.as_str(),
            "at" => point(win.geo.x, win.geo.y),
            "size" => point(win.geo.w, win.geo.h),
            "workspace" => self.workspace_info(&win.ws),
            "monitor" => monitor,
            "floating" => win.floating,
            "pinned" => win.pinned,
            "pin_fullscreened" => false,
            "fullscreen" => full_number(win.full),
            "fullscreen_client" => full_number(told),
            "fullscreen_handler" => "default",
            "allowed_over_fullscreen" => self.desk.is_over_full(win),
            "mapped" => true,
            "visible" => self.desk.is_visible(win),
            "hidden" => self.is_hidden(win),
            "active" => self.desk.focused == Some(id),
            "accepts_input" => shell.is_none_or(|s| !s.no_focus),
            "urgent" => win.urgent,
            "group" => group,
            "tags" => self.tags_of(win).into_iter().map(Value::from).collect::<Vec<Value>>(),
            "pid" => win.pid,
            "xwayland" => win.x11,
            "layout" => self.desk.layout_of(&win.ws, &self.style()).name(),
            "focus_history_id" => self.focus_order(id),
            "inhibiting_idle" => self.inhibits_idle(id),
            "swallowing" => shell.and_then(|s| s.swallows).map(address),
            "tearing_hint" => false,
            "content_type" => self.content_of(id),
            "xdg_tag" => shell.map(|s| s.tag.0.clone()),
            "xdg_description" => shell.map(|s| s.tag.1.clone()),
        }
    }

    pub(crate) fn workspace_info(&self, ws: &Ws) -> Value {
        let windows = self.desk.windows_of(ws).count() as i32;
        let last = self.desk.last_window(ws);
        let full = self.desk.windows_of(ws).find(|w| w.full != Full::None);
        let visible = self.desk.is_shown(ws);
        map! {
            "id" => number(ws),
            "name" => self.desk.name_of(ws),
            "addressable_name" => ws.address(),
            "special" => ws.is_special(),
            "windows" => windows,
            "groups" => self.desk.groups_on(ws),
            "is_empty" => windows == 0,
            "active" => self.desk.active_ws().as_ref() == Some(ws),
            "visible" => visible,
            "is_persistent" => self.desk.rule(ws, |r| r.persistent.then_some(())).is_some(),
            "has_urgent" => self.desk.windows_of(ws).any(|w| w.urgent),
            "has_fullscreen" => full.is_some(),
            "fullscreen_mode" => full_number(full.map_or(Full::None, |w| w.full)),
            "fullscreen_window" => full.map(|w| address(w.id)),
            "last_window" => last.map(address),
            "monitor" => self.desk.monitor_of(ws).map(|m| m.name.clone()),
            "tiled_layout" => self.desk.layout_of(ws, &self.style()).name(),
        }
    }

    pub(crate) fn monitor_info(&self, name: &str) -> Value {
        let (Some(monitor), Some(at)) = (self.desk.monitor(name), self.screen(name)) else {
            return Value::Nil;
        };
        let screen = &self.screens[at];
        let output = &screen.output;
        let mode = output.current_mode().unwrap_or(smithay::output::Mode {
            size: (monitor.rect.w, monitor.rect.h).into(),
            refresh: 60_000,
        });
        let rate = f64::from(mode.refresh) / 1000.;
        let physical = output.physical_properties();
        let special = monitor
            .special
            .as_ref()
            .map(|name| Ws::Special(name.clone()));
        let sides = monitor.reserved;
        let mirrors = self.screens.iter().filter(|s| s.mirror == name);
        map! {
            "id" => monitor.id,
            "name" => name,
            "description" => self.head(name).map(|h| h.description()),
            "enabled" => true,
            "x" => monitor.rect.x,
            "y" => monitor.rect.y,
            "position" => point(monitor.rect.x, monitor.rect.y),
            "width" => mode.size.w,
            "height" => mode.size.h,
            "size" => point(mode.size.w, mode.size.h),
            "physical_width" => physical.size.w,
            "physical_height" => physical.size.h,
            "refresh_rate" => rate,
            "scale" => output.current_scale().fractional_scale(),
            "transform" => transform_number(output.current_transform()),
            "reserved" => map! {
                "left" => sides.left, "top" => sides.top, "right" => sides.right, "bottom" => sides.bottom,
            },
            "focused" => self.desk.focused_monitor == name,
            "dpms_status" => !screen.asleep,
            "vrr_active" => self.backend.is_vrr(name),
            "is_mirror" => false,
            "mirrors" => mirrors.map(|s| s.output.name().into()).collect::<Vec<Value>>(),
            "cm" => "srgb",
            "serial" => self.head(name).map(|h| h.serial),
            "mode" => format!("{}x{}@{rate:.2}", mode.size.w, mode.size.h),
            "available_modes" => self.mode_names(name),
            "active_workspace" => self.short_workspace(&monitor.active),
            "active_special_workspace" => special.map(|ws| self.short_workspace(&ws)),
        }
    }

    /// A workspace without its monitor, which has it.
    fn short_workspace(&self, ws: &Ws) -> Value {
        map! {
            "id" => number(ws),
            "name" => self.desk.name_of(ws),
            "addressable_name" => ws.address(),
            "special" => ws.is_special(),
        }
    }

    pub(crate) fn head(&self, name: &str) -> Option<crate::backend::Head> {
        self.backend
            .heads()
            .into_iter()
            .find(|head| head.name == name)
    }

    pub(crate) fn mode_names(&self, name: &str) -> Vec<Value> {
        let head = self.head(name).unwrap_or_default();
        let text = |m: &crate::backend::Mode| {
            Value::from(format!(
                "{}x{}@{:.2}Hz",
                m.w,
                m.h,
                f64::from(m.rate) / 1000.
            ))
        };
        head.modes.iter().map(text).collect()
    }

    pub(crate) fn layer_info(&self, at: usize) -> Value {
        let layer = &self.layers[at];
        let name = layer.output.name();
        let corner = self
            .desk
            .monitor(&name)
            .map(|m| (m.rect.x, m.rect.y))
            .unwrap_or_default();
        let place = layer_map_for_output(&layer.output).layer_geometry(&layer.surface);
        let place = place.unwrap_or_default();
        map! {
            "address" => format!("0x{:x}", layer.number),
            "x" => corner.0 + place.loc.x,
            "y" => corner.1 + place.loc.y,
            "w" => place.size.w,
            "h" => place.size.h,
            "namespace" => layer.surface.namespace(),
            "monitor" => name,
            "mapped" => layer.mapped,
            "layer" => layer.surface.layer() as i32,
            "keyboard_interactivity" => layer.surface.cached_state().keyboard_interactivity as i32,
            "above_fullscreen" => layer.surface.layer() as i32 == 3,
            "pid" => self.pid_of(layer.surface.wl_surface()),
        }
    }

    /// Answers what a function of `hl` asks.
    pub(crate) fn query(&mut self, name: &str, of: &Value) -> Result<Value, String> {
        let active = |state: &State| -> Option<String> {
            match of {
                Value::Nil => state.desk.here().map(|m| m.name.clone()),
                of => state.find_monitor(of),
            }
        };
        let monitor = |state: &State, name: Option<String>| {
            name.map_or(Value::Nil, |name| state.monitor_info(&name))
        };
        Ok(match name {
            "window" => match self
                .window_from(&format!("address:{}", of.text().unwrap_or_default()).into())
            {
                Some(id) => self.window_info(id),
                None => self.closed_info(of.str().unwrap_or_default()),
            },
            "active_window" => self.desk.focused.map(address).into(),
            "find_window" => self
                .find_window(&of.text().unwrap_or_default())
                .map(address)
                .into(),
            "windows" => {
                let ws = of.get("workspace");
                let ws = if ws.is_nil() {
                    None
                } else {
                    Some(
                        self.workspace_from(ws)
                            .ok_or("there is no such workspace")?,
                    )
                };
                let on = of.get("monitor");
                let on = if on.is_nil() {
                    None
                } else {
                    self.find_monitor(on)
                };
                let text = |name: &str, own: &str| {
                    let wanted = of.get(name).text();
                    wanted.is_none_or(|wanted| {
                        crate::pattern::Pattern::new(&wanted).is_ok_and(|p| p.matches(own))
                    })
                };
                let tag = of.get("tag").text();
                let fits = |w: &&Win| {
                    ws.as_ref().is_none_or(|ws| w.ws == *ws)
                        && on.as_ref().is_none_or(|on| {
                            self.desk.monitor_of(&w.ws).is_some_and(|m| m.name == *on)
                        })
                        && of.get("floating").bool().is_none_or(|on| w.floating == on)
                        && of.get("mapped").bool() != Some(false)
                        && text("class", &w.class)
                        && text("title", &w.title)
                        && tag.as_ref().is_none_or(|tag| self.tags_of(w).contains(tag))
                };
                let all = self.desk.wins.iter().filter(fits);
                all.map(|w| address(w.id).into())
                    .collect::<Vec<Value>>()
                    .into()
            }
            "get_cursor_pos" => {
                let at = self.pointer.current_location();
                point(at.x, at.y)
            }
            "get_workspaces" => {
                let all = self.desk.homes.keys();
                all.map(|ws| self.workspace_info(ws))
                    .collect::<Vec<Value>>()
                    .into()
            }
            "get_workspace" => match self.workspace_from(of) {
                Some(ws) if self.desk.homes.contains_key(&ws) => self.workspace_info(&ws),
                _ => Value::Nil,
            },
            "get_active_workspace" => {
                let ws = active(self).and_then(|m| Some(self.desk.monitor(&m)?.active.clone()));
                ws.map_or(Value::Nil, |ws| self.workspace_info(&ws))
            }
            "get_active_special_workspace" => {
                let ws = active(self).and_then(|m| self.desk.monitor(&m)?.special.clone());
                ws.map_or(Value::Nil, |name| self.workspace_info(&Ws::Special(name)))
            }
            "get_last_workspace" => {
                let ws = active(self).and_then(|m| self.desk.monitor(&m)?.last.clone());
                ws.map_or(Value::Nil, |ws| self.workspace_info(&ws))
            }
            "get_monitors" => {
                let all = self
                    .desk
                    .monitors
                    .iter()
                    .map(|m| self.monitor_info(&m.name));
                all.collect::<Vec<Value>>().into()
            }
            "get_active_monitor" => monitor(self, self.desk.here().map(|m| m.name.clone())),
            "get_monitor" => monitor(self, self.find_monitor(of)),
            "get_monitor_at" | "get_monitor_at_cursor" => {
                let at = self.pointer.current_location();
                let x = of.get("x").num().unwrap_or(at.x);
                let y = of.get("y").num().unwrap_or(at.y);
                monitor(self, self.desk.monitor_at(x, y).map(|m| m.name.clone()))
            }
            "get_layers" => {
                let (on, space) = (of.get("monitor"), of.get("namespace").text());
                let on = if on.is_nil() {
                    None
                } else {
                    self.find_monitor(on)
                };
                let all = (0..self.layers.len()).filter(|at| {
                    let layer = &self.layers[*at];
                    on.as_ref().is_none_or(|on| layer.output.name() == *on)
                        && space
                            .as_ref()
                            .is_none_or(|space| layer.surface.namespace() == space)
                });
                all.map(|at| self.layer_info(at))
                    .collect::<Vec<Value>>()
                    .into()
            }
            "get_devices" => self.device_list().into(),
            "get_current_submap" => self.submap.as_str().into(),
            "get_loaded_plugins" => {
                let own = map! {
                    "name" => "tess-titlebars", "author" => "TessOS", "version" => env!("CARGO_PKG_VERSION"),
                };
                (if self.config.titlebars {
                    vec![own]
                } else {
                    Vec::new()
                })
                .into()
            }
            "get_bind" => {
                let id = of.int().map(i64::from);
                let bind = self.config.binds.iter().find(|b| Some(b.id) == id);
                bind.map_or(Value::Nil, bind_info)
            }
            "is_key_down" => match crate::config::parse_key(&of.text().unwrap_or_default())? {
                crate::config::Key::Sym(sym) => self.is_down(sym).into(),
                crate::config::Key::Code(code) => {
                    let keyboard = self.seat.get_keyboard();
                    let down = keyboard.map(|k| k.pressed_keys()).unwrap_or_default();
                    down.iter().any(|key| key.raw() == code).into()
                }
                _ => false.into(),
            },
            "version" => crate::ipc::VERSION.into(),
            _ => return Err(format!("{name} is not something this compositor has")),
        })
    }
}

pub(crate) fn transform_number(transform: smithay::utils::Transform) -> i32 {
    use smithay::utils::Transform;
    match transform {
        Transform::Normal => 0,
        Transform::_90 => 1,
        Transform::_180 => 2,
        Transform::_270 => 3,
        Transform::Flipped => 4,
        Transform::Flipped90 => 5,
        Transform::Flipped180 => 6,
        Transform::Flipped270 => 7,
    }
}

/// A shortcut as Lua sees it.
fn bind_info(bind: &crate::config::Bind) -> Value {
    use crate::config::{Action, Key};
    let (handler, arg) = match &bind.action {
        Action::Run(id) => ("__lua", id.to_string()),
        Action::Dispatch(name, of) => (name.as_str(), of.text().unwrap_or_default()),
    };
    let devices = bind.devices.clone();
    let inclusive = devices.as_ref().is_none_or(|(only, _)| *only);
    let devices = devices.map(|(_, names)| names).unwrap_or_default();
    map! {
        "enabled" => bind.enabled,
        "display_key" => bind.keys.as_str(),
        "key" => bind.keys.rsplit('+').next().unwrap_or_default().trim(),
        "keycode" => if let Key::Code(code) = bind.key { code as i32 } else { 0 },
        "modmask" => bind.mods.mask(),
        "handler" => handler,
        "arg" => arg,
        "submap" => bind.submap.as_str(),
        "submap_universal" => bind.in_all_submaps,
        "description" => bind.description.as_str(),
        "has_description" => !bind.description.is_empty(),
        "locked" => bind.locked,
        "mouse" => bind.mouse,
        "release" => bind.release,
        "repeating" => bind.repeating,
        "long_press" => bind.long_press,
        "click" => bind.click,
        "drag" => bind.drag,
        "non_consuming" => bind.non_consuming,
        "auto_consuming" => false,
        "transparent" => bind.transparent,
        "ignore_mods" => bind.ignore_mods,
        "dont_inhibit" => bind.dont_inhibit,
        "catchall" => false,
        "allow_input_capture" => false,
        "device_inclusive" => inclusive,
        "devices" => devices.into_iter().map(Value::from).collect::<Vec<Value>>(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_without_a_number_get_one_below_zero() {
        assert_eq!(number(&Ws::Num(4)), 4);
        assert_eq!(number(&Ws::Special("special".into())), -99);
        assert!(number(&Ws::Special("magic".into())) < -99);
        assert!(number(&Ws::Named("web".into())) <= -1337);
        assert_ne!(
            number(&Ws::Named("a".into())),
            number(&Ws::Named("b".into()))
        );
    }
}
