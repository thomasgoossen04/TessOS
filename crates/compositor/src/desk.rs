//! The desktop as plain data: monitors, workspaces and windows, which is in front, and which has the
//! keyboard. It knows nothing of Wayland, so every rule in it can be tested.

use std::collections::BTreeMap;

use crate::tiling::Tiling;

/// Names a window, and is its address in Hyprland's IPC.
pub(crate) type WinId = u64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Rect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

/// Sizes of the four sides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Sides {
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
    pub(crate) left: i32,
}

impl Sides {
    pub(crate) fn all(size: i32) -> Sides {
        Sides {
            top: size,
            right: size,
            bottom: size,
            left: size,
        }
    }
}

impl Rect {
    pub(crate) fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub(crate) fn right(self) -> i32 {
        self.x + self.w
    }

    pub(crate) fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub(crate) fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub(crate) fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x.into()
            && y >= self.y.into()
            && x < self.right().into()
            && y < self.bottom().into()
    }

    pub(crate) fn overlaps(self, other: Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    pub(crate) fn shrink(self, by: Sides) -> Rect {
        Rect {
            x: self.x + by.left,
            y: self.y + by.top,
            w: (self.w - by.left - by.right).max(1),
            h: (self.h - by.top - by.bottom).max(1),
        }
    }

    pub(crate) fn grow(self, by: Sides) -> Rect {
        Rect {
            x: self.x - by.left,
            y: self.y - by.top,
            w: self.w + by.left + by.right,
            h: self.h + by.top + by.bottom,
        }
    }

    /// Moved so that it lies inside `area`, with its top left corner there if it is larger.
    fn inside(self, area: Rect) -> Rect {
        Rect {
            x: self.x.min(area.right() - self.w).max(area.x),
            y: self.y.min(area.bottom() - self.h).max(area.y),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    pub(crate) fn parse(text: &str) -> Option<Dir> {
        match text {
            "l" | "left" => Some(Dir::Left),
            "r" | "right" => Some(Dir::Right),
            "u" | "t" | "up" | "top" => Some(Dir::Up),
            "d" | "b" | "down" | "bottom" => Some(Dir::Down),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Ws {
    Num(i32),
    Named(String),
    Special(String),
}

impl Ws {
    /// As selectors and Hyprland's IPC write it.
    pub(crate) fn address(&self) -> String {
        match self {
            Ws::Num(n) => n.to_string(),
            Ws::Named(name) => format!("name:{name}"),
            Ws::Special(name) => format!("special:{name}"),
        }
    }

    pub(crate) fn name(&self) -> String {
        match self {
            Ws::Named(name) => name.clone(),
            _ => self.address(),
        }
    }

    pub(crate) fn id(&self) -> Option<i32> {
        match self {
            Ws::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Ws::Num(_) => "numbered",
            Ws::Named(_) => "named",
            Ws::Special(_) => "special",
        }
    }

    pub(crate) fn is_special(&self) -> bool {
        matches!(self, Ws::Special(_))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Full {
    #[default]
    None,
    /// The space the bar leaves.
    Maximized,
    /// The whole monitor.
    Fullscreen,
}

#[derive(Debug, Clone)]
pub(crate) struct Win {
    pub(crate) id: WinId,
    pub(crate) class: String,
    pub(crate) title: String,
    pub(crate) initial_class: String,
    pub(crate) initial_title: String,
    pub(crate) pid: i32,
    pub(crate) x11: bool,
    pub(crate) ws: Ws,
    pub(crate) floating: bool,
    pub(crate) pinned: bool,
    pub(crate) full: Full,
    pub(crate) urgent: bool,
    /// Where its content goes, without border and title bar.
    pub(crate) geo: Rect,
    /// The same while it floats.
    pub(crate) float: Rect,
    pub(crate) min: (i32, i32),
    /// 0 for no limit.
    pub(crate) max: (i32, i32),
    /// Without a border or a title bar of ours.
    pub(crate) bare: bool,
}

impl Win {
    pub(crate) fn new(id: WinId, ws: Ws) -> Win {
        Win {
            id,
            class: String::new(),
            title: String::new(),
            initial_class: String::new(),
            initial_title: String::new(),
            pid: 0,
            x11: false,
            ws,
            floating: false,
            pinned: false,
            full: Full::None,
            urgent: false,
            geo: Rect::default(),
            float: Rect::default(),
            min: (0, 0),
            max: (0, 0),
            bare: false,
        }
    }

    pub(crate) fn limit(&self, w: i32, h: i32) -> (i32, i32) {
        let side = |size: i32, min: i32, max: i32| {
            let max = if max > 0 { max } else { i32::MAX };
            size.min(max).max(min).max(20)
        };
        (
            side(w, self.min.0, self.max.0),
            side(h, self.min.1, self.max.1),
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Monitor {
    pub(crate) id: i32,
    pub(crate) name: String,
    pub(crate) rect: Rect,
    /// What the bar and other panels keep for themselves.
    pub(crate) reserved: Sides,
    pub(crate) active: Ws,
    pub(crate) special: Option<String>,
    pub(crate) last: Option<Ws>,
}

impl Monitor {
    pub(crate) fn work(&self) -> Rect {
        self.rect.shrink(self.reserved)
    }
}

/// What the config says about where windows go.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Style {
    pub(crate) border: i32,
    pub(crate) gaps_in: Sides,
    pub(crate) gaps_out: Sides,
    /// The height of the title bars of floating windows.
    pub(crate) bar: Option<i32>,
    pub(crate) scrolling: bool,
    /// Of new columns, as a part of the monitor.
    pub(crate) column: f64,
}

/// Something others want to hear of, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Note {
    /// A line for Hyprland's event socket.
    Event(&'static str, String),
    Focused(Option<WinId>, u8),
    Opened(WinId),
    Closed(WinId),
}

/// Why the focus moved, numbered as in Hyprland.
pub(crate) mod reason {
    pub(crate) const OTHER: u8 = 0;
    pub(crate) const HOVER: u8 = 1;
    pub(crate) const KEY: u8 = 2;
    pub(crate) const CLICK: u8 = 3;
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Desk {
    /// From the back to the front.
    pub(crate) wins: Vec<Win>,
    pub(crate) monitors: Vec<Monitor>,
    /// The monitor each open workspace belongs to, by name. It keeps one that is gone, so that the
    /// workspace returns with it.
    pub(crate) homes: BTreeMap<Ws, String>,
    tilings: BTreeMap<Ws, Tiling>,
    /// By last use, the focused one first when there is one.
    pub(crate) history: Vec<WinId>,
    pub(crate) focused: Option<WinId>,
    /// The name of the monitor that has the focus.
    pub(crate) focused_monitor: String,
    pub(crate) notes: Vec<Note>,
    next_monitor: i32,
}

impl Desk {
    fn event(&mut self, name: &'static str, data: impl Into<String>) {
        self.notes.push(Note::Event(name, data.into()));
    }

    pub(crate) fn win(&self, id: WinId) -> Option<&Win> {
        self.wins.iter().find(|w| w.id == id)
    }

    pub(crate) fn win_mut(&mut self, id: WinId) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    pub(crate) fn monitor(&self, name: &str) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.name == name)
    }

    /// The monitor with the focus.
    pub(crate) fn here(&self) -> Option<&Monitor> {
        self.monitor(&self.focused_monitor)
            .or_else(|| self.monitors.first())
    }

    pub(crate) fn monitor_at(&self, x: f64, y: f64) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.rect.contains(x, y))
    }

    /// Where the workspace is, or where it opens.
    pub(crate) fn monitor_of(&self, ws: &Ws) -> Option<&Monitor> {
        self.homes
            .get(ws)
            .and_then(|name| self.monitor(name))
            .or_else(|| {
                self.monitors
                    .iter()
                    .find(|m| m.active == *ws || is_shown_special(m, ws))
            })
            .or_else(|| self.here())
    }

    pub(crate) fn is_shown(&self, ws: &Ws) -> bool {
        self.monitors
            .iter()
            .any(|m| m.active == *ws || is_shown_special(m, ws))
    }

    pub(crate) fn is_visible(&self, win: &Win) -> bool {
        win.pinned || self.is_shown(&win.ws)
    }

    pub(crate) fn active_ws(&self) -> Option<Ws> {
        let monitor = self.here()?;
        Some(match &monitor.special {
            Some(name) => Ws::Special(name.clone()),
            None => monitor.active.clone(),
        })
    }

    pub(crate) fn windows_of<'a>(&'a self, ws: &'a Ws) -> impl Iterator<Item = &'a Win> {
        self.wins.iter().filter(move |w| w.ws == *ws)
    }

    pub(crate) fn last_window(&self, ws: &Ws) -> Option<WinId> {
        let of = |id: &&WinId| self.win(**id).is_some_and(|w| w.ws == *ws);
        self.history.iter().find(of).copied()
    }

    pub(crate) fn is_scrolling(&self, ws: &Ws) -> Option<bool> {
        self.tilings.get(ws).map(Tiling::is_scrolling)
    }

    /// Adds a monitor or moves one that is there.
    pub(crate) fn set_monitor(&mut self, name: &str, rect: Rect) {
        if let Some(monitor) = self.monitors.iter_mut().find(|m| m.name == name) {
            let old = std::mem::replace(&mut monitor.rect, rect);
            if old != rect {
                let (dx, dy) = (rect.x - old.x, rect.y - old.y);
                self.shift_floating(name, dx, dy);
            }
            return;
        }
        // A workspace that was here before, or the first number nobody shows.
        let old = self.homes.iter().filter(|(ws, home)| {
            *home == name && !ws.is_special() && !self.monitors.iter().any(|m| m.active == **ws)
        });
        let active = old.map(|(ws, _)| ws.clone()).next().unwrap_or_else(|| {
            let free = |n: &i32| !self.homes.contains_key(&Ws::Num(*n));
            Ws::Num((1..).find(free).unwrap_or(1))
        });
        let id = self.next_monitor;
        self.next_monitor += 1;
        self.monitors.push(Monitor {
            id,
            name: name.into(),
            rect,
            reserved: Sides::default(),
            active: active.clone(),
            special: None,
            last: None,
        });
        if self.focused_monitor.is_empty() || self.monitors.len() == 1 {
            self.focused_monitor = name.into();
        }
        self.event("monitoradded", name);
        self.open_ws(&active, name);
    }

    pub(crate) fn remove_monitor(&mut self, name: &str) {
        let Some(at) = self.monitors.iter().position(|m| m.name == name) else {
            return;
        };
        let old = self.monitors.remove(at);
        self.event("monitorremoved", name);
        if self.focused_monitor == name {
            self.focused_monitor = self
                .monitors
                .first()
                .map(|m| m.name.clone())
                .unwrap_or_default();
        }
        if let Some(to) = self.here().map(|m| m.rect) {
            self.shift_floating(name, to.x - old.rect.x, to.y - old.rect.y);
        }
    }

    fn shift_floating(&mut self, monitor: &str, dx: i32, dy: i32) {
        let homes = &self.homes;
        for win in &mut self.wins {
            if homes.get(&win.ws).is_some_and(|home| home == monitor) {
                win.float.x += dx;
                win.float.y += dy;
            }
        }
    }

    fn open_ws(&mut self, ws: &Ws, monitor: &str) {
        if self.homes.contains_key(ws) {
            return;
        }
        self.homes.insert(ws.clone(), monitor.into());
        self.event("createworkspace", ws.address());
        self.event(
            "createworkspacev2",
            format!("{},{}", ws.address(), ws.name()),
        );
    }

    /// Forgets the workspaces that nobody shows and that have no windows.
    fn close_empty(&mut self) {
        let gone: Vec<Ws> = self
            .homes
            .keys()
            .filter(|ws| !self.is_shown(ws) && self.windows_of(ws).next().is_none())
            .cloned()
            .collect();
        for ws in gone {
            self.homes.remove(&ws);
            self.tilings.remove(&ws);
            self.event("destroyworkspace", ws.address());
            self.event(
                "destroyworkspacev2",
                format!("{},{}", ws.address(), ws.name()),
            );
        }
    }

    /// Finds the workspace a selector such as `3`, `e+1`, `name:web` or `special:magic` names.
    pub(crate) fn find_ws(&self, selector: &str) -> Option<Ws> {
        let selector = selector.trim();
        let here = self.here()?;
        if let Some(name) = selector.strip_prefix("special") {
            let name = name.strip_prefix(':').unwrap_or("special");
            return Some(Ws::Special(name.into()));
        }
        if let Some(name) = selector.strip_prefix("name:") {
            return Some(Ws::Named(name.into()));
        }
        match selector {
            "previous" => return here.last.clone(),
            "empty" => {
                let empty = |n: &i32| self.windows_of(&Ws::Num(*n)).next().is_none();
                return (1..).find(empty).map(Ws::Num);
            }
            _ => {}
        }
        let relative = |text: &str| -> Option<i32> {
            text.starts_with(['+', '-'])
                .then(|| text.parse().ok())
                .flatten()
        };
        let own = selector.starts_with(['m', 'r']);
        if let Some(by) = selector.strip_prefix(['e', 'm', 'r']).and_then(relative) {
            let open: Vec<&Ws> = self
                .homes
                .keys()
                .filter(|ws| !ws.is_special())
                .filter(|ws| !own || self.monitor_of(ws).is_some_and(|m| m.id == here.id))
                .collect();
            let at = open.iter().position(|ws| **ws == here.active)? as i32;
            let to = (at + by).rem_euclid(open.len() as i32);
            return Some(open[to as usize].clone());
        }
        if let Some(by) = relative(selector) {
            return Some(Ws::Num((here.active.id()? + by).max(1)));
        }
        match selector.parse::<i32>() {
            Ok(n) if n > 0 => Some(Ws::Num(n)),
            Ok(_) | Err(_) => None,
        }
    }

    /// Shows a workspace on the monitor it belongs to and gives that the focus.
    pub(crate) fn show(&mut self, ws: &Ws, why: u8) {
        if let Ws::Special(name) = ws {
            let already = self.is_shown(ws);
            if !already {
                self.toggle_special(name);
            }
            return;
        }
        let Some(monitor) = self.monitor_of(ws).map(|m| m.name.clone()) else {
            return;
        };
        self.open_ws(ws, &monitor);
        self.focus_monitor(&monitor);
        let Some(m) = self.monitors.iter_mut().find(|m| m.name == monitor) else {
            return;
        };
        m.special = None;
        if m.active != *ws {
            m.last = Some(std::mem::replace(&mut m.active, ws.clone()));
            self.event("workspace", ws.address());
            self.event("workspacev2", format!("{},{}", ws.address(), ws.name()));
        }
        let next = self.last_window(ws);
        self.focus(next, why);
        self.close_empty();
    }

    pub(crate) fn toggle_special(&mut self, name: &str) {
        let ws = Ws::Special(name.into());
        let Some(here) = self.here().map(|m| m.name.clone()) else {
            return;
        };
        let was = self.is_shown(&ws);
        for monitor in &mut self.monitors {
            if monitor.name == here || monitor.special.as_deref() == Some(name) {
                monitor.special = None;
            }
        }
        if was {
            let next = self.here().and_then(|m| self.last_window(&m.active));
            self.event("activespecial", format!(",{here}"));
            self.focus(next, reason::KEY);
        } else {
            self.homes.remove(&ws);
            self.open_ws(&ws, &here);
            if let Some(monitor) = self.monitors.iter_mut().find(|m| m.name == here) {
                monitor.special = Some(name.into());
            }
            self.event("activespecial", format!("{},{here}", ws.address()));
            let next = self.last_window(&ws).or(self.focused);
            self.focus(next, reason::KEY);
        }
        self.close_empty();
    }

    pub(crate) fn focus_monitor(&mut self, name: &str) {
        if self.focused_monitor == name || self.monitor(name).is_none() {
            return;
        }
        self.focused_monitor = name.into();
        let active = self.here().map(|m| m.active.address()).unwrap_or_default();
        self.event("focusedmon", format!("{name},{active}"));
    }

    /// Gives a window the keyboard, or none, and shows its workspace.
    pub(crate) fn focus(&mut self, id: Option<WinId>, why: u8) {
        let id = id.filter(|id| self.win(*id).is_some());
        if let Some(win) = id.and_then(|id| self.win(id)) {
            let (ws, pinned) = (win.ws.clone(), win.pinned);
            if !pinned && !self.is_shown(&ws) {
                // Which focuses the window last used there, unless this one is it.
                self.history.retain(|other| Some(*other) != id);
                self.history.splice(0..0, id);
                self.show(&ws, why);
                return;
            }
            if let Some(monitor) = self.monitor_of(&ws).map(|m| m.name.clone()) {
                self.focus_monitor(&monitor);
            }
        }
        if self.focused == id {
            return;
        }
        self.focused = id;
        if let Some(id) = id {
            self.history.retain(|other| *other != id);
            self.history.insert(0, id);
            if let Some(win) = self.win_mut(id) {
                win.urgent = false;
            }
        }
        self.tell_active();
        self.notes.push(Note::Focused(id, why));
    }

    fn tell_active(&mut self) {
        match self.focused.and_then(|id| self.win(id)) {
            Some(win) => {
                let (line, id) = (format!("{},{}", win.class, win.title), win.id);
                self.event("activewindow", line);
                self.event("activewindowv2", format!("{id:x}"));
            }
            None => {
                self.event("activewindow", ",");
                self.event("activewindowv2", "");
            }
        }
    }

    /// A window that opens. `after` is the half of the focused one it takes when it tiles.
    pub(crate) fn open(&mut self, win: Win, style: &Style, after: bool) {
        let (id, ws, floating) = (win.id, win.ws.clone(), win.floating);
        let line = format!("{id:x},{},{},{}", ws.address(), win.class, win.title);
        let monitor = self.monitor_of(&ws).map(|m| m.name.clone());
        self.open_ws(&ws, &monitor.unwrap_or_default());
        self.wins.push(win);
        if !floating {
            self.tile(id, style, after);
        }
        self.history.push(id);
        self.event("openwindow", line);
        self.notes.push(Note::Opened(id));
    }

    pub(crate) fn close(&mut self, id: WinId) -> Option<Win> {
        let at = self.wins.iter().position(|w| w.id == id)?;
        self.untile(id);
        let win = self.wins.remove(at);
        self.history.retain(|other| *other != id);
        self.event("closewindow", format!("{id:x}"));
        self.notes.push(Note::Closed(id));
        if self.focused == Some(id) {
            self.focused = None;
            let next = self
                .last_window(&win.ws)
                .filter(|_| self.is_shown(&win.ws))
                .or_else(|| self.active_ws().and_then(|ws| self.last_window(&ws)));
            if next.is_some() {
                self.focus(next, reason::OTHER);
            } else {
                self.tell_active();
                self.notes.push(Note::Focused(None, reason::OTHER));
            }
        }
        self.close_empty();
        Some(win)
    }

    fn tile(&mut self, id: WinId, style: &Style, after: bool) {
        let Some(ws) = self.win(id).map(|w| w.ws.clone()) else {
            return;
        };
        let near = self.history.iter().copied().find(|other| {
            *other != id && self.win(*other).is_some_and(|w| w.ws == ws && !w.floating)
        });
        self.tilings
            .entry(ws)
            .or_insert_with(|| Tiling::new(style.scrolling))
            .insert(id, near, after, style.column);
    }

    fn untile(&mut self, id: WinId) {
        if let Some(ws) = self.win(id).map(|w| w.ws.clone())
            && let Some(tiling) = self.tilings.get_mut(&ws)
        {
            tiling.remove(id);
        }
    }

    pub(crate) fn set_title(&mut self, id: WinId, class: &str, title: &str) -> bool {
        let Some(win) = self.win_mut(id) else {
            return false;
        };
        if win.class == class && win.title == title {
            return false;
        }
        win.class = class.into();
        win.title = title.into();
        self.event("windowtitle", format!("{id:x}"));
        self.event("windowtitlev2", format!("{id:x},{title}"));
        if self.focused == Some(id) {
            self.tell_active();
        }
        true
    }

    pub(crate) fn set_floating(&mut self, id: WinId, floating: Option<bool>, style: &Style) {
        let Some(win) = self.win_mut(id) else {
            return;
        };
        let floating = floating.unwrap_or(!win.floating);
        if win.floating == floating {
            return;
        }
        win.floating = floating;
        if floating {
            self.untile(id);
            let known = self.win(id).is_some_and(|w| w.float.w > 0);
            if !known {
                self.center(id, None, style);
            }
        } else {
            self.tile(id, style, true);
        }
        self.event(
            "changefloatingmode",
            format!("{id:x},{}", i32::from(floating)),
        );
    }

    /// Puts a floating window in the middle of its monitor, with the size it has or `size`.
    pub(crate) fn center(&mut self, id: WinId, size: Option<(i32, i32)>, style: &Style) {
        let Some(win) = self.win(id) else {
            return;
        };
        let Some(area) = self.monitor_of(&win.ws).map(Monitor::work) else {
            return;
        };
        let frame = self.frame_sides(win, style, true);
        let (w, h) = size.unwrap_or_else(|| {
            let rect = if win.float.w > 0 { win.float } else { win.geo };
            (rect.w, rect.h)
        });
        let known = |size: i32, most: i32| if size > 0 { size } else { most * 3 / 5 };
        let (w, h) = win.limit(known(w, area.w), known(h, area.h));
        let room = area.shrink(frame);
        let (w, h) = (w.min(room.w), h.min(room.h));
        let rect = Rect::new(room.x + (room.w - w) / 2, room.y + (room.h - h) / 2, w, h);
        if let Some(win) = self.win_mut(id) {
            win.float = rect;
        }
    }

    /// What stands around the content of a window.
    pub(crate) fn frame_sides(&self, win: &Win, style: &Style, floating: bool) -> Sides {
        if win.bare || win.full == Full::Fullscreen {
            return Sides::default();
        }
        let mut sides = Sides::all(style.border);
        if floating {
            sides.top += style.bar.unwrap_or(0);
        }
        sides
    }

    /// The window with its border and title bar.
    pub(crate) fn frame(&self, win: &Win, style: &Style) -> Rect {
        win.geo.grow(self.frame_sides(win, style, win.floating))
    }

    pub(crate) fn set_full(&mut self, id: WinId, full: Full) {
        let Some(win) = self.win_mut(id) else {
            return;
        };
        if win.full == full {
            return;
        }
        win.full = full;
        let ws = win.ws.clone();
        if full != Full::None {
            for other in self.wins.iter_mut().filter(|w| w.ws == ws && w.id != id) {
                other.full = Full::None;
            }
            self.raise(id);
        }
        self.event("fullscreen", i32::from(full != Full::None).to_string());
    }

    pub(crate) fn raise(&mut self, id: WinId) {
        if let Some(at) = self.wins.iter().position(|w| w.id == id) {
            let win = self.wins.remove(at);
            self.wins.push(win);
        }
    }

    pub(crate) fn lower(&mut self, id: WinId) {
        if let Some(at) = self.wins.iter().position(|w| w.id == id) {
            let win = self.wins.remove(at);
            self.wins.insert(0, win);
        }
    }

    /// Whether a window stays in front of the one that fills its workspace.
    pub(crate) fn is_over_full(&self, win: &Win) -> bool {
        let at = |id| self.wins.iter().position(|w| w.id == id);
        let full = self
            .windows_of(&win.ws)
            .find(|w| w.full != Full::None && w.id != win.id);
        win.pinned || full.is_none_or(|full| win.floating && at(win.id) > at(full.id))
    }

    /// Moves a window to a workspace. `follow` shows that and keeps the focus on the window.
    pub(crate) fn move_to(&mut self, id: WinId, ws: &Ws, follow: bool, style: &Style) {
        let Some(win) = self.win(id) else {
            return;
        };
        let old = win.ws.clone();
        if old == *ws {
            if follow {
                self.focus(Some(id), reason::KEY);
            }
            return;
        }
        let (from, to) = (self.monitor_of(&old).cloned(), self.monitor_of(ws).cloned());
        let floating = win.floating;
        self.untile(id);
        self.open_ws(ws, &to.as_ref().map(|m| m.name.clone()).unwrap_or_default());
        if let Some(win) = self.win_mut(id) {
            win.ws = ws.clone();
            if let (Some(from), Some(to)) = (from, to) {
                win.float.x += to.rect.x - from.rect.x;
                win.float.y += to.rect.y - from.rect.y;
                if from.name != to.name {
                    win.float = win.float.inside(to.work());
                }
            }
        }
        if !floating {
            self.tile(id, style, true);
        }
        self.event("movewindow", format!("{id:x},{}", ws.address()));
        self.event(
            "movewindowv2",
            format!("{id:x},{},{}", ws.address(), ws.name()),
        );
        if follow {
            self.focused = None;
            self.focus(Some(id), reason::KEY);
        } else if self.focused == Some(id) && !self.is_shown(ws) {
            let next = self.last_window(&old);
            self.focus(next, reason::OTHER);
        }
        self.close_empty();
    }

    pub(crate) fn move_ws_to_monitor(&mut self, ws: &Ws, name: &str) {
        let (Some(from), Some(to)) = (self.monitor_of(ws).cloned(), self.monitor(name).cloned())
        else {
            return;
        };
        if from.name == to.name {
            return;
        }
        self.homes.insert(ws.clone(), name.into());
        for win in self.wins.iter_mut().filter(|w| w.ws == *ws) {
            win.float.x += to.rect.x - from.rect.x;
            win.float.y += to.rect.y - from.rect.y;
            win.float = win.float.inside(to.work());
        }
        if from.active == *ws {
            let other = self
                .homes
                .iter()
                .find(|(other, home)| **home == from.name && !other.is_special())
                .map(|(other, _)| other.clone())
                .unwrap_or_else(|| {
                    let free = |n: &i32| !self.homes.contains_key(&Ws::Num(*n));
                    Ws::Num((1..).find(free).unwrap_or(1))
                });
            self.open_ws(&other, &from.name);
            if let Some(monitor) = self.monitors.iter_mut().find(|m| m.name == from.name) {
                monitor.active = other;
            }
        }
        self.event("moveworkspace", format!("{},{name}", ws.address()));
        self.show(ws, reason::KEY);
    }

    /// The next window that way, on the same workspace or on the next monitor.
    pub(crate) fn beside(&self, id: Option<WinId>, dir: Dir) -> Option<WinId> {
        let ws = self.active_ws()?;
        let from = id.and_then(|id| self.win(id));
        if let Some(win) = from
            && !win.floating
            && let Some(tiling) = self.tilings.get(&win.ws)
            && let Some(next) = tiling.beside(win.id, dir)
        {
            return Some(next);
        }
        let rect = from.map_or_else(|| self.here().map(|m| m.rect), |w| Some(w.geo))?;
        let nearest = |all: &mut dyn Iterator<Item = &Win>| {
            all.filter(|w| Some(w.id) != id)
                .filter_map(|w| Some((distance(rect, w.geo, dir)?, w.id)))
                .min_by_key(|(far, _)| *far)
                .map(|(_, id)| id)
        };
        nearest(&mut self.windows_of(&ws)).or_else(|| {
            nearest(
                &mut self
                    .wins
                    .iter()
                    .filter(|w| self.is_visible(w) && w.ws != ws),
            )
        })
    }

    /// Moves a window that way: a tiled one changes places, a floating one goes to the edge.
    pub(crate) fn push(&mut self, id: WinId, dir: Dir, style: &Style) {
        let Some(win) = self.win(id).cloned() else {
            return;
        };
        let Some(area) = self.monitor_of(&win.ws).map(Monitor::work) else {
            return;
        };
        if win.floating {
            let sides = self.frame_sides(&win, style, true);
            let mut frame = win.float.grow(sides);
            let room = area.shrink(style.gaps_out);
            match dir {
                Dir::Left => frame.x = room.x,
                Dir::Right => frame.x = room.right() - frame.w,
                Dir::Up => frame.y = room.y,
                Dir::Down => frame.y = room.bottom() - frame.h,
            }
            if let Some(win) = self.win_mut(id) {
                win.float = frame.shrink(sides);
            }
            return;
        }
        let shifted = self
            .tilings
            .get_mut(&win.ws)
            .is_some_and(|tiling| tiling.shift(id, dir));
        if !shifted && let Some(other) = self.beside(Some(id), dir) {
            self.swap(id, other, style);
        }
    }

    pub(crate) fn swap(&mut self, a: WinId, b: WinId, style: &Style) {
        let (Some(first), Some(second)) = (self.win(a).cloned(), self.win(b).cloned()) else {
            return;
        };
        if first.floating || second.floating || a == b {
            return;
        }
        if first.ws == second.ws {
            if let Some(tiling) = self.tilings.get_mut(&first.ws) {
                tiling.swap(a, b);
            }
        } else {
            self.move_to(a, &second.ws, true, style);
        }
    }

    pub(crate) fn layout_message(&mut self, message: &str) -> Result<(), String> {
        let ws = self.active_ws().ok_or("there is no monitor")?;
        let focused = self.focused;
        match self.tilings.get_mut(&ws) {
            Some(tiling) => tiling.message(focused, message),
            None => Ok(()),
        }
    }

    pub(crate) fn resize_tiled(
        &mut self,
        id: WinId,
        edges: crate::tiling::Edges,
        dx: f64,
        dy: f64,
    ) {
        let Some(ws) = self.win(id).map(|w| w.ws.clone()) else {
            return;
        };
        let Some(area) = self.monitor_of(&ws).map(Monitor::work) else {
            return;
        };
        if let Some(tiling) = self.tilings.get_mut(&ws) {
            tiling.resize(id, area, edges, dx, dy);
        }
    }

    /// Gives every window its place.
    pub(crate) fn arrange(&mut self, style: &Style) {
        let mut places: Vec<(WinId, Rect)> = Vec::new();
        let spaces: Vec<Ws> = self.tilings.keys().cloned().collect();
        for ws in spaces {
            let Some(work) = self.monitor_of(&ws).map(Monitor::work) else {
                continue;
            };
            let area = work.shrink(style.gaps_out);
            let focus = self
                .history
                .iter()
                .copied()
                .find(|id| self.win(*id).is_some_and(|w| w.ws == ws && !w.floating));
            let Some(tiling) = self.tilings.get_mut(&ws) else {
                continue;
            };
            if tiling.is_scrolling() != style.scrolling {
                let mut other = Tiling::new(style.scrolling);
                let mut last = None;
                for win in tiling.windows() {
                    other.insert(win, last, true, style.column);
                    last = Some(win);
                }
                *tiling = other;
            }
            for (id, part) in tiling.place(area, focus) {
                // Between windows there are gaps; at the edges are the outer ones already.
                let gap = |edge: bool, size: i32| if edge { 0 } else { size };
                let gaps = Sides {
                    top: gap(part.y == area.y, style.gaps_in.top),
                    right: gap(part.right() == area.right(), style.gaps_in.right),
                    bottom: gap(part.bottom() == area.bottom(), style.gaps_in.bottom),
                    left: gap(part.x == area.x, style.gaps_in.left),
                };
                places.push((id, part.shrink(gaps)));
            }
        }
        for (id, frame) in places {
            if let Some(win) = self.win(id) {
                let geo = frame.shrink(self.frame_sides(win, style, false));
                if let Some(win) = self.win_mut(id) {
                    win.geo = geo;
                }
            }
        }
        for at in 0..self.wins.len() {
            let win = &self.wins[at];
            let monitor = self.monitor_of(&win.ws);
            let geo = match (win.full, monitor) {
                (Full::Fullscreen, Some(m)) => m.rect,
                (Full::Maximized, Some(m)) => m
                    .work()
                    .shrink(style.gaps_out)
                    .shrink(self.frame_sides(win, style, win.floating)),
                _ if win.floating => win.float,
                _ => continue,
            };
            self.wins[at].geo = geo;
        }
    }

    /// Brings floating windows back that no monitor shows, after the monitors changed.
    pub(crate) fn rescue(&mut self, style: &Style) {
        let lost: Vec<(WinId, Rect)> = self
            .wins
            .iter()
            .filter(|w| w.floating)
            .filter_map(|w| Some((w, self.monitor_of(&w.ws)?.work())))
            .filter(|(w, area)| !w.float.overlaps(*area))
            .map(|(w, area)| {
                let sides = self.frame_sides(w, style, true);
                (w.id, w.float.grow(sides).inside(area).shrink(sides))
            })
            .collect();
        for (id, rect) in lost {
            if let Some(win) = self.win_mut(id) {
                win.float = rect;
            }
        }
    }

    /// The windows on a monitor from the back to the front.
    pub(crate) fn stack(&self, monitor: &Monitor) -> Vec<&Win> {
        let level = |win: &Win| {
            if win.pinned {
                return 3;
            }
            let part = i32::from(win.floating || win.full != Full::None);
            if win.ws.is_special() { 4 + part } else { part }
        };
        let mut found: Vec<&Win> = self
            .wins
            .iter()
            .filter(|w| {
                let here = self.monitor_of(&w.ws).is_some_and(|m| m.id == monitor.id);
                here && self.is_visible(w)
            })
            .collect();
        found.sort_by_key(|w| level(w));
        found
    }

    /// Whether a window fills the monitor, which hides the bar.
    pub(crate) fn is_filled(&self, monitor: &Monitor) -> bool {
        self.wins.iter().any(|w| {
            w.full == Full::Fullscreen
                && (w.ws == monitor.active || is_shown_special(monitor, &w.ws))
        })
    }

    /// The window at a point, with its frame.
    pub(crate) fn window_at(&self, x: f64, y: f64, style: &Style) -> Option<&Win> {
        let monitor = self.monitor_at(x, y)?;
        self.stack(monitor)
            .into_iter()
            .rev()
            .find(|w| self.frame(w, style).contains(x, y))
    }
}

fn is_shown_special(monitor: &Monitor, ws: &Ws) -> bool {
    matches!(ws, Ws::Special(name) if monitor.special.as_deref() == Some(name))
}

/// How far `to` is that way, if it is that way at all.
fn distance(from: Rect, to: Rect, dir: Dir) -> Option<i32> {
    let ((ax, ay), (bx, by)) = (from.center(), to.center());
    let (along, across) = match dir {
        Dir::Left => (ax - bx, by - ay),
        Dir::Right => (bx - ax, by - ay),
        Dir::Up => (ay - by, bx - ax),
        Dir::Down => (by - ay, bx - ax),
    };
    (along > 0).then_some(along + across.abs() * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> Style {
        Style {
            border: 2,
            gaps_in: Sides::all(5),
            gaps_out: Sides::all(20),
            bar: Some(30),
            scrolling: false,
            column: 0.5,
        }
    }

    fn desk() -> Desk {
        let mut desk = Desk::default();
        desk.set_monitor("A", Rect::new(0, 0, 1000, 600));
        desk.set_monitor("B", Rect::new(1000, 0, 800, 600));
        desk
    }

    fn open(desk: &mut Desk, id: WinId, floating: bool) {
        let mut win = Win::new(id, desk.active_ws().expect("a monitor"));
        win.floating = floating;
        win.class = format!("app{id}");
        desk.open(win, &style(), true);
        if floating {
            desk.center(id, Some((200, 100)), &style());
        }
        desk.focus(Some(id), reason::OTHER);
        desk.arrange(&style());
    }

    #[test]
    fn tiled_windows_keep_gaps_and_borders() {
        let mut desk = desk();
        open(&mut desk, 1, false);
        assert_eq!(desk.win(1).expect("1").geo, Rect::new(22, 22, 956, 556));
        open(&mut desk, 2, false);
        assert_eq!(desk.win(1).expect("1").geo, Rect::new(22, 22, 471, 556));
        assert_eq!(desk.win(2).expect("2").geo, Rect::new(507, 22, 471, 556));
    }

    #[test]
    fn floating_windows_center_with_their_frame() {
        let mut desk = desk();
        open(&mut desk, 1, true);
        let win = desk.win(1).expect("1");
        assert_eq!(win.geo, Rect::new(400, 265, 200, 100));
        assert_eq!(desk.frame(win, &style()), Rect::new(398, 233, 204, 134));
        assert_eq!(desk.window_at(400., 240., &style()).map(|w| w.id), Some(1));
        assert!(desk.window_at(100., 100., &style()).is_none());
    }

    #[test]
    fn closing_returns_to_the_window_before() {
        let mut desk = desk();
        for id in 1..=3 {
            open(&mut desk, id, false);
        }
        desk.focus(Some(1), reason::KEY);
        desk.close(1);
        assert_eq!(desk.focused, Some(3));
        desk.close(3);
        desk.close(2);
        assert_eq!(desk.focused, None);
    }

    #[test]
    fn minimizing_and_restoring() {
        let mut desk = desk();
        open(&mut desk, 1, true);
        open(&mut desk, 2, true);
        let hidden = desk.find_ws("special:tess-minimized-1").expect("a name");
        desk.move_to(2, &hidden, false, &style());
        assert_eq!(desk.focused, Some(1));
        assert!(!desk.is_visible(desk.win(2).expect("2")));
        assert_eq!(hidden.address(), "special:tess-minimized-1");
        desk.move_to(2, &Ws::Num(1), true, &style());
        assert_eq!(desk.focused, Some(2));
        // The hidden workspace is gone with its last window.
        assert!(!desk.homes.contains_key(&hidden));
    }

    #[test]
    fn workspaces_open_where_they_are() {
        let mut desk = desk();
        assert_eq!(desk.monitor("B").expect("B").active, Ws::Num(2));
        open(&mut desk, 1, false);
        desk.show(&Ws::Num(3), reason::KEY);
        assert_eq!(desk.monitor("A").expect("A").active, Ws::Num(3));
        assert_eq!(desk.focused, None);
        assert_eq!(desk.find_ws("previous"), Some(Ws::Num(1)));
        assert_eq!(desk.find_ws("e+1"), Some(Ws::Num(1)));
        // Focusing the window goes back to it.
        desk.focus(Some(1), reason::KEY);
        assert_eq!(desk.monitor("A").expect("A").active, Ws::Num(1));
        assert_eq!(desk.focused, Some(1));
        desk.show(&Ws::Num(2), reason::KEY);
        assert_eq!(desk.focused_monitor, "B");
    }

    #[test]
    fn a_monitor_that_returns_gets_its_windows_back() {
        let mut desk = desk();
        desk.focus_monitor("B");
        open(&mut desk, 1, true);
        desk.remove_monitor("B");
        desk.rescue(&style());
        desk.arrange(&style());
        assert_eq!(desk.focused_monitor, "A");
        assert!(desk.win(1).expect("1").geo.x < 1000);
        desk.set_monitor("B", Rect::new(1000, 0, 800, 600));
        assert_eq!(desk.monitor("B").expect("B").active, Ws::Num(2));
    }

    #[test]
    fn fullscreen_hides_the_bar_and_what_is_behind() {
        let mut desk = desk();
        open(&mut desk, 1, false);
        open(&mut desk, 2, true);
        desk.set_full(1, Full::Fullscreen);
        desk.arrange(&style());
        let monitor = desk.monitor("A").expect("A").clone();
        assert!(desk.is_filled(&monitor));
        assert_eq!(desk.win(1).expect("1").geo, monitor.rect);
        let order: Vec<WinId> = desk.stack(&monitor).iter().map(|w| w.id).collect();
        assert_eq!(order, [2, 1]);
        assert!(!desk.is_over_full(desk.win(2).expect("2")));
        desk.raise(2);
        assert!(desk.is_over_full(desk.win(2).expect("2")));
        desk.set_full(1, Full::Maximized);
        assert!(!desk.is_filled(&monitor));
    }

    #[test]
    fn directions_cross_monitors() {
        let mut desk = desk();
        open(&mut desk, 1, false);
        open(&mut desk, 2, false);
        desk.focus_monitor("B");
        open(&mut desk, 3, false);
        desk.focus(Some(1), reason::KEY);
        assert_eq!(desk.beside(Some(1), Dir::Right), Some(2));
        assert_eq!(desk.beside(Some(2), Dir::Right), Some(3));
        assert_eq!(desk.beside(Some(1), Dir::Left), None);
        desk.push(1, Dir::Right, &style());
        desk.arrange(&style());
        assert!(desk.win(1).expect("1").geo.x > desk.win(2).expect("2").geo.x);
    }

    #[test]
    fn layouts_change_with_their_windows() {
        let mut desk = desk();
        for id in 1..=3 {
            open(&mut desk, id, false);
        }
        let scrolling = Style {
            scrolling: true,
            ..style()
        };
        desk.arrange(&scrolling);
        assert_eq!(desk.is_scrolling(&Ws::Num(1)), Some(true));
        let y: Vec<i32> = desk.wins.iter().map(|w| w.geo.y).collect();
        assert_eq!(y, [22, 22, 22]);
        desk.layout_message("colresize 1").expect("a width");
        desk.arrange(&scrolling);
        assert_eq!(desk.win(3).expect("3").geo.w, 956);
    }
}
