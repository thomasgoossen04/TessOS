//! `tess-chat`, the Tess AI widget (`Super+T`).
//!
//! Opens as a spotlight-like input and expands into a persistent chat window with streamed
//! answers, past conversations and inline action approvals. Closing the window keeps the session
//! running in the background and `tess-shell toggle tess` brings it back.

#![allow(clippy::print_stderr)]

mod view;
mod worker;

use g1::gpu::{FocusGrab, KeyboardInteractivity, Layer, WindowOptions};
use g1::ui::AppOptions;
use g1::uic::{Mode, ThemePreset, tr};
use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tess_agent::Strata;
use tess_chat::history;
use view::ChatView;
use worker::{AgentHandle, WorkerConfig};

const SPOTLIGHT_SIZE: (u32, u32) = (680, 128);
const CHAT_SIZE: (u32, u32) = (820, 620);

const USAGE: &str = "usage: tess-chat [--simulate] [--real] [--host <ip>] [--port <port>] [--model <name>] [--theme <name>] [--light|--dark]";

#[derive(Clone, Copy, Default)]
struct ThemeOverrides {
    preset: Option<ThemePreset>,
    mode: Option<Mode>,
}

impl ThemeOverrides {
    fn apply(self, look: &mut tess_ui::Appearance) {
        if let Some(preset) = self.preset {
            look.preset = preset;
        }
        if let Some(mode) = self.mode {
            look.mode = mode;
        }
    }
}

struct Options {
    simulate: bool,
    real_actions: bool,
    host: Option<IpAddr>,
    port: Option<u16>,
    model: Option<String>,
    theme: ThemeOverrides,
}

fn parse_args(args: &[&str]) -> Result<Options, String> {
    let mut opts = Options {
        simulate: false,
        real_actions: false,
        host: None,
        port: None,
        model: None,
        theme: ThemeOverrides::default(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--simulate" => {
                opts.simulate = true;
                i += 1;
            }
            "--real" => {
                opts.real_actions = true;
                i += 1;
            }
            "--host" => {
                let raw = args.get(i + 1).ok_or(USAGE)?;
                opts.host = Some(raw.parse().map_err(|_| format!("invalid host `{raw}`"))?);
                i += 2;
            }
            "--port" => {
                let raw = args.get(i + 1).ok_or(USAGE)?;
                opts.port = Some(raw.parse().map_err(|_| format!("invalid port `{raw}`"))?);
                i += 2;
            }
            "--model" => {
                let raw = args.get(i + 1).ok_or(USAGE)?;
                opts.model = Some((*raw).into());
                i += 2;
            }
            "--theme" => {
                let raw = args.get(i + 1).ok_or(USAGE)?;
                opts.theme.preset = Some(ThemePreset::from_name(raw).ok_or_else(|| {
                    let names: Vec<_> = ThemePreset::ALL.iter().map(|p| p.name()).collect();
                    format!("unknown theme `{raw}` (available: {})", names.join(", "))
                })?);
                i += 2;
            }
            "--light" => {
                opts.theme.mode = Some(Mode::Light);
                i += 1;
            }
            "--dark" => {
                opts.theme.mode = Some(Mode::Dark);
                i += 1;
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(opts)
}

fn resolve_worker_config(opts: &Options) -> Result<WorkerConfig, String> {
    let saved = Strata::load_saved().map_err(|e| e.to_string())?;
    let mut server: SocketAddr = saved
        .as_ref()
        .map(|s| s.server)
        .unwrap_or_else(|| ([127, 0, 0, 1], 8080).into());
    if let Some(host) = opts.host {
        server.set_ip(host);
    }
    if let Some(port) = opts.port {
        server.set_port(port);
    }
    let model = opts.model.clone().or_else(|| saved.map(|s| s.model));
    // The tools' relative paths start at the home folder, wherever the shell was started.
    let base_dir = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .ok_or("HOME is not set")?;
    Ok(WorkerConfig {
        server,
        model,
        base_dir,
        simulate_actions: opts.simulate && !opts.real_actions,
    })
}

fn run(opts: Options) -> Result<(), String> {
    tess_ui::i18n::init();
    let worker_config = resolve_worker_config(&opts)?;
    let agent = Arc::new(AgentHandle::start(worker_config, history::default_path()));
    let toggle_requested = Arc::new(AtomicBool::new(false));

    let toggle_rx = if opts.simulate {
        None
    } else {
        let flag = Arc::clone(&toggle_requested);
        let wake_agent = Arc::clone(&agent);
        tess_shell::listen_toggles(move || {
            flag.store(true, Ordering::SeqCst);
            wake_agent.wake();
        })?
    };

    loop {
        toggle_requested.store(false, Ordering::SeqCst);
        let expanded = agent.state.lock().expect("state").expanded;
        let size = if expanded { CHAT_SIZE } else { SPOTLIGHT_SIZE };
        let mut view = ChatView::new(
            opts.theme,
            Arc::clone(&agent),
            expanded,
            Arc::clone(&toggle_requested),
            opts.simulate,
        );

        if opts.simulate {
            let options = AppOptions {
                window: WindowOptions {
                    title: tr!("Tess (simulated)"),
                    size,
                    transparent: true,
                    ..WindowOptions::default()
                },
                ..AppOptions::default()
            };
            g1::ui::run(&mut view, options).map_err(|e| format!("can't show tess-chat: {e}"))?;
        } else {
            tess_shell::run_with(&mut view, "tess-chat", size, |window| {
                window.transparent = true;
                if let Some(layer) = &mut window.linux.layer {
                    if layer.layer == Layer::Bottom {
                        layer.layer = Layer::Overlay;
                    }
                    layer.keyboard = KeyboardInteractivity::OnDemand;
                    layer.grab = FocusGrab::UntilClick;
                }
            })?;
        }

        if view.wants_expand() {
            continue;
        }
        drop(view);
        let Some(rx) = &toggle_rx else {
            break;
        };
        // Window is hidden; keep the session running and wait for the next Super+T toggle.
        while rx.try_recv().is_ok() {}
        if rx.recv().is_err() {
            break;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match parse_args(&args).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-chat: {e}");
            ExitCode::FAILURE
        }
    }
}
