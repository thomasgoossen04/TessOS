//! What a widget and `tess-shell` agree on: where the widget goes, which the shell passes in the
//! environment, and how a widget shows itself there.

pub mod idle;
mod theme;
pub mod windows;
pub use theme::ThemeWatch;

use g1::gpu::{Anchor, Layer, LayerOptions, LinuxOptions, Margin, WindowOptions};
use g1::ipc::Listener;
use g1::ui::{AppOptions, View};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Once;
use std::sync::mpsc::{Receiver, channel};

const MONITOR: &str = "TESS_MONITOR";
const ANCHOR: &str = "TESS_ANCHOR";
const MARGIN: &str = "TESS_MARGIN";
const LAYER: &str = "TESS_LAYER";
const EXCLUSIVE: &str = "TESS_EXCLUSIVE";
/// The section name in `shell.conf` that started the widget.
pub const SECTION: &str = "TESS_SECTION";
/// Set by the shell, which holds the widget's standard input open for as long as it lives.
pub const SHELL: &str = "TESS_SHELL";
/// Socket path where a persistent widget receives `tess-shell toggle` notifications.
pub const TOGGLE_SOCK: &str = "TESS_TOGGLE_SOCK";
/// Before the name of each setting of the widget's own.
pub const OPTION: &str = "TESS_OPTION_";

/// The names of the anchors, and the edges each is on: top, bottom, left, right.
const ANCHORS: [(&str, [bool; 4]); 9] = [
    ("center", [false, false, false, false]),
    ("top", [true, false, false, false]),
    ("bottom", [false, true, false, false]),
    ("left", [false, false, true, false]),
    ("right", [false, false, false, true]),
    ("top-left", [true, false, true, false]),
    ("top-right", [true, false, false, true]),
    ("bottom-left", [false, true, true, false]),
    ("bottom-right", [false, true, false, true]),
];

/// Where a widget is on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// The monitor's name; `None` leaves it to the compositor.
    pub monitor: Option<String>,
    pub anchor: Anchor,
    /// Pixels away from the anchored edges, across and down.
    pub margin: (i32, i32),
    pub layer: Layer,
    /// Logical pixels along the anchored edge that windows stay out of.
    pub exclusive: i32,
}

impl Default for Placement {
    fn default() -> Placement {
        Placement {
            monitor: None,
            anchor: Anchor::default(),
            margin: (0, 0),
            // Above the wallpaper and below the windows.
            layer: Layer::Bottom,
            exclusive: 0,
        }
    }
}

impl Placement {
    /// Sets the anchor, margin or layer from its text in the shell's config.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let wrong = || format!("`{value}` is no {key}");
        match key {
            "anchor" => {
                let (_, [top, bottom, left, right]) = ANCHORS
                    .into_iter()
                    .find(|(name, _)| *name == value)
                    .ok_or_else(wrong)?;
                self.anchor = Anchor {
                    top,
                    bottom,
                    left,
                    right,
                };
            }
            "margin" => {
                let mut numbers = value.split_whitespace().map(str::parse);
                match (numbers.next(), numbers.next(), numbers.next()) {
                    (Some(Ok(x)), Some(Ok(y)), None) => self.margin = (x, y),
                    _ => return Err(wrong()),
                }
            }
            "layer" => {
                self.layer = match value {
                    "background" => Layer::Background,
                    "bottom" => Layer::Bottom,
                    "top" => Layer::Top,
                    "overlay" => Layer::Overlay,
                    _ => return Err(wrong()),
                };
            }
            "exclusive" => {
                self.exclusive = value.parse().map_err(|_| wrong())?;
            }
            _ => return Err(format!("`{key}` is no part of a placement")),
        }
        Ok(())
    }

    fn anchor_name(&self) -> &'static str {
        let Anchor {
            top,
            bottom,
            left,
            right,
        } = self.anchor;
        ANCHORS
            .into_iter()
            .find(|(_, edges)| *edges == [top, bottom, left, right])
            .map_or("center", |(name, _)| name)
    }

    fn layer_name(&self) -> &'static str {
        match self.layer {
            Layer::Background => "background",
            Layer::Bottom => "bottom",
            Layer::Top => "top",
            Layer::Overlay => "overlay",
        }
    }

    /// The environment a widget placed here is started with.
    pub fn environment(&self) -> Vec<(String, String)> {
        let mut variables = vec![
            (ANCHOR, self.anchor_name().to_string()),
            (MARGIN, format!("{} {}", self.margin.0, self.margin.1)),
            (LAYER, self.layer_name().to_string()),
            (EXCLUSIVE, self.exclusive.to_string()),
        ];
        if let Some(monitor) = &self.monitor {
            variables.push((MONITOR, monitor.clone()));
        }
        variables
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect()
    }

    /// Reads what [`Placement::environment`] gives; what is missing or wrong stays the default.
    pub fn read(variable: impl Fn(&str) -> Option<String>) -> Placement {
        let mut placement = Placement {
            monitor: variable(MONITOR),
            ..Placement::default()
        };
        for (key, name) in [
            ("anchor", ANCHOR),
            ("margin", MARGIN),
            ("layer", LAYER),
            ("exclusive", EXCLUSIVE),
        ] {
            if let Some(value) = variable(name) {
                // A wrong value leaves the default.
                let _ = placement.set(key, &value);
            }
        }
        placement
    }

    /// A layer-shell surface of this size here.
    pub fn window(&self, name: &str, size: (u32, u32)) -> WindowOptions {
        let (x, y) = self.margin;
        WindowOptions {
            title: name.into(),
            size,
            linux: LinuxOptions {
                layer: Some(LayerOptions {
                    layer: self.layer,
                    anchor: self.anchor,
                    exclusive_zone: self.exclusive,
                    margin: Margin {
                        top: y,
                        bottom: y,
                        left: x,
                        right: x,
                    },
                    namespace: name.into(),
                    monitor: self.monitor.clone(),
                    ..LayerOptions::default()
                }),
                ..LinuxOptions::default()
            },
            ..WindowOptions::default()
        }
    }
}

/// The placement passed by `tess-shell` in the environment.
pub fn placement() -> Placement {
    Placement::read(|variable| std::env::var(variable).ok())
}

/// The section name in `shell.conf` that started this widget, if any.
pub fn section() -> Option<String> {
    std::env::var(SECTION).ok()
}

/// The monitor name passed by `tess-shell`, if any.
pub fn monitor() -> Option<String> {
    std::env::var(MONITOR).ok()
}

/// A setting of the widget from the shell's config.
pub fn option(name: &str) -> Option<String> {
    std::env::var(format!("{OPTION}{}", name.to_ascii_uppercase())).ok()
}

/// The IPC socket path where `tess-shell` forwards toggle requests for a persistent widget.
pub fn toggle_socket() -> Option<PathBuf> {
    std::env::var_os(TOGGLE_SOCK).map(PathBuf::from)
}

/// Binds the widget's toggle socket (if `TESS_TOGGLE_SOCK` is set) and calls `on_toggle` on a
/// background thread whenever `tess-shell toggle <section>` arrives.
pub fn listen_toggles(
    on_toggle: impl Fn() + Send + Sync + 'static,
) -> Result<Option<Receiver<()>>, String> {
    let Some(path) = toggle_socket() else {
        return Ok(None);
    };
    let listener =
        Listener::bind(&path).map_err(|e| format!("can't bind {}: {e}", path.display()))?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(conn) = listener.accept() {
            while let Some(call) = conn.next_call() {
                if let Ok(Some(_)) = call.recv::<String>() {
                    let _ = tx.send(());
                    on_toggle();
                    let _ = call.reply(&String::new());
                }
            }
        }
    });
    Ok(Some(rx))
}

/// Shows the widget `name` where the shell wants it, until it closes. A widget the shell started
/// ends with the shell. Call it before anything else is shown.
pub fn run(view: &mut dyn View, name: &str, size: (u32, u32)) -> Result<(), String> {
    run_with(view, name, size, |_| {})
}

static STDIN_WATCHER: Once = Once::new();

/// Like [`run`], letting the widget adjust the layer-shell window options before opening.
pub fn run_with(
    view: &mut dyn View,
    name: &str,
    size: (u32, u32),
    configure: impl FnOnce(&mut WindowOptions),
) -> Result<(), String> {
    tess_ui::avoid_broken_vulkan()?;
    if std::env::var_os(SHELL).is_some() {
        STDIN_WATCHER.call_once(|| {
            std::thread::spawn(|| {
                let mut buffer = [0; 64];
                while std::io::stdin().read(&mut buffer).is_ok_and(|n| n > 0) {}
                std::process::exit(0);
            });
        });
    }
    let mut window = placement().window(name, size);
    configure(&mut window);
    let options = AppOptions {
        window,
        ..AppOptions::default()
    };
    g1::ui::run(view, options).map_err(|e| format!("can't show {name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placement_survives_the_environment() {
        for (anchor, _) in ANCHORS {
            let mut placement = Placement {
                monitor: Some("DP-1".into()),
                margin: (4, -2),
                layer: Layer::Overlay,
                exclusive: 34,
                ..Placement::default()
            };
            placement.set("anchor", anchor).expect("anchor");
            let variables = placement.environment();
            let read = Placement::read(|name| {
                variables
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.clone())
            });
            assert_eq!(read, placement);
        }
    }

    #[test]
    fn wrong_values_are_refused() {
        let mut placement = Placement::default();
        for (key, value) in [
            ("anchor", "middle"),
            ("margin", "1"),
            ("margin", "1 2 3"),
            ("layer", "above"),
            ("exclusive", "wide"),
        ] {
            assert!(placement.set(key, value).is_err(), "{key} {value}");
        }
        assert_eq!(placement, Placement::default());
    }
}
