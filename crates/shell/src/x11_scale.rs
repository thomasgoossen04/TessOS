//! Tells X11 programs the scale, which Hyprland leaves to them with `force_zero_scaling`: in the
//! X resources, as the XSETTINGS manager, and in the environment of what starts next. As that manager
//! it also tells GTK its theme (`x11_look`). Which program reads what is in `docs/desktop/x11.md`.

use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use g1::llm::JsonValue;
use tess_gpu::{dpi, set_x11_scale, whole_scale, x11_environment};

use crate::fill::{parse_json, request};
use crate::x11::{Connection, RESOURCE_MANAGER, STRING};
use crate::x11_look::{self, Look};

/// How long Xwayland gets to start again after it ended.
const RESTART: Duration = Duration::from_secs(2);

enum Event {
    Scale(f32),
    Look(Look),
    /// The X server ended, and with it what it was told.
    Ended,
}

/// Starts telling X11 programs the scale sent last, and GTK's theme.
pub(crate) fn follow() -> Sender<f32> {
    let (send, scales) = channel();
    let (events, inbox) = channel();
    let ended = events.clone();
    let looks = events.clone();
    std::thread::spawn(move || x11_look::follow(|look| looks.send(Event::Look(look)).is_ok()));
    std::thread::spawn(move || {
        while let Ok(scale) = scales.recv() {
            if events.send(Event::Scale(scale)).is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || serve(&inbox, &ended));
    send
}

fn serve(inbox: &Receiver<Event>, ended: &Sender<Event>) {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    let mut manager = None;
    let mut told = None;
    let mut look = Look::default();
    while let Ok(event) = inbox.recv() {
        match event {
            Event::Scale(monitor) => {
                let scale = if left_to_programs() { monitor } else { 1.0 };
                if told == Some(scale) {
                    continue;
                }
                tell_launchers(scale);
                told = Some(scale);
            }
            Event::Look(new) => look = new,
            Event::Ended => {
                manager = None;
                std::thread::sleep(RESTART);
            }
        }
        // The look goes out with the first scale.
        let Some(scale) = told else {
            continue;
        };
        if display.is_empty() {
            continue;
        }
        if let Err(e) = tell_programs(&display, &mut manager, scale, &look, ended) {
            eprintln!("tess-shell: can't tell X11 programs their scale and theme: {e}");
        }
    }
}

/// Whether X11 programs scale themselves. The owner's `desktop.lua` can leave it to Hyprland.
fn left_to_programs() -> bool {
    request("j/getoption xwayland:force_zero_scaling")
        .and_then(|answer| parse_json(&answer))
        .is_ok_and(|option| is_on(&option))
}

fn is_on(option: &JsonValue) -> bool {
    let bool = option.get("bool").and_then(JsonValue::as_bool);
    let int = option.get("int").and_then(JsonValue::as_f64);
    bool.unwrap_or(int.is_some_and(|int| int != 0.0))
}

fn tell_launchers(scale: f32) {
    if let Err(e) = set_x11_scale(scale) {
        eprintln!("tess-shell: can't keep the scale of X11 programs: {e}");
    }
    // For programs a shortcut or D-Bus starts.
    let lua: String = x11_environment(scale)
        .iter()
        .map(|(name, value)| format!("hl.env(\"{name}\", \"{value}\", true) "))
        .collect();
    if let Err(e) = request(&format!("eval {lua}")) {
        eprintln!("tess-shell: can't set the scale of X11 programs: {e}");
    }
}

fn tell_programs(
    display: &str,
    manager: &mut Option<Manager>,
    scale: f32,
    look: &Look,
    ended: &Sender<Event>,
) -> io::Result<()> {
    let mut x = Connection::open(display)?;
    let root = x.root;
    let old = x.property(root, RESOURCE_MANAGER, STRING)?;
    let new = resources(&old, dpi(scale));
    x.set_property(root, RESOURCE_MANAGER, STRING, &new)?;
    x.finish()?;
    if manager.is_none() {
        *manager = Manager::start(display, ended)?;
    }
    match manager {
        Some(manager) => manager.publish(scale, look),
        None => Ok(()),
    }
}

/// The X resources `old` with this `Xft.dpi`. Programs look for the tab.
fn resources(old: &[u8], dpi: u32) -> Vec<u8> {
    let mut new: Vec<u8> = old
        .split_inclusive(|&b| b == b'\n')
        .filter(|line| !line.starts_with(b"Xft.dpi:"))
        .flatten()
        .copied()
        .collect();
    if new.last().is_some_and(|&b| b != b'\n') {
        new.push(b'\n');
    }
    new.extend(format!("Xft.dpi:\t{dpi}\n").bytes());
    new
}

/// The XSETTINGS manager, which programs follow while they run.
struct Manager {
    x: Connection,
    settings: u32,
    serial: u32,
}

impl Manager {
    /// Becomes the manager, unless the owner runs another.
    fn start(display: &str, ended: &Sender<Event>) -> io::Result<Option<Manager>> {
        let mut x = Connection::open(display)?;
        let selection = x.atom("_XSETTINGS_S0")?;
        if x.selection_owner(selection)? != 0 {
            return Ok(None);
        }
        let settings = x.atom("_XSETTINGS_SETTINGS")?;
        x.create_window()?;
        x.own_selection(selection)?;
        x.finish()?;
        let wait = x.end()?;
        let ended = ended.clone();
        std::thread::spawn(move || {
            wait();
            // Fails only when the shell ends too.
            let _ = ended.send(Event::Ended);
        });
        Ok(Some(Manager {
            x,
            settings,
            serial: 0,
        }))
    }

    fn publish(&mut self, scale: f32, look: &Look) -> io::Result<()> {
        self.serial += 1;
        let pointer = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|size| size.parse().ok())
            .unwrap_or(24);
        let value = settings(scale, pointer, look, self.serial);
        let window = self.x.window;
        self.x
            .set_property(window, self.settings, self.settings, &value)
    }
}

/// The settings for `scale` and `look` as the XSETTINGS specification lays them out.
fn settings(scale: f32, pointer: u32, look: &Look, serial: u32) -> Vec<u8> {
    let whole = whole_scale(scale);
    let dpi = dpi(scale) * 1024;
    let numbers = [
        // GTK multiplies this by the whole scale.
        ("Gdk/UnscaledDPI", dpi / whole),
        // Hyprland scales the pointer, also that of X11 programs. GTK 4 divides this by its scale.
        ("Gtk/CursorThemeSize", pointer),
        ("Gdk/WindowScalingFactor", whole),
        ("Xft/DPI", dpi),
    ];
    let mut out = vec![0; 4];
    out.extend(serial.to_le_bytes());
    out.extend(((numbers.len() + look.len()) as u32).to_le_bytes());
    let start = |out: &mut Vec<u8>, kind: u8, name: &str| {
        out.extend([kind, 0]);
        out.extend((name.len() as u16).to_le_bytes());
        out.extend(name.as_bytes());
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(serial.to_le_bytes());
    };
    for (name, value) in numbers {
        start(&mut out, 0, name);
        out.extend(value.to_le_bytes());
    }
    for (name, text) in look {
        start(&mut out, 1, name);
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(text.as_bytes());
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_resources_stay() {
        assert_eq!(resources(b"", 120), b"Xft.dpi:\t120\n");
        let old = b"Xft.dpi:\t96\n*color0:\tblack\nXft.hinting:\t1";
        let new = b"*color0:\tblack\nXft.hinting:\t1\nXft.dpi:\t120\n";
        assert_eq!(resources(old, 120), new);
    }

    #[test]
    fn settings_are_laid_out_as_specified() {
        let all = settings(2.5, 24, &Look::new(), 7);
        assert_eq!(all[..12], [0, 0, 0, 0, 7, 0, 0, 0, 4, 0, 0, 0]);
        let mut first = vec![0, 0, 15, 0];
        first.extend(b"Gdk/UnscaledDPI\0");
        first.extend([7, 0, 0, 0]);
        first.extend((120u32 * 1024).to_le_bytes());
        assert_eq!(all[12..12 + first.len()], first);
        assert!(all.ends_with(&(240u32 * 1024).to_le_bytes()));
        assert_eq!(all.len() % 4, 0);

        let themed = settings(2.5, 24, &vec![("Net/ThemeName", "tessos-a".into())], 7);
        assert_eq!(themed[8], 5);
        let mut last = vec![1, 0, 13, 0];
        last.extend(b"Net/ThemeName\0\0\0");
        last.extend([7, 0, 0, 0, 8, 0, 0, 0]);
        last.extend(b"tessos-a");
        assert_eq!(themed[all.len()..], last);
    }

    #[test]
    fn hyprland_says_who_scales() {
        let on = |json| is_on(&JsonValue::parse(json).expect("json"));
        assert!(on(r#"{"option": "a", "bool": true, "set": true}"#));
        assert!(!on(r#"{"option": "a", "bool": false, "set": true}"#));
        assert!(on(r#"{"option": "a", "int": 1, "set": true}"#));
        assert!(!on("{}"));
    }
}
