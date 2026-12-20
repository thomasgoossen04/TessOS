//! `tess-search`, the Spotlight search widget for TessOS (`Alt+Space`).
//!
//! Managed by `tess-shell` as a layer-shell overlay with exclusive keyboard focus. Reads
//! `~/.config/tessos/search.conf` to enable, disable, order and add providers.

#![allow(clippy::print_stderr)]

mod view;

use g1::gpu::{KeyboardInteractivity, Layer, WindowOptions};
use g1::ui::AppOptions;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tess_search::config::{self, SearchConfig};
use tess_search::providers;
use view::SpotlightView;

const SIZE: (u32, u32) = (680, 480);
const USAGE: &str = "usage: tess-search [--prefix <prefix>] | --simulate [initial-query]";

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
    let config = load_config();
    let registry = providers::build_registry(&config, false);
    let mut spotlight = SpotlightView::new(config, registry, initial_query, false);
    tess_shell::run_with(&mut spotlight, "tess-search", SIZE, |window| {
        window.transparent = true;
        if let Some(layer) = &mut window.linux.layer {
            if layer.layer == Layer::Bottom {
                layer.layer = Layer::Overlay;
            }
            layer.keyboard = KeyboardInteractivity::Exclusive;
        }
    })
}

fn run_simulate(initial_query: &str) -> Result<(), String> {
    tess_ui::avoid_broken_vulkan()?;
    let config = load_config();
    let registry = providers::build_registry(&config, true);
    let mut spotlight = SpotlightView::new(config, registry, initial_query, true);
    let options = AppOptions {
        window: WindowOptions {
            title: "tess-search (simulated)".into(),
            size: SIZE,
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
        ["--simulate"] => run_simulate(""),
        ["--simulate", rest @ ..] => run_simulate(&rest.join(" ")),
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
