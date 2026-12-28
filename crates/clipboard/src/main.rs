//! `tess-clipboard`, the clipboard history (`Super+V`). One process stays in the session and keeps
//! what was copied in its memory. Another shows it and ends with its window. See
//! `docs/clipboard/index.md`.

#![allow(clippy::print_stderr)]

mod history;
mod paste;
mod view;
mod watch;

use g1::Mutex;
use g1::gpu::{FocusGrab, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ipc::{Call, Conn, Listener, Message};
use g1::ui::AppOptions;
use g1::uic::tr;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use tess_ui::Appearance;

use history::{History, Item};
use view::{Panel, SIZE};

const USAGE: &str = "usage: tess-clipboard [toggle | serve | clear | --simulate]";

fn socket() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    Ok(PathBuf::from(dir).join(format!("tess-clipboard-{display}.sock")))
}

/// Asks the process that keeps the history.
fn ask<T: Message>(request: &str) -> Result<T, String> {
    let conn = Conn::connect(socket()?).map_err(|e| e.to_string())?;
    conn.request(&request.to_owned()).map_err(|e| e.to_string())
}

fn tell(request: &str) -> Result<(), String> {
    ask::<String>(request).map(drop)
}

/// Shows or closes the history, starting the process that keeps it if it is gone.
fn toggle() -> Result<(), String> {
    if tell("toggle").is_ok() {
        return Ok(());
    }
    let program = g1::current_exe().map_err(|e| e.to_string())?;
    Command::new(program)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't start: {e}"))?;
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        std::thread::sleep(Duration::from_millis(20));
        match tell("toggle") {
            Err(e) if Instant::now() > end => return Err(e),
            Err(_) => {}
            Ok(()) => return Ok(()),
        }
    }
}

/// Opens the history, or closes it when it is open. A process of its own gives back what the
/// graphics driver takes when it ends, so nothing of that stays in memory between two uses.
fn show_or_close(open: &mut Option<Open>) -> Result<(), String> {
    if let Some(shown) = open.take()
        && !shown.ended.load(Ordering::Acquire)
    {
        // Dropping its input closes it.
        return Ok(());
    }
    let program = g1::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .arg("show")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't show the history: {e}"))?;
    let ended = Arc::new(AtomicBool::new(false));
    *open = Some(Open {
        _input: child.stdin.take(),
        ended: Arc::clone(&ended),
    });
    std::thread::spawn(move || {
        let _ = child.wait();
        ended.store(true, Ordering::Release);
    });
    Ok(())
}

fn answer(call: &Call, request: &str, shared: &Shared, changed: &Sender<()>) {
    let mut words = request.split(' ');
    let command = words.next().unwrap_or_default();
    let id = words.next().and_then(|id| id.parse().ok()).unwrap_or(0);
    let done = match command {
        "list" => {
            let items = shared.history.lock().items();
            // Fails only if the one asking has gone.
            let _ = call.reply(&items);
            return;
        }
        "thumb" => {
            let thumb = shared.history.lock().thumb(id);
            let _ = call.reply(&thumb);
            return;
        }
        "toggle" => show_or_close(&mut shared.open.lock()),
        "changed" => changed.send(()).map_err(|e| e.to_string()),
        "clear" => {
            shared.history.lock().clear();
            Ok(())
        }
        "remove" => {
            shared.history.lock().remove(id);
            Ok(())
        }
        "copy" | "paste" => {
            let entry = shared.history.lock().get(id);
            entry.map_or(Ok(()), |e| paste::hand_over(&e, command == "paste"))
        }
        _ => Err(format!("unknown request `{command}`")),
    };
    if let Err(e) = done {
        eprintln!("tess-clipboard: {e}");
    }
    let _ = call.reply(&String::new());
}

/// What the threads of the process that keeps the history share.
#[derive(Default)]
struct Shared {
    history: Mutex<History>,
    open: Mutex<Option<Open>>,
}

/// The process that shows the history, which ends with its input.
struct Open {
    _input: Option<ChildStdin>,
    ended: Arc<AtomicBool>,
}

fn serve() -> Result<(), String> {
    tess_ui::i18n::init();
    let listener =
        Listener::bind(socket()?).map_err(|e| format!("can't listen (running?): {e}"))?;
    let shared = Arc::new(Shared::default());
    let (changed, changes) = channel();
    {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || watch::take_in(&changes, &shared.history));
    }
    std::thread::spawn(watch::watch);
    loop {
        let conn = listener.accept().map_err(|e| e.to_string())?;
        let (shared, changed) = (Arc::clone(&shared), changed.clone());
        // Pasting takes a moment, in which others can ask.
        std::thread::spawn(move || {
            while let Some(call) = conn.next_call() {
                if let Ok(Some(request)) = call.recv::<String>() {
                    answer(&call, &request, &shared, &changed);
                }
            }
        });
    }
}

/// Shows what the other process keeps, and tells it what the owner does.
fn show() -> Result<(), String> {
    tess_ui::i18n::init();
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(0);
    });
    let items: Vec<Item> = ask("list")?;
    let history = History::shown(items, |id| ask(&format!("thumb {id}")).ok().flatten());
    let (send, requests) = channel::<String>();
    let teller = std::thread::spawn(move || {
        for request in requests {
            if let Err(e) = tell(&request) {
                eprintln!("tess-clipboard: {e}");
            }
        }
    });
    let mut panel = Panel::new(history, send, Appearance::load());
    show_panel(&mut panel, layer())?;
    let chosen = panel.chosen();
    drop(panel);
    let _ = teller.join();
    // After the window is gone, as the keyboard is the program's again then.
    match chosen {
        Some((id, true)) => tell(&format!("paste {id}")),
        Some((id, false)) => tell(&format!("copy {id}")),
        None => Ok(()),
    }
}

fn layer() -> WindowOptions {
    WindowOptions {
        title: "tess-clipboard".into(),
        size: SIZE,
        transparent: true,
        linux: LinuxOptions {
            layer: Some(LayerOptions {
                layer: Layer::Overlay,
                keyboard: KeyboardInteractivity::OnDemand,
                grab: FocusGrab::CloseOnClick,
                namespace: "tess-clipboard".into(),
                ..LayerOptions::default()
            }),
            ..LinuxOptions::default()
        },
        ..WindowOptions::default()
    }
}

fn show_panel(panel: &mut Panel, window: WindowOptions) -> Result<(), String> {
    let options = AppOptions {
        window,
        ..AppOptions::default()
    };
    g1::ui::run(panel, options).map_err(|e| format!("can't show the history: {e}"))
}

/// Sample entries in an ordinary window. Nothing is read from or put on the clipboard.
fn simulate() -> Result<(), String> {
    tess_ui::i18n::init();
    let (send, _requests) = channel();
    let window = WindowOptions {
        title: tr!("Clipboard history (simulated)"),
        size: SIZE,
        transparent: true,
        ..WindowOptions::default()
    };
    show_panel(
        &mut Panel::new(history::samples(), send, Appearance::load()),
        window,
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] | ["toggle"] => toggle(),
        ["serve"] => serve(),
        ["show"] => show(),
        ["clear"] => tell("clear"),
        // Run by `wl-paste --watch` at each change of the clipboard.
        ["changed"] => {
            let state = std::env::var("CLIPBOARD_STATE").unwrap_or_default();
            if watch::keeps(&state) {
                tell("changed")
            } else {
                Ok(())
            }
        }
        ["--simulate"] => simulate(),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-clipboard: {e}");
            ExitCode::FAILURE
        }
    }
}
