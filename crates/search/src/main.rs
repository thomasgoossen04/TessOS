//! `tess-search`, the Spotlight search widget for TessOS (`Alt+Space`).
//!
//! Managed by `tess-shell` as a layer-shell overlay that closes when something else is clicked. Reads
//! `~/.config/tessos/search.conf` to enable, disable, order and add providers.

#![allow(clippy::print_stderr)]

mod icons;
mod view;

use g1::gpu::{FocusGrab, KeyboardInteractivity, Layer, WindowOptions};
use g1::ui::AppOptions;
use g1::uic::{Mode, ThemePreset, tr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use tess_search::config::{self, SearchConfig};
use tess_search::providers;
use tess_ui::Appearance;
use view::{SpotlightView, Switch};

const SIZE: (u32, u32) = (680, 480);
const USAGE: &str = "usage: tess-search [--prefix <prefix>] | --simulate [--theme <name>] [--light|--dark] [initial-query]";

fn config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join(".config/tessos/search.conf"))
}

fn load_config() -> SearchConfig {
    let Some(path) = config_path() else {
        return SearchConfig::default();
    };
    if !path.exists() {
        let _ = g1::fs::write_atomic(&path, config::TEMPLATE.as_bytes());
        return SearchConfig::default();
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let (cfg, problems) = config::parse(&text);
            for problem in problems {
                eprintln!("tess-search: {}: {problem}", path.display());
            }
            cfg
        }
        Err(_) => SearchConfig::default(),
    }
}

fn format_prefix(prefix: &str) -> String {
    let trimmed = prefix.trim();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with('/') || trimmed.starts_with('=') || trimmed.starts_with('>') {
        format!("{trimmed} ")
    } else {
        format!("/{trimmed} ")
    }
}

fn run_widget(initial_query: &str) -> Result<(), String> {
    tess_ui::i18n::init();
    let switch = Arc::new(Mutex::new(Switch {
        open: true,
        ..Switch::default()
    }));
    let (send, opens) = channel();
    let toggled = Arc::clone(&switch);
    // Some for a persistent widget, which waits to be opened again once it has closed.
    let toggles = tess_shell::listen_toggles(move || {
        let mut switch = toggled.lock().unwrap_or_else(PoisonError::into_inner);
        if switch.open {
            switch.close = true;
            if let Some(waker) = &switch.waker {
                waker.wake();
            }
        } else {
            switch.open = true;
            let _ = send.send(());
        }
    })?;

    let config = load_config();
    let registry = providers::build_registry(&config, false);
    let mut spotlight = SpotlightView::new(config, registry, initial_query, false);
    if toggles.is_some() {
        spotlight.follow(Arc::clone(&switch));
    }
    loop {
        tess_shell::run_with(&mut spotlight, "tess-search", SIZE, |window| {
            window.transparent = true;
            if let Some(layer) = &mut window.linux.layer {
                if layer.layer == Layer::Bottom {
                    layer.layer = Layer::Overlay;
                }
                layer.keyboard = KeyboardInteractivity::OnDemand;
                layer.grab = FocusGrab::CloseOnClick;
            }
        })?;
        if toggles.is_none() {
            return Ok(());
        }
        *switch.lock().unwrap_or_else(PoisonError::into_inner) = Switch::default();
        if opens.recv().is_err() {
            return Ok(());
        }
        spotlight = spotlight.reopened(load_config(), initial_query);
    }
}

fn run_simulate(args: &[&str]) -> Result<(), String> {
    let mut look = Appearance::load();
    let mut query_parts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--theme" => {
                let Some(name) = args.get(i + 1) else {
                    return Err(USAGE.into());
                };
                look.preset = ThemePreset::from_name(name).ok_or_else(|| {
                    let names: Vec<_> = ThemePreset::ALL.iter().map(|p| p.name()).collect();
                    format!("unknown theme `{name}` (available: {})", names.join(", "))
                })?;
                i += 2;
            }
            "--light" => {
                look.mode = Mode::Light;
                i += 1;
            }
            "--dark" => {
                look.mode = Mode::Dark;
                i += 1;
            }
            other => {
                query_parts.push(other);
                i += 1;
            }
        }
    }
    tess_ui::i18n::init();
    let initial_query = query_parts.join(" ");
    let config = load_config();
    let registry = providers::build_registry(&config, true);
    let mut spotlight =
        SpotlightView::with_appearance(config, registry, &initial_query, look, true);
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("tess-search (simulated)"),
            size: SIZE,
            transparent: true,
            ..WindowOptions::default()
        },
        ..AppOptions::default()
    };
    g1::ui::run(&mut spotlight, options).map_err(|e| format!("can't show tess-search: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let env_prefix = tess_shell::option("prefix").unwrap_or_default();
    let result = match args.as_slice() {
        [] => run_widget(&format_prefix(&env_prefix)),
        ["--prefix", prefix] => run_widget(&format_prefix(prefix)),
        ["--simulate", rest @ ..] => run_simulate(rest),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-search: {e}");
            ExitCode::FAILURE
        }
    }
}
