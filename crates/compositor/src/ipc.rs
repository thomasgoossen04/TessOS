//! Hyprland's two sockets: requests as `hyprctl` sends them, and a line for each event.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction};

use crate::config::{Action, Bind, Key};
use crate::desk::{Full, Win, WinId, Ws};
use crate::query::{full_number, number};
use crate::state::State;
use crate::value::{Value, map};

/// The version of Hyprland whose config and requests these are.
pub(crate) const VERSION: &str = "0.57.2";

pub(crate) fn address(id: WinId) -> String {
    format!("0x{id:x}")
}

#[derive(Default)]
pub(crate) struct Ipc {
    signature: String,
    folder: Option<PathBuf>,
    listeners: Vec<UnixStream>,
}

impl Drop for Ipc {
    fn drop(&mut self) {
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

impl Ipc {
    pub(crate) fn signature(&self) -> &str {
        &self.signature
    }

    /// Passes on what happened.
    pub(crate) fn event(&mut self, name: &str, data: &str) {
        if self.listeners.is_empty() {
            return;
        }
        let data = data.replace('\n', " ");
        let line = format!("{name}>>{data}\n");
        // One that doesn't read what it asked for is let go of.
        self.listeners
            .retain_mut(|to| to.write_all(line.as_bytes()).is_ok());
    }
}

type Problem = Box<dyn std::error::Error>;

impl State {
    /// Opens the sockets, which name the Wayland one.
    pub(crate) fn open_ipc(&mut self) -> Result<(), Problem> {
        let base = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR isn't set")?;
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let pid = std::process::id();
        let signature = format!("tess-compositor_{time}_{pid}");
        let folder = PathBuf::from(base).join("hypr").join(&signature);
        std::fs::DirBuilder::new().recursive(true).create(&folder)?;
        std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        self.ipc.signature = signature;
        self.ipc.folder = Some(folder.clone());
        std::fs::write(
            folder.join("hyprland.lock"),
            format!("{pid}\n{}\n", self.names.wayland),
        )?;

        let requests = UnixListener::bind(folder.join(".socket.sock"))?;
        requests.set_nonblocking(true)?;
        let source = Generic::new(requests, Interest::READ, Mode::Level);
        self.handle.insert_source(source, |_, socket, state| {
            while let Ok((stream, _)) = socket.accept() {
                state.hear(stream);
            }
            Ok(PostAction::Continue)
        })?;
        let events = UnixListener::bind(folder.join(".socket2.sock"))?;
        events.set_nonblocking(true)?;
        let source = Generic::new(events, Interest::READ, Mode::Level);
        self.handle.insert_source(source, |_, socket, state| {
            while let Ok((stream, _)) = socket.accept() {
                if stream.set_nonblocking(true).is_ok() {
                    state.ipc.listeners.push(stream);
                }
            }
            Ok(PostAction::Continue)
        })?;
        Ok(())
    }

    /// Waits for the request of a program that connected.
    fn hear(&mut self, stream: UnixStream) {
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let source = Generic::new(stream, Interest::READ, Mode::Level);
        let mut request = Vec::new();
        let waiting = self.handle.insert_source(source, move |_, stream, state| {
            let mut part = [0; 8192];
            let mut stream: &UnixStream = stream;
            loop {
                match stream.read(&mut part) {
                    Ok(0) => break,
                    Ok(n) => {
                        request.extend_from_slice(&part[..n]);
                        if n < part.len() {
                            break;
                        }
                    }
                    Err(problem) if problem.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => return Ok(PostAction::Remove),
                }
                if request.len() > 1 << 22 {
                    return Ok(PostAction::Remove);
                }
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let answer = state.answer(&text);
            // It only has to take its answer, and a moment is enough for that.
            let ready = stream.set_nonblocking(false).is_ok()
                && stream
                    .set_write_timeout(Some(Duration::from_millis(200)))
                    .is_ok();
            if ready {
                let _ = stream.write_all(answer.as_bytes());
            }
            Ok(PostAction::Remove)
        });
        if let Err(problem) = waiting {
            tracing::warn!("a request can't be heard: {problem}");
        }
    }

    fn answer(&mut self, request: &str) -> String {
        let request = request.trim_end_matches(['\0', '\n']);
        if let Some(batch) = request.strip_prefix("[[BATCH]]") {
            let answers = split_batch(batch)
                .into_iter()
                .map(|one| self.answer_one(one.trim()));
            return answers.collect::<Vec<String>>().join("\n\n\n");
        }
        self.answer_one(request)
    }

    fn answer_one(&mut self, request: &str) -> String {
        // `j/clients`: letters before the slash say how to answer.
        let (flags, request) = match request.split_once('/') {
            Some((flags, rest)) if flags.chars().all(|c| "jraci".contains(c)) => (flags, rest),
            _ => ("", request),
        };
        let json = flags.contains('j');
        let (command, rest) = request.split_once(' ').unwrap_or((request, ""));
        let answer = self.request(command, rest.trim(), json);
        if flags.contains('r') {
            self.apply_config_again();
        }
        match answer {
            Ok(answer) => answer,
            Err(problem) => problem,
        }
    }

    fn request(&mut self, command: &str, rest: &str, json: bool) -> Result<String, String> {
        let done = |()| "ok".to_owned();
        let show = |value: Value, text: &dyn Fn(&Value) -> String| {
            if json { value.json() } else { text(&value) }
        };
        Ok(match command {
            "monitors" => {
                let all = Value::List(self.monitors_json(rest == "all"));
                show(all, &|all| all.items().iter().map(monitor_text).collect())
            }
            "workspaces" => {
                let all = self.desk.homes.keys().map(|ws| self.workspace_json(ws));
                let all = Value::List(all.collect());
                show(all, &|all| all.items().iter().map(workspace_text).collect())
            }
            "activeworkspace" => {
                let ws = self
                    .desk
                    .here()
                    .map(|m| m.active.clone())
                    .ok_or("no monitor")?;
                show(self.workspace_json(&ws), &workspace_text)
            }
            "clients" => {
                let all = self.desk.wins.iter().map(|w| self.window_json(w)).collect();
                show(Value::List(all), &|all| {
                    all.items().iter().map(window_text).collect()
                })
            }
            "activewindow" => match self.desk.focused.and_then(|id| self.desk.win(id)) {
                Some(win) => show(self.window_json(win), &window_text),
                None if json => "{}".into(),
                None => "Invalid".into(),
            },
            "layers" => self.layers_text(json),
            "devices" => self.devices_text(json),
            "binds" => {
                let all = self.config.binds.iter().map(bind_json).collect();
                show(Value::List(all), &|all| {
                    all.items().iter().map(|bind| lines("bind", bind)).collect()
                })
            }
            "workspacerules" => {
                let rules = self.config.workspaces.iter().map(|rule| {
                    map! {
                        "workspaceString" => rule.selector.as_str(),
                        "enabled" => true,
                        "monitor" => rule.monitor.clone(),
                        "default" => rule.default,
                        "persistent" => rule.persistent,
                    }
                });
                show(Value::List(rules.collect()), &|all| {
                    let title = |rule: &Value| {
                        format!(
                            "Workspace rule {}:",
                            rule.get("workspaceString").text().unwrap_or_default()
                        )
                    };
                    all.items()
                        .iter()
                        .map(|rule| lines(&title(rule), rule))
                        .collect()
                })
            }
            "locked" => show(map! { "locked" => self.lock.on }, &|of| {
                plain(of.get("locked"))
            }),
            "descriptions" => {
                let all = crate::options::about().map(|about| self.config.about(&about));
                let all: Vec<Value> = all.collect();
                Value::List(all).json()
            }
            "cursorpos" => {
                let at = self.pointer.current_location();
                let (x, y) = (at.x as i32, at.y as i32);
                show(map! { "x" => x, "y" => y }, &|_| format!("{x}, {y}"))
            }
            "getoption" => {
                let of = self.config.describe(rest).ok_or("no such option")?;
                show(of, &|of| {
                    let members = of.members().iter().filter(|(name, _)| name != "option");
                    let line =
                        |(name, value): &(String, Value)| format!("{name}: {}\n", plain(value));
                    members.map(line).collect()
                })
            }
            "getprop" => {
                let (window, prop) = rest.split_once(' ').ok_or("not enough args")?;
                let id = self.find_window(window).ok_or("window not found")?;
                let win = self.desk.win(id).ok_or("window not found")?;
                let value = self.effects_of(win).get(prop).clone();
                if value.is_nil() {
                    return Err("prop not found".into());
                }
                show(map! { prop => value }, &|of| plain(of.get(prop)))
            }
            "setprop" => {
                let mut words = rest.splitn(3, ' ');
                let (window, prop) = (words.next().unwrap_or(""), words.next());
                let (prop, value) = prop.zip(words.next()).ok_or("not enough args")?;
                let id = self.find_window(window).ok_or("window not found")?;
                self.set_prop(id, prop, value.into());
                "ok".into()
            }
            "eval" => {
                let lua = self.lua.clone();
                lua.run(self, rest, "eval")
                    .map(|_| "ok".to_owned())
                    .map_err(|p| format!("error: {p}"))?
            }
            "dispatch" => {
                let lua = self.lua.clone();
                let code = format!("return hl.dispatch({rest})");
                lua.run(self, &code, "dispatch")
                    .map(|_| "ok".to_owned())
                    .map_err(|p| format!("error: {p}"))?
            }
            "keyword" => {
                return Err("keyword can't work with non-legacy parsers. Use eval.".into());
            }
            "reload" => {
                if rest != "config-only" {
                    self.gone_monitors();
                }
                self.reload_soon = true;
                "ok".into()
            }
            "configerrors" => {
                let errors = &self.config.errors;
                if json {
                    let all: Vec<Value> = errors.iter().map(|e| e.as_str().into()).collect();
                    Value::List(all).json()
                } else if errors.is_empty() {
                    "no errors".into()
                } else {
                    errors.join("\n")
                }
            }
            "plugin" => {
                let (what, path) = rest.split_once(' ').unwrap_or((rest, ""));
                match what {
                    "load" | "unload" => self.set_plugin(path, what == "load").map(done)?,
                    _ => {
                        let all = self.query("get_loaded_plugins", &Value::Nil)?;
                        show(all, &|all| match all.items() {
                            [] => "no plugins loaded".into(),
                            all => all.iter().map(|p| lines("Plugin", p)).collect(),
                        })
                    }
                }
            }
            "output" => self.change_output(rest).map(done)?,
            "setcursor" => {
                let (theme, size) = rest.rsplit_once(' ').ok_or("not enough args")?;
                let size: i32 = size.parse().map_err(|_| "size not int")?;
                self.set_cursor_theme(theme, size);
                "ok".into()
            }
            "switchxkblayout" => {
                let (_, to) = rest.rsplit_once(' ').ok_or("not enough args")?;
                self.switch_layout(to).map(done)?
            }
            "kill" => {
                self.kill_mode = true;
                self.redraw_pointer();
                "ok".into()
            }
            "notify" => {
                let mut words = rest.splitn(4, ' ');
                let mut next = || words.next().unwrap_or("").to_owned();
                let (icon, time, color, text) = (next(), next(), next(), next());
                let time: i32 = time.parse().map_err(|_| "invalid arg 2")?;
                let of =
                    map! { "icon" => icon, "timeout" => time, "color" => color, "text" => text };
                self.notify(&of);
                "ok".into()
            }
            "dismissnotify" => {
                self.dismiss_last(rest.parse().ok());
                "ok".into()
            }
            "seterror" => {
                let (color, text) = rest.split_once(' ').unwrap_or((rest, ""));
                let color = crate::config::parse_color(&color.into());
                self.set_error(
                    color
                        .filter(|_| !text.is_empty())
                        .map(|c| (text.to_owned(), c)),
                );
                "ok".into()
            }
            "decorations" => {
                let window = self.find_window(rest).and_then(|id| self.desk.win(id));
                let Some(win) = window else {
                    return Err("none".into());
                };
                let sides = self.desk.frame_sides(win, &self.style(), win.floating);
                let mut names = Vec::new();
                if win.floating && sides.top > sides.bottom {
                    names.push("tess-titlebar");
                }
                if win.group.is_some() {
                    names.push("GroupBar");
                }
                names.push("Border");
                if json {
                    let one = |name: &str| map! { "decorationName" => name, "priority" => 0 };
                    Value::List(names.into_iter().map(one).collect()).json()
                } else {
                    names.join("\n")
                }
            }
            "animations" => {
                let one = |(name, motion): (&String, &crate::anim::Motion)| {
                    map! {
                        "name" => name.as_str(), "overridden" => true, "bezier" => motion.bezier.as_str(),
                        "enabled" => motion.enabled, "speed" => motion.speed, "style" => motion.style.as_str(),
                    }
                };
                let leaves: Vec<Value> = self.config.motions.leaves.iter().map(one).collect();
                let curves = self.config.motions.curves.keys();
                let curves: Vec<Value> = curves
                    .map(|name| map! { "name" => name.as_str() })
                    .collect();
                show(Value::List(vec![leaves.into(), curves.into()]), &|all| {
                    let leaves = all.items().first().map(Value::items).unwrap_or_default();
                    leaves.iter().map(|leaf| lines("animation", leaf)).collect()
                })
            }
            "layouts" => {
                let mut names: Vec<String> = ["dwindle", "master", "scrolling", "monocle"]
                    .map(Into::into)
                    .into();
                names.extend(self.layouts.iter().map(|name| format!("lua:{name}")));
                if json {
                    Value::List(names.into_iter().map(Value::from).collect()).json()
                } else {
                    names.join("\n")
                }
            }
            "instances" => {
                let own = map! {
                    "instance" => self.ipc.signature(), "time" => 0,
                    "pid" => std::process::id() as i32, "wl_socket" => self.names.wayland.as_str(),
                };
                show(Value::List(vec![own]), &|all| {
                    all.items()
                        .iter()
                        .map(|one| lines("instance", one))
                        .collect()
                })
            }
            "submap" => {
                let name = if self.submap.is_empty() {
                    "default"
                } else {
                    &self.submap
                };
                name.to_owned()
            }
            "splash" => "TessOS".into(),
            "status" => {
                let backend = if self.backend.is_headless() {
                    "headless"
                } else {
                    "drm"
                };
                show(
                    map! { "configProvider" => "lua", "backend" => backend },
                    &|of| lines("", of),
                )
            }
            "version" => {
                let own = env!("CARGO_PKG_VERSION");
                let of = map! {
                    "branch" => "tess-compositor", "commit" => own, "version" => VERSION, "dirty" => false,
                    "commit_message" => "", "commit_date" => "", "tag" => format!("v{VERSION}"),
                    "commits" => "0", "flags" => Vec::<Value>::new(),
                };
                show(of, &|_| {
                    format!(
                        "Hyprland {VERSION} as tess-compositor {own} runs its config\nTag: v{VERSION}\n"
                    )
                })
            }
            "globalshortcuts" => {
                let all = self.extras.shortcuts.iter();
                if json {
                    let own = |g: &crate::extras::Global| {
                        map! { "name" => g.name.clone(), "description" => g.description.clone() }
                    };
                    return Ok(Value::List(all.map(own).collect()).json());
                }
                let all: String = all
                    .map(|g| format!("{} -> {}\n", g.name, g.description))
                    .collect();
                if all.is_empty() { "none".into() } else { all }
            }
            "systeminfo" => {
                let card = self.gfx.node.map(|n| n.to_string()).unwrap_or_default();
                format!(
                    "tess-compositor {} (Hyprland {VERSION})\ngraphics card: {card}\nscreens: {}\n",
                    env!("CARGO_PKG_VERSION"),
                    self.screens.len()
                )
            }
            "rollinglog" => "the log goes to the standard error output".into(),
            _ => return Err("unknown request".into()),
        })
    }

    /// Takes monitor settings of programs back, so that those of the config count again.
    fn gone_monitors(&mut self) {
        self.monitor_rules.clear();
    }

    fn apply_config_again(&mut self) {
        self.stale = true;
        self.redraw();
    }

    fn change_output(&mut self, rest: &str) -> Result<(), String> {
        let words: Vec<&str> = rest.split_whitespace().collect();
        match words[..] {
            ["create", _] | ["create", _, _] => {
                let name = words.get(2).copied();
                if name.is_some_and(|name| self.head(name).is_some()) {
                    return Err("Name already taken".into());
                }
                self.backend.add_virtual(name, (1920, 1080));
            }
            ["remove", name] => {
                if !self.backend.remove_virtual(name) {
                    return Err("output not found".into());
                }
            }
            _ => return Err("not enough args".into()),
        }
        self.apply_monitors();
        Ok(())
    }

    fn short_json(&self, ws: Option<&Ws>) -> Value {
        ws.map_or_else(
            || map! { "id" => 0, "name" => "" },
            |ws| {
                map! {
                    "address" => ws.address(), "id" => number(ws), "type" => ws.kind(),
                    "name" => self.desk.name_of(ws),
                }
            },
        )
    }

    pub(crate) fn window_json(&self, win: &Win) -> Value {
        let id = win.id;
        let monitor = self.desk.monitor_of(&win.ws).map_or(-1, |m| m.id);
        let shell = self.windows.get(&id);
        let told = win.told_full.unwrap_or(win.full);
        let tabs = if win.group.is_some() {
            self.desk.tabs(id)
        } else {
            Vec::new()
        };
        let order = self.desk.history.iter().position(|other| *other == id);
        let tags = self
            .tags_of(win)
            .into_iter()
            .map(Value::from)
            .collect::<Vec<Value>>();
        map! {
            "address" => address(id),
            "mapped" => true,
            "hidden" => !self.desk.is_tab_shown(win),
            "visible" => self.desk.is_visible(win),
            "acceptsInput" => shell.is_none_or(|s| !s.no_focus),
            "at" => vec![Value::from(win.geo.x), win.geo.y.into()],
            "size" => vec![Value::from(win.geo.w), win.geo.h.into()],
            "workspace" => self.short_json(Some(&win.ws)),
            "floating" => win.floating,
            "monitor" => monitor,
            "class" => win.class.as_str(),
            "title" => win.title.as_str(),
            "initialClass" => win.initial_class.as_str(),
            "initialTitle" => win.initial_title.as_str(),
            "pid" => win.pid,
            "xwayland" => win.x11,
            "pinned" => win.pinned,
            "pinFullscreened" => false,
            "fullscreen" => full_number(win.full),
            "fullscreenClient" => full_number(told),
            "fullscreenHandler" => "default",
            "allowedOverFullscreen" => self.desk.is_over_full(win),
            "grouped" => tabs.into_iter().map(|id| address(id).into()).collect::<Vec<Value>>(),
            "tags" => tags,
            "swallowing" => shell.and_then(|s| s.swallows).map_or("0x0".into(), address),
            "focusHistoryID" => order.map_or(-1, |at| at as i32),
            "inhibitingIdle" => self.inhibits_idle(id),
            "xdgTag" => shell.map_or("", |s| &s.tag.0),
            "xdgDescription" => shell.map_or("", |s| &s.tag.1),
            "contentType" => self.content_of(id),
            "tearingHint" => false,
            "stableId" => format!("{id:x}"),
            // What ext_foreign_toplevel_list_v1 calls it, which is stableId in Hyprland.
            "toplevel" => shell.map_or_else(String::new, |s| s.listed.identifier()),
        }
    }

    fn workspace_json(&self, ws: &Ws) -> Value {
        let monitor = self.desk.monitor_of(ws);
        let last = self.desk.last_window(ws).and_then(|id| self.desk.win(id));
        let full = self.desk.windows_of(ws).any(|w| w.full != Full::None);
        map! {
            "address" => ws.address(),
            "id" => number(ws),
            "type" => ws.kind(),
            "name" => self.desk.name_of(ws),
            "monitor" => monitor.map_or("?", |m| &m.name),
            "monitorID" => monitor.map(|m| m.id),
            "windows" => self.desk.windows_of(ws).count() as i32,
            "hasfullscreen" => full,
            "lastwindow" => last.map_or("0x0".into(), |w| address(w.id)),
            "lastwindowtitle" => last.map_or("", |w| &w.title),
            "ispersistent" => self.desk.rule(ws, |r| r.persistent.then_some(())).is_some(),
            "tiledLayout" => self.desk.layout_of(ws, &self.style()).name(),
        }
    }

    /// The monitors that are on. `all` adds those that are off and those that mirror another.
    fn monitors_json(&self, all: bool) -> Vec<Value> {
        let mut heads = self.backend.heads();
        let order = |name: &str| self.desk.monitor(name).map_or(i32::MAX, |m| m.id);
        heads.sort_by_key(|head| order(&head.name));
        let mut found = Vec::new();
        for head in heads {
            let name = &head.name;
            let screen = self.screen(name).map(|at| &self.screens[at]);
            let monitor = self.desk.monitor(name);
            if monitor.is_none() && !all {
                continue;
            }
            let output = screen.map(|s| &s.output);
            let mode = output.and_then(|o| o.current_mode());
            let size = mode.map(|m| (m.size.w, m.size.h)).unwrap_or_default();
            let place = output.map(|o| o.current_location()).unwrap_or_default();
            let sides = monitor.map(|m| m.reserved).unwrap_or_default();
            let special = monitor.and_then(|m| m.special.clone()).map(Ws::Special);
            let mirror = screen.map_or("", |s| &s.mirror);
            let reserved = [sides.left, sides.top, sides.right, sides.bottom];
            found.push(map! {
                "id" => monitor.map_or(-1, |m| m.id),
                "name" => name.as_str(),
                "description" => head.description(),
                "make" => head.make.as_str(),
                "model" => head.model.as_str(),
                "serial" => head.serial.as_str(),
                "width" => size.0,
                "height" => size.1,
                "physicalWidth" => head.physical.0,
                "physicalHeight" => head.physical.1,
                "refreshRate" => mode.map_or(0., |m| f64::from(m.refresh) / 1000.),
                "x" => place.x,
                "y" => place.y,
                "activeWorkspace" => self.short_json(monitor.map(|m| &m.active)),
                "specialWorkspace" => self.short_json(special.as_ref()),
                "reserved" => reserved.map(Value::from).to_vec(),
                "scale" => output.map_or(1., |o| o.current_scale().fractional_scale()),
                "transform" => output.map_or(0, |o| crate::query::transform_number(o.current_transform())),
                "focused" => self.desk.focused_monitor == *name,
                "dpmsStatus" => screen.is_some_and(|s| !s.asleep),
                "vrr" => self.backend.is_vrr(name),
                "solitary" => "0",
                "activelyTearing" => false,
                "directScanoutTo" => "0",
                "disabled" => screen.is_none(),
                "currentFormat" => "XRGB8888",
                "mirrorOf" => if mirror.is_empty() { "none" } else { mirror },
                "availableModes" => self.mode_names(name),
                "colorManagementPreset" => "srgb",
                "sdrBrightness" => 1.,
                "sdrSaturation" => 1.,
            });
        }
        found
    }

    fn layers_text(&self, json: bool) -> String {
        let names = ["background", "bottom", "top", "overlay"];
        let mut all = Vec::new();
        let mut text = String::new();
        for screen in &self.screens {
            let name = screen.output.name();
            text += &format!("Monitor {name}:\n");
            let mut levels = Vec::new();
            for (level, title) in names.iter().enumerate() {
                text += &format!("\tLayer level {level} ({title}):\n");
                let own = self.layers.iter().enumerate().filter(|(_, l)| {
                    l.mapped && l.output.name() == name && l.surface.layer() as usize == level
                });
                let mut found = Vec::new();
                for (at, layer) in own {
                    let info = self.layer_info(at);
                    let of = |key: &str| info.get(key).clone();
                    let number = |key: &str| of(key).int().unwrap_or(0);
                    text += &format!(
                        "\t\tLayer {:x}: xywh: {} {} {} {}, a: 1, namespace: {}, pid: {}\n",
                        layer.number,
                        number("x"),
                        number("y"),
                        number("w"),
                        number("h"),
                        layer.surface.namespace(),
                        number("pid")
                    );
                    found.push(map! {
                        "address" => of("address"), "x" => of("x"), "y" => of("y"), "w" => of("w"),
                        "h" => of("h"), "alpha" => layer.alpha.goal(), "namespace" => of("namespace"),
                        "pid" => of("pid"),
                    });
                }
                levels.push((level.to_string(), Value::List(found)));
            }
            text.push('\n');
            all.push((name, map! { "levels" => Value::Map(levels) }));
        }
        if json { Value::Map(all).json() } else { text }
    }

    fn devices_text(&self, json: bool) -> String {
        let all = self.device_list();
        let of = |kind: &str| -> Vec<&Value> {
            all.iter()
                .filter(|d| d.get("type").str() == Some(kind))
                .collect()
        };
        let pick = |device: &Value, names: &[(&str, &str)]| {
            let one = |(own, theirs): &(&str, &str)| (theirs.to_string(), device.get(own).clone());
            Value::Map(names.iter().map(one).collect())
        };
        let plain = [("address", "address"), ("name", "name")];
        let mice = [
            ("address", "address"),
            ("name", "name"),
            ("default_speed", "defaultSpeed"),
        ];
        let keyboards = [
            ("address", "address"),
            ("name", "name"),
            ("rules", "rules"),
            ("model", "model"),
            ("layout", "layout"),
            ("variant", "variant"),
            ("options", "options"),
            ("active_layout_index", "active_layout_index"),
            ("active_keymap", "active_keymap"),
            ("caps_lock", "capsLock"),
            ("num_lock", "numLock"),
            ("main", "main"),
        ];
        let list = |kind: &str, names: &[(&str, &str)]| -> Vec<Value> {
            of(kind)
                .into_iter()
                .map(|device| pick(device, names))
                .collect()
        };
        let value = map! {
            "mice" => list("mouse", &mice),
            "keyboards" => list("keyboard", &keyboards),
            "tablets" => list("tablet", &plain),
            "touch" => list("touch", &plain),
            "switches" => list("switch", &plain),
        };
        if json {
            return value.json();
        }
        value.members().iter().map(devices_of).collect()
    }
}

/// Parts of a batch. A `;` within quotes or brackets belongs to a command.
fn split_batch(text: &str) -> Vec<&str> {
    let (mut parts, mut start, mut deep, mut quote) = (Vec::new(), 0, 0, None);
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '{' | '[') => deep += 1,
            (None, ')' | '}' | ']') => deep -= 1,
            (None, ';') if deep <= 0 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts.retain(|part| !part.trim().is_empty());
    parts
}

fn plain(value: &Value) -> String {
    match value {
        Value::Bool(on) => on.to_string(),
        Value::List(items) => items.iter().map(plain).collect::<Vec<String>>().join(","),
        value => value.text().unwrap_or_default(),
    }
}

/// The devices of one kind, in the words of Hyprland.
fn devices_of((kind, list): &(String, Value)) -> String {
    let (title, one) = match kind.as_str() {
        "mice" => ("mice", "Mouse"),
        "keyboards" => ("Keyboards", "Keyboard"),
        "tablets" => ("Tablets", "Tablet"),
        "touch" => ("Touch", "Touch Device"),
        _ => ("Switches", "Switch Device"),
    };
    let device = |device: &Value| {
        let text = |name: &str| plain(device.get(name));
        let yes = |name: &str| if text(name) == "true" { "yes" } else { "no" };
        let address = text("address");
        let mut all = format!(
            "\t{one} at {}:\n\t\t{}\n",
            address.trim_start_matches("0x"),
            text("name")
        );
        if kind == "mice" {
            let speed = device.get("defaultSpeed").num().unwrap_or(0.);
            all += &format!("\t\t\tdefault speed: {speed:.5}\n");
        }
        if kind == "keyboards" {
            all += &format!(
                "\t\t\trules: r \"{}\", m \"{}\", l \"{}\", v \"{}\", o \"{}\"\n\
                 \t\t\tactive layout index: {}\n\t\t\tactive keymap: {}\n\
                 \t\t\tcapsLock: {}\n\t\t\tnumLock: {}\n\t\t\tmain: {}\n",
                text("rules"),
                text("model"),
                text("layout"),
                text("variant"),
                text("options"),
                text("active_layout_index"),
                text("active_keymap"),
                yes("capsLock"),
                yes("numLock"),
                yes("main"),
            );
        }
        all
    };
    let all: String = list.items().iter().map(device).collect();
    format!("{title}:\n{all}\n")
}

/// A title with a line for each member below it.
fn lines(title: &str, of: &Value) -> String {
    let line = |(name, value): &(String, Value)| match value {
        Value::Map(_) => format!("\t{name}: {}\n", plain(value.get("name"))),
        value => format!("\t{name}: {}\n", plain(value)),
    };
    let all: String = of.members().iter().map(line).collect();
    format!("{title}\n{all}\n")
}

fn workspace_text(of: &Value) -> String {
    let text = |name: &str| plain(of.get(name));
    let mut rest = of.clone();
    if let Value::Map(members) = &mut rest {
        members
            .retain(|(name, _)| !["address", "id", "type", "name", "monitor"].contains(&&**name));
    }
    let title = format!(
        "workspace {} ({}) on monitor {}:",
        text("id"),
        text("name"),
        text("monitor")
    );
    lines(&title, &rest)
}

fn window_text(of: &Value) -> String {
    let address = plain(of.get("address"));
    let title = plain(of.get("title"));
    let mut rest = of.clone();
    if let Value::Map(members) = &mut rest {
        members.retain(|(name, _)| name != "address");
        for (name, value) in members {
            if name == "workspace" {
                let text = format!("{} ({})", plain(value.get("id")), plain(value.get("name")));
                *value = text.into();
            } else if let Value::Bool(on) = value {
                *value = i32::from(*on).into();
            }
        }
    }
    lines(
        &format!("Window {} -> {title}:", address.trim_start_matches("0x")),
        &rest,
    )
}

fn monitor_text(of: &Value) -> String {
    let text = |name: &str| plain(of.get(name));
    let ws = |name: &str| {
        let ws = of.get(name);
        format!("{} ({})", plain(ws.get("id")), plain(ws.get("name")))
    };
    let mut answer = format!("Monitor {} (ID {}):\n", text("name"), text("id"));
    answer += &format!(
        "\t{}x{}@{:.5} at {}x{}\n",
        text("width"),
        text("height"),
        of.get("refreshRate").num().unwrap_or(0.),
        text("x"),
        text("y")
    );
    let reserved = text("reserved").replace(',', " ");
    let physical = format!("{}x{}", text("physicalWidth"), text("physicalHeight"));
    for (name, value) in [
        ("description", text("description")),
        ("make", text("make")),
        ("model", text("model")),
        ("physical size (mm)", physical),
        ("serial", text("serial")),
        ("active workspace", ws("activeWorkspace")),
        ("special workspace", ws("specialWorkspace")),
        ("reserved", reserved),
        ("scale", text("scale")),
        ("transform", text("transform")),
        ("focused", yes(of.get("focused")).into()),
        (
            "dpmsStatus",
            i32::from(of.get("dpmsStatus").bool() == Some(true)).to_string(),
        ),
        ("vrr", text("vrr")),
        ("disabled", text("disabled")),
        ("currentFormat", text("currentFormat")),
        ("mirrorOf", text("mirrorOf")),
        ("availableModes", text("availableModes").replace(',', " ")),
    ] {
        answer += &format!("\t{name}: {value}\n");
    }
    answer + "\n"
}

fn yes(value: &Value) -> &'static str {
    if value.bool() == Some(true) {
        "yes"
    } else {
        "no"
    }
}

fn bind_json(bind: &Bind) -> Value {
    let name = bind.keys.rsplit('+').next().unwrap_or_default().trim();
    let code = if let Key::Code(code) = bind.key {
        code as i32
    } else {
        0
    };
    let (dispatcher, argument) = match &bind.action {
        Action::Run(id) => ("__lua".to_owned(), id.to_string()),
        Action::Dispatch(name, argument) => {
            let last = name.rsplit('.').next().unwrap_or(name);
            (
                format!("HL.Dispatcher({last})"),
                argument.text().unwrap_or_default(),
            )
        }
    };
    map! {
        "locked" => bind.locked,
        "mouse" => bind.mouse,
        "release" => bind.release,
        "repeat" => bind.repeating,
        "longPress" => bind.long_press,
        "non_consuming" => bind.non_consuming,
        "has_description" => !bind.description.is_empty(),
        "modmask" => bind.mods.mask(),
        "submap" => bind.submap.as_str(),
        "submap_universal" => bind.in_all_submaps.to_string(),
        "key" => name,
        "keycode" => code,
        "catch_all" => false,
        "description" => bind.description.as_str(),
        "dispatcher" => dispatcher,
        "arg" => argument,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_ends_commands_only_between_them() {
        let text = "dispatch hl.dsp.exec_cmd(\"a; b\"); j/monitors;; eval f({ 1; 2 })";
        let parts: Vec<&str> = split_batch(text).into_iter().map(str::trim).collect();
        assert_eq!(
            parts,
            [
                "dispatch hl.dsp.exec_cmd(\"a; b\")",
                "j/monitors",
                "eval f({ 1; 2 })"
            ]
        );
    }

    #[test]
    fn text_answers_look_like_those_of_hyprland() {
        let ws = map! {
            "address" => "2", "id" => 2, "type" => "normal", "name" => "2", "monitor" => "DP-5",
            "monitorID" => 0, "windows" => 1,
        };
        assert_eq!(
            workspace_text(&ws),
            "workspace 2 (2) on monitor DP-5:\n\tmonitorID: 0\n\twindows: 1\n\n"
        );
    }
}
