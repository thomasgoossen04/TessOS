//! `tess-bar`, the modular bar and taskbar widget for TessOS. `tess-shell` places each instance
//! (`[bar]`, `[taskbar]`, or any custom section) and `~/.config/tessos/bar.conf` defines its
//! geometry, modules and custom script widgets.

#![allow(clippy::print_stderr, clippy::print_stdout)]

mod desktop;
mod hypr;
mod ipc;
mod popup;
mod power;
mod presence;
mod system;
mod tray;
mod view;

use g1::gpu::{Anchor, Layer, Margin, WindowOptions};
use g1::ui::AppOptions;
use g1::uic::tr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tess_bar::{BarConfig, BarMode, Config, DisplayMode, Edge, Exclusive, Radius, SetupPanels};
use view::{BarView, STRIP, Strip, Surface};

const USAGE: &str = "usage: tess-bar [power-menu | power <action> | start-menu | theme [<name>] [light|dark] | \
     colors [<palette>|own] [<accent>] | layout <floating|tiling|scrolling> | popup <kind> | refresh [module] | \
     module add <name> before <other> | module remove <name> | \
     --simulate [bar|taskbar|power|popup <kind>]]";
pub(crate) const DEFAULT_DOCK_LENGTH: u32 = 640;

pub(crate) fn config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join(".config/tessos/bar.conf"))
}

pub(crate) fn load_config(path: Option<&Path>) -> Config {
    let Some(path) = path else {
        return SetupPanels::default().to_config();
    };
    if let Ok(text) = std::fs::read_to_string(path) {
        let (config, problems) = tess_bar::parse(&text);
        for problem in problems {
            eprintln!("tess-bar: {}: {problem}", path.display());
        }
        return config;
    }
    SetupPanels::default().to_config()
}

pub(crate) fn apply_env_overrides(bar: &mut BarConfig) {
    if let Some(v) = tess_shell::option("edge")
        && let Some(edge) = Edge::parse(&v)
    {
        bar.edge = edge;
    }
    if let Some(v) = tess_shell::option("mode")
        && let Some(mode) = BarMode::parse(&v)
    {
        bar.mode = mode;
    }
    if let Some(v) = tess_shell::option("display")
        && let Some(display) = DisplayMode::parse(&v)
    {
        bar.display = display;
    }
    if let Some(v) = tess_shell::option("thickness")
        && let Ok(px) = v.parse::<u32>()
        && (16..=200).contains(&px)
    {
        bar.thickness = px;
    }
    if let Some(v) = tess_shell::option("radius")
        && let Some(radius) = Radius::parse(&v)
    {
        bar.radius = radius;
    }
    if let Some(v) = tess_shell::option("exclusive")
        && let Some(ex) = Exclusive::parse(&v)
    {
        bar.exclusive = ex;
    }
    if let Some(v) = tess_shell::option("start") {
        bar.start = v
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
    }
    if let Some(v) = tess_shell::option("center") {
        bar.center = v
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
    }
    if let Some(v) = tess_shell::option("end") {
        bar.end = v
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
    }
}

/// What fixes the bar's surface: when it changes, the bar has to start again.
pub(crate) fn geometry(bar: &BarConfig) -> ((u32, u32), i32, (i32, i32), bool, Edge, BarMode) {
    (
        surface_geometry(bar).0,
        bar.exclusive.pixels(bar.thickness, bar.margin, bar.edge),
        bar.margin,
        transparent(bar),
        bar.edge,
        bar.mode,
    )
}

/// A dock is a panel on a transparent strip; a bar is transparent where it asks to be.
fn transparent(bar: &BarConfig) -> bool {
    bar.transparent || bar.mode == BarMode::Dock
}

fn surface_geometry(bar: &BarConfig) -> ((u32, u32), Anchor) {
    match (bar.mode, bar.edge) {
        (BarMode::Bar, Edge::Top) => (
            (bar.length, bar.thickness),
            Anchor {
                top: true,
                bottom: false,
                left: true,
                right: true,
            },
        ),
        (BarMode::Bar, Edge::Bottom) => (
            (bar.length, bar.thickness),
            Anchor {
                top: false,
                bottom: true,
                left: true,
                right: true,
            },
        ),
        (BarMode::Bar, Edge::Left) => (
            (bar.thickness, bar.length),
            Anchor {
                top: true,
                bottom: true,
                left: true,
                right: false,
            },
        ),
        (BarMode::Bar, Edge::Right) => (
            (bar.thickness, bar.length),
            Anchor {
                top: true,
                bottom: true,
                left: false,
                right: true,
            },
        ),
        (BarMode::Dock, Edge::Top) => (
            (
                if bar.length > 0 {
                    bar.length
                } else {
                    DEFAULT_DOCK_LENGTH
                },
                bar.thickness,
            ),
            Anchor {
                top: true,
                ..Anchor::default()
            },
        ),
        (BarMode::Dock, Edge::Bottom) => (
            (
                if bar.length > 0 {
                    bar.length
                } else {
                    DEFAULT_DOCK_LENGTH
                },
                bar.thickness,
            ),
            Anchor {
                bottom: true,
                ..Anchor::default()
            },
        ),
        (BarMode::Dock, Edge::Left) => (
            (
                bar.thickness,
                if bar.length > 0 {
                    bar.length
                } else {
                    DEFAULT_DOCK_LENGTH
                },
            ),
            Anchor {
                left: true,
                ..Anchor::default()
            },
        ),
        (BarMode::Dock, Edge::Right) => (
            (
                bar.thickness,
                if bar.length > 0 {
                    bar.length
                } else {
                    DEFAULT_DOCK_LENGTH
                },
            ),
            Anchor {
                right: true,
                ..Anchor::default()
            },
        ),
    }
}

fn run_widget() -> Result<(), String> {
    tess_ui::i18n::init();
    let section = tess_shell::section().unwrap_or_else(|| "bar".into());
    let monitor = tess_shell::monitor();
    let path = config_path();
    let config = load_config(path.as_deref());
    let mut bar = config.bars.get(&section).cloned().unwrap_or_else(|| {
        if section == "taskbar" {
            SetupPanels::default()
                .to_config()
                .bars
                .remove("taskbar")
                .unwrap_or_default()
        } else {
            BarConfig::default()
        }
    });
    apply_env_overrides(&mut bar);

    let (size, anchor) = surface_geometry(&bar);
    let exclusive = bar.exclusive.pixels(bar.thickness, bar.margin, bar.edge);
    let margin = bar.margin;
    let transparent = transparent(&bar);
    let vertical = bar.edge.is_vertical();
    let namespace = format!("tess-{section}");

    let mut view = BarView::new(section, monitor, path, config, bar, false);
    // A surface keeps the size it opens with, so a panel that hides gives way to a strip at the
    // edge, which the mouse touches to bring it back.
    loop {
        let (surface, mode) = view.open();
        let configure = move |window: &mut WindowOptions| {
            let Some(layer) = &mut window.linux.layer else {
                return;
            };
            layer.anchor = anchor;
            // One that hides comes out over the windows.
            if mode.hides() && matches!(layer.layer, Layer::Background | Layer::Bottom) {
                layer.layer = Layer::Top;
            }
            if surface == Surface::Strip {
                window.transparent = true;
                layer.exclusive_zone = -1;
                layer.margin = Margin::default();
                return;
            }
            window.transparent = transparent;
            layer.exclusive_zone = if mode.hides() { 0 } else { exclusive };
            layer.margin = Margin {
                top: margin.1,
                bottom: margin.1,
                left: margin.0,
                right: margin.0,
            };
        };
        match surface {
            Surface::Panel => tess_shell::run_with(&mut view, &namespace, size, configure)?,
            Surface::Strip => {
                // As long as the dock itself, which is shorter than its surface.
                let dock = view.dock_length.map(|length| length as u32);
                let size = if vertical {
                    (STRIP, dock.unwrap_or(size.1))
                } else {
                    (dock.unwrap_or(size.0), STRIP)
                };
                tess_shell::run_with(&mut Strip(&mut view), "tess-edge", size, configure)?;
            }
        }
        if !view.reopens() {
            return Ok(());
        }
    }
}

fn run_simulate(section: &str) -> Result<(), String> {
    let config = SetupPanels::default().to_config();
    let mut bar = config.bars.get(section).cloned().unwrap_or_default();
    if bar.mode == BarMode::Bar {
        bar.end.insert(0, "media".into());
    }
    let transparent = transparent(&bar);
    let size = if bar.edge.is_vertical() {
        (bar.thickness.max(48), 720)
    } else if bar.mode == BarMode::Dock {
        (DEFAULT_DOCK_LENGTH, bar.thickness.max(46))
    } else {
        (1280, bar.thickness.max(36))
    };
    let mut view = BarView::new(
        section.to_owned(),
        Some("sim-1".into()),
        None,
        config,
        bar,
        true,
    );
    tess_ui::i18n::init();
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("tess-bar ({section}, simulated)", section = section),
            size,
            transparent,
            ..WindowOptions::default()
        },
        ..AppOptions::default()
    };
    g1::ui::run(&mut view, options).map_err(|e| format!("can't show tess-bar: {e}"))
}

/// Changes `bar.conf`, which running bars follow.
fn change_modules(change: impl Fn(&str) -> String) -> Result<(), String> {
    let path = config_path().ok_or("HOME is not set")?;
    let old = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("can't read {}: {e}", path.display()));
        }
        // Without the file the bar shows the default one.
        text => {
            text.unwrap_or_else(|_| tess_bar::format_config(&SetupPanels::default().to_config()))
        }
    };
    let new = change(&old);
    if new == old {
        return Ok(());
    }
    let write = || {
        std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
        g1::fs::write_atomic(&path, new.as_bytes()).map_err(std::io::Error::other)
    };
    write().map_err(|e| format!("can't write {}: {e}", path.display()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => run_widget(),
        ["power-menu"] => power::run(false),
        ["power", action] => power::ask(action),
        ["popup", kind @ ..] => popup::run(kind, false),
        ["start-menu"] => popup::start_menu(),
        ["theme", words @ ..] => desktop::set_theme(words),
        ["colors", words @ ..] => desktop::set_colors(words),
        ["layout", name] => hypr::set_layout(name),
        ["--simulate", "popup", kind @ ..] => popup::run(kind, true),
        ["apply-look"] => desktop::apply_look(),
        ["start-ai", how] => desktop::start_ai(how),
        ["module", "add", name, "before", other] => {
            change_modules(|text| tess_bar::add_module(text, name, other))
        }
        ["module", "remove", name] => change_modules(|text| tess_bar::remove_module(text, name)),
        ["refresh"] => ipc::broadcast_refresh("").map(|_| ()),
        ["refresh", module] => ipc::broadcast_refresh(module).map(|_| ()),
        ["--simulate"] => run_simulate("bar"),
        ["--simulate", "power"] => power::run(true),
        ["--simulate", section] => run_simulate(section),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-bar: {e}");
            ExitCode::FAILURE
        }
    }
}
