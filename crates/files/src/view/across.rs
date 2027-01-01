//! One selection over the desktops of all monitors. Each monitor's icons are a process of its own:
//! they tell each other over sockets what is selected, and what of the box being drawn is theirs to
//! show.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use g1::ipc::{Call, Conn, Listener, Message};
use g1::llm::JsonValue;
use g1::ui::{Element, Rect, Size, div};
use g1::uic::current_theme;

use super::Files;
use crate::entry;
use crate::paths;
use crate::work::Reply;

/// Where each monitor's icons are, in the desktop's coordinates.
pub(super) type Areas = HashMap<String, Rect>;

/// What one desktop tells another.
#[derive(Message, Debug, Clone, PartialEq)]
pub(super) struct Update {
    selected: Vec<Vec<u8>>,
    /// The box being drawn, as x, y, width and height on the monitor that is told.
    band: Option<[f32; 4]>,
}

/// What a desktop has to tell all others.
pub(super) struct News {
    selected: Vec<Vec<u8>>,
    band: Option<Rect>,
    areas: Areas,
}

#[derive(Default)]
pub(super) struct Across {
    pub(super) out: Option<Sender<News>>,
    pub(super) areas: Areas,
    /// The box being drawn here, in the desktop's coordinates.
    pub(super) band: Option<Rect>,
    /// The box drawn on another monitor, as it lies on this one.
    theirs: Option<Rect>,
    /// The box the others were last told of.
    told: Option<Rect>,
    /// The selection changed in a way the others have to hear of.
    pub(super) changed: bool,
}

impl Across {
    #[cfg(test)]
    pub(super) fn theirs(&self) -> Option<Rect> {
        self.theirs
    }
}

/// The folder of the sockets, one per monitor of this session.
fn folder() -> PathBuf {
    let mut name = OsString::from("tess-desktop-");
    name.push(std::env::var_os("WAYLAND_DISPLAY").unwrap_or_default());
    paths::runtime().join(name)
}

/// Listens for the other desktops as `monitor`, and gives where to put what they are to be told.
pub(super) fn join(folder: &Path, monitor: &str, reply: Reply) -> std::io::Result<Sender<News>> {
    std::fs::create_dir_all(folder)?;
    let listener = Listener::bind(folder.join(monitor)).map_err(std::io::Error::other)?;
    std::thread::spawn(move || {
        while let Ok(peer) = listener.accept() {
            let reply = reply.clone();
            std::thread::spawn(move || hear(&peer, &reply));
        }
    });
    let (send, news) = channel();
    let (folder, monitor) = (folder.to_owned(), OsString::from(monitor));
    std::thread::spawn(move || tell(&folder, &monitor, &news));
    Ok(send)
}

fn hear(peer: &Conn, reply: &Reply) {
    while let Some(call) = peer.next_call() {
        let mut drawing = false;
        while let Ok(Some(update)) = call.recv::<Update>() {
            drawing = update.band.is_some();
            if !reply.send(move |app, _| app.heard(update)) {
                return;
            }
        }
        // It ended, or its monitor was unplugged, in the middle of a box.
        if drawing {
            reply.send(|app, _| app.lost_box());
        }
    }
}

fn tell(folder: &Path, me: &OsStr, news: &Receiver<News>) {
    let mut peers: HashMap<OsString, (Conn, Call)> = HashMap::new();
    while let Ok(news) = news.recv() {
        let Ok(sockets) = std::fs::read_dir(folder) else {
            continue;
        };
        for name in sockets.flatten().map(|s| s.file_name()) {
            if name == me {
                continue;
            }
            let area = name.to_str().and_then(|n| news.areas.get(n));
            let update = Update {
                selected: news.selected.clone(),
                band: news.band.zip(area).map(|(band, area)| {
                    [band.x - area.x, band.y - area.y, band.width, band.height]
                }),
            };
            if peers
                .get(&name)
                .is_some_and(|(_, call)| call.send(&update).is_ok())
            {
                continue;
            }
            // A new one, or one that was started again.
            peers.remove(&name);
            if let Ok(conn) = Conn::connect(folder.join(&name)) {
                let call = conn.open();
                if call.send(&update).is_ok() {
                    peers.insert(name, (conn, call));
                }
            }
        }
    }
}

/// Where the icons of each monitor are: the monitor, without what bars keep for themselves.
fn areas() -> Option<Areas> {
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let socket = paths::runtime()
        .join("hypr")
        .join(signature)
        .join(".socket.sock");
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(b"j/monitors").ok()?;
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    parse_areas(&text)
}

fn parse_areas(text: &str) -> Option<Areas> {
    let monitors = JsonValue::parse(text).ok()?;
    let area = |m: &JsonValue| {
        let number = |key: &str| m.get(key).and_then(JsonValue::as_f64).map(|n| n as f32);
        let scale = number("scale").filter(|s| *s > 0.0).unwrap_or(1.0);
        let (mut width, mut height) = (number("width")? / scale, number("height")? / scale);
        // A quarter turn.
        if number("transform").unwrap_or(0.0) as i32 % 2 == 1 {
            (width, height) = (height, width);
        }
        let reserved = m.get("reserved").map(JsonValue::items).unwrap_or(&[]);
        let side = |n: usize| {
            let side = reserved.get(n).and_then(JsonValue::as_f64);
            side.unwrap_or(0.0) as f32
        };
        let (left, top, right, bottom) = (side(0), side(1), side(2), side(3));
        Some((
            m.get("name")?.as_str()?.to_owned(),
            Rect::new(
                number("x")? + left,
                number("y")? + top,
                width - left - right,
                height - top - bottom,
            ),
        ))
    };
    Some(monitors.items().iter().filter_map(area).collect())
}

impl Files {
    /// Joins the desktops of the other monitors.
    pub(super) fn join_desktops(&mut self) {
        let Some(monitor) = self.desk.as_ref().and_then(|d| d.monitor.clone()) else {
            return;
        };
        // Without a runtime folder each monitor keeps to itself.
        self.across.out = join(&folder(), &monitor, self.work.reply.clone()).ok();
    }

    /// Asks where the monitors are now, which a box over them needs.
    pub(super) fn find_monitors(&self) {
        // A test says itself where its monitors are.
        if self.across.out.is_some() && !cfg!(test) {
            self.work.run(|reply| {
                if let Some(areas) = areas() {
                    reply.send(move |app, _| app.across.areas = areas);
                }
            });
        }
    }

    /// The box `area` of this monitor, which goes on to the others: selects the icons under it there.
    /// The monitors are in the compositor's pixels, which the interface magnifies by `zoom`.
    pub(super) fn box_across(&mut self, area: Option<Rect>, zoom: f32) {
        self.across.band = None;
        let Some(desk) = &self.desk else { return };
        let Some((area, me)) = area.zip(desk.monitor.as_deref()) else {
            return;
        };
        let Some(own) = self.across.areas.get(me) else {
            return;
        };
        let band = Rect::new(
            own.x + area.x * zoom,
            own.y + area.y * zoom,
            area.width * zoom,
            area.height * zoom,
        );
        self.across.band = Some(band);
        let settings = self.settings;
        let tab = &mut self.tabs[self.tab];
        for (monitor, there) in &self.across.areas {
            if monitor == me || !desk.shares(monitor) {
                continue;
            }
            let mut shown: Vec<_> = tab
                .entries
                .iter()
                .filter(|e| settings.hidden || !e.hidden())
                .filter(|e| desk.owns_on(monitor, &e.name))
                .cloned()
                .collect();
            entry::sort(&mut shown, settings.sort, settings.descending);
            let names: Vec<&str> = shown.iter().map(|e| e.name.as_str()).collect();
            let on_it = Rect::new(
                (band.x - there.x) / zoom,
                (band.y - there.y) / zoom,
                band.width / zoom,
                band.height / zoom,
            );
            let size = Size::new(there.width / zoom, there.height / zoom);
            for at in desk.under_on(monitor, &names, size, on_it) {
                tab.selected.insert(shown[at].path.clone());
            }
        }
    }

    /// The box that another monitor's desktop is drawing, as far as it is on this one.
    pub(super) fn their_box(&self, zoom: f32) -> Option<Element> {
        let on_it = |r: Rect| Rect::new(r.x / zoom, r.y / zoom, r.width / zoom, r.height / zoom);
        self.across.theirs.map(|area| band_element(on_it(area)))
    }

    /// Tells the other desktops what changed here since `before`.
    pub(super) fn share(&mut self, before: &std::collections::HashSet<PathBuf>) {
        let Some(out) = &self.across.out else { return };
        let selected = &self.tabs[self.tab].selected;
        let across = &self.across;
        if !across.changed && *selected == *before && across.band == across.told {
            return;
        }
        let _ = out.send(News {
            selected: selected
                .iter()
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .collect(),
            band: across.band,
            areas: across.areas.clone(),
        });
        self.across.told = self.across.band;
        self.across.changed = false;
    }

    /// Takes over the selection another monitor's desktop made.
    pub(super) fn heard(&mut self, update: Update) {
        self.across.theirs = update.band.map(|[x, y, w, h]| Rect::new(x, y, w, h));
        let paths: Vec<PathBuf> = update
            .selected
            .into_iter()
            .map(|p| PathBuf::from(OsString::from_vec(p)))
            .collect();
        let tab = self.here_mut();
        tab.cursor = None;
        tab.anchor = None;
        // One that was just made may not be listed here yet.
        let listed = |p: &PathBuf| tab.entries.iter().any(|e| e.path == *p);
        if !paths.iter().all(listed) {
            tab.select = paths.clone();
        }
        tab.selected = paths.into_iter().collect();
    }

    /// The desktop that was drawing a box is gone.
    pub(super) fn lost_box(&mut self) {
        self.across.theirs = None;
        self.here_mut().selected.clear();
    }
}

/// The rectangle that selects.
pub(super) fn band_element(area: Rect) -> Element {
    let accent = current_theme().palette.accent;
    div()
        .absolute(area.x, area.y)
        .size(area.width, area.height)
        .background(accent.with_alpha(0.14))
        .border(1.0, accent.with_alpha(0.6))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_inside_what_bars_leave_of_a_monitor() {
        let text = r#"[{"name":"DP-1","x":0,"y":0,"width":3840,"height":2160,"scale":1.5,
            "transform":0,"reserved":[0,30,0,0]},
            {"name":"DP-2","x":2560,"y":0,"width":1920,"height":1080,"scale":1.0,
            "transform":1,"reserved":[10,0,0,40]}]"#;
        let areas = parse_areas(text).expect("monitors");
        assert_eq!(areas["DP-1"], Rect::new(0.0, 30.0, 2560.0, 1410.0));
        assert_eq!(areas["DP-2"], Rect::new(2570.0, 0.0, 1070.0, 1880.0));
    }
}
