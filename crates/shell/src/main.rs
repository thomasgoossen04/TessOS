//! `tess-shell`, the widget host: runs the widgets `shell.conf` names, on the monitors it names,
//! and follows changes of the config, the theme and the monitors.

#![allow(clippy::print_stderr)]

mod config;
mod dim;
mod fill;
mod lock;
mod supervisor;
mod x11;
mod x11_drag;
mod x11_look;
mod x11_scale;

use g1::gpu::Monitors;
use g1::ipc::{Call, Conn, Listener};
use g1::uic::tr;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use supervisor::Supervisor;
use tess_ui::Appearance;

/// How long a change of the config or a widget's end may wait to be seen.
const TICK: Duration = Duration::from_millis(200);

const USAGE: &str = "usage: tess-shell [toggle <widget> | lock | suspend | suspend-on-battery | idle |\n     \
     fill-width | dim <monitor> | undim <monitor> | saver [<monitor>] |\n     \
     unsaver [<monitor>] | standby <monitor> | wake <monitor> | displays-off]";

/// What ends the main loop's wait.
enum Wake {
    /// A request to the running shell, and the call its answer goes to.
    Request(String, Call),
    /// The names of the monitors, after a change.
    Monitors(Vec<String>),
    /// The compositor is gone.
    Lost(String),
}

fn socket() -> Result<PathBuf, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    Ok(Path::new(&runtime).join(format!("tess-shell-{display}.sock")))
}

/// Asks the running shell to show or hide a widget.
fn toggle(name: &str) -> Result<(), String> {
    let conn = Conn::connect(socket()?).map_err(|e| format!("tess-shell is not running: {e}"))?;
    let answer: String = conn
        .request(&name.to_string())
        .map_err(|e| format!("tess-shell gave no answer: {e}"))?;
    if answer.is_empty() {
        Ok(())
    } else {
        Err(answer)
    }
}

/// Takes requests from `tess-shell toggle` in the background.
fn listen(send: Sender<Wake>) -> Result<(), String> {
    let listener =
        Listener::bind(socket()?).map_err(|e| format!("can't take requests (running?): {e}"))?;
    std::thread::spawn(move || {
        while let Ok(conn) = listener.accept() {
            let send = send.clone();
            std::thread::spawn(move || {
                while let Some(call) = conn.next_call() {
                    if let Ok(Some(name)) = call.recv::<String>()
                        && send.send(Wake::Request(name, call)).is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    Ok(())
}

/// Reports the monitors now and after every change, from a thread of its own, so that waiting for
/// them doesn't delay a request. The first monitor's scale is that of X11 programs.
fn watch_monitors(send: Sender<Wake>) {
    let scales = x11_scale::follow();
    std::thread::spawn(move || {
        let lost = |e| format!("lost the compositor: {e}");
        let mut monitors = match Monitors::open() {
            Ok(monitors) => monitors,
            Err(e) => {
                let _ = send.send(Wake::Lost(format!("can't list the monitors: {e}")));
                return;
            }
        };
        let mut events = Vec::new();
        loop {
            if let Some(first) = monitors.list().first() {
                // Fails only if X11 programs are not to be scaled.
                let _ = scales.send(first.scale);
            }
            let names = monitors.list().iter().map(|m| m.name.clone()).collect();
            if send.send(Wake::Monitors(names)).is_err() {
                return;
            }
            events.clear();
            while events.is_empty() {
                if let Err(e) = monitors.wait_events(&mut events, Duration::from_secs(3600)) {
                    let _ = send.send(Wake::Lost(lost(e)));
                    return;
                }
            }
        }
    });
}

fn serve() -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    // Before the config is read, so that the widgets start as it then says.
    let migrated = tess_shell::migrate::run(Path::new(&home));
    for change in migrated.changed {
        eprintln!("tess-shell: {change}");
    }
    for problem in migrated.problems {
        eprintln!("tess-shell: can't bring the config up to date: {problem}");
    }
    let folder = Path::new(&home).join(".config/tessos");
    let file = folder.join("shell.conf");
    let (send, inbox) = channel();
    listen(send.clone())?;
    if !file.exists() {
        g1::fs::write_atomic(&file, config::TEMPLATE.as_bytes())
            .map_err(|e| format!("can't write {}: {e}", file.display()))?;
    }
    // Watches the folder, which holds the owner's theme too.
    let mut watcher = g1::fs::Watcher::new(&folder)
        .map_err(|e| format!("can't watch {}: {e}", folder.display()))?;
    watch_monitors(send);
    x11_drag::follow();
    let mut names = match inbox.iter().find(|w| !matches!(w, Wake::Request(..))) {
        Some(Wake::Monitors(names)) => names,
        Some(Wake::Lost(e)) => return Err(e),
        _ => return Err("can't list the monitors".into()),
    };

    let mut supervisor = Supervisor::default();
    let mut toggled = BTreeSet::new();
    let mut widgets = Vec::new();
    let mut theme = String::new();
    let mut text = None;
    let mut changed = true;
    loop {
        if changed {
            let new = std::fs::read_to_string(&file).unwrap_or_default();
            if text.as_ref() != Some(&new) {
                let (parsed, problems) = config::parse(&new);
                for problem in problems {
                    eprintln!("tess-shell: {}: {problem}", file.display());
                }
                widgets = parsed;
                toggled.clear();
                text = Some(new);
            }
            theme = Appearance::load().file();
        }
        supervisor.want(supervisor::wanted(&widgets, &names, &toggled, &theme));
        for name in supervisor.tend(&toggled, &theme) {
            toggled.remove(&name);
        }

        let mut wake = inbox.recv_timeout(TICK).ok();
        changed = false;
        while let Ok(Some(_)) = watcher.try_next() {
            changed = true;
        }
        while let Some(next) = wake.take() {
            wake = inbox.try_recv().ok();
            let (name, call) = match next {
                Wake::Request(name, call) => (name, call),
                Wake::Monitors(new) => {
                    names = new;
                    continue;
                }
                Wake::Lost(e) => return Err(e),
            };
            let answer = if let Some(widget) = widgets.iter().find(|w| w.name == name) {
                if widget.persistent && supervisor.is_running(&name) {
                    let forwarded = supervisor::toggle_socket_for(&name)
                        .and_then(|sock| Conn::connect(sock).ok())
                        .and_then(|conn| conn.request::<_, String>(&"toggle".to_string()).ok())
                        .is_some();
                    if !forwarded && !toggled.remove(&name) {
                        toggled.insert(name);
                    }
                } else if !toggled.remove(&name) {
                    toggled.insert(name);
                }
                String::new()
            } else {
                format!("there is no widget `{name}` in {}", file.display())
            };
            // Fails only if the one asking has gone.
            let _ = call.reply(&answer);
        }
    }
}

fn say_not_suspended(problem: &str) {
    tess_ui::i18n::init();
    let told = std::process::Command::new("notify-send")
        .args([
            "--app-name",
            "TessOS",
            "--",
            &tr!("Suspend didn't work"),
            problem,
        ])
        .status();
    // There is nowhere else to say it.
    drop(told);
}

/// Runs Hypridle in this process's place.
fn idle() -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let error = tess_shell::idle::start(Path::new(&home));
    Err(format!("can't start Hypridle: {error}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => serve(),
        ["toggle", name] => toggle(name),
        ["lock"] => lock::lock(),
        ["suspend-on-battery"] if !tess_shell::battery::discharging() => Ok(()),
        // The shortcut, the popups, Hypridle and the battery warning throw the output away.
        ["suspend" | "suspend-on-battery"] => lock::suspend().inspect_err(|e| say_not_suspended(e)),
        ["idle"] => idle(),
        ["fill-width"] => fill::run(),
        // The screen saver that the owner started stays.
        ["displays-off"] | ["dim" | "standby", _] if dim::kept_on() => Ok(()),
        ["displays-off"] => dim::displays_off(),
        ["dim", monitor] => dim::dim(monitor),
        ["undim", monitor] => dim::end(dim::DIM, monitor),
        ["saver"] => dim::saver_everywhere(),
        ["unsaver"] => dim::end_everywhere(),
        ["saver", monitor] => dim::saver(monitor),
        ["unsaver", monitor] => dim::end(dim::SAVER, monitor),
        // Off first, so that the desktop doesn't show for a moment.
        ["standby", monitor] => {
            dim::switch(monitor, false).and_then(|()| dim::end(dim::SAVER, monitor))
        }
        ["wake", monitor] => dim::switch(monitor, true),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-shell: {e}");
            ExitCode::FAILURE
        }
    }
}
