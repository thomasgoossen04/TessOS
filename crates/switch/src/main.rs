//! `tess-switch`, the window switcher (`Alt+Tab`). One process stays in the session. The shortcuts
//! send it `next` and `back`, and letting go of Alt sends `done`; it passes them on to a process
//! that shows the windows and ends with them. See `docs/switch/index.md`.

#![allow(clippy::print_stderr)]

mod previews;
mod view;
mod windows;

use g1::Mutex;
use g1::gpu::{KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ipc::{Conn, Listener};
use g1::ui::{AppOptions, Waker};
use g1::uic::tr;
use std::io::Write;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use tess_bar::icons::IconCache;
use tess_ui::Appearance;

use previews::Previews;
use view::{SIZE, Switcher};
use windows::Window;

const USAGE: &str = "usage: tess-switch next | back | done | serve | --simulate";
/// A tap shorter than this goes to the previous window without showing anything.
const TAP: Duration = Duration::from_millis(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Next,
    Back,
    /// The key that holds the switcher open was let go.
    Done,
}

impl Order {
    fn parse(name: &str) -> Option<Order> {
        match name {
            "next" => Some(Order::Next),
            "back" => Some(Order::Back),
            "done" => Some(Order::Done),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Order::Next => "next",
            Order::Back => "back",
            Order::Done => "done",
        }
    }
}

/// Wakes the window once it is open.
type Wake = Arc<Mutex<Waker>>;

fn socket() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    Ok(PathBuf::from(dir).join(format!("tess-switch-{display}.sock")))
}

/// Hands an order to the running switcher, starting it for the first one.
fn send(name: &str) -> Result<(), String> {
    let socket = socket()?;
    let end = Instant::now() + Duration::from_secs(2);
    let mut started = name == "done";
    loop {
        if let Ok(conn) = Conn::connect(&socket) {
            let sent = conn.request::<_, String>(&name.to_owned());
            return sent.map(drop).map_err(|e| e.to_string());
        }
        if !started {
            started = true;
            let program = g1::current_exe().map_err(|e| e.to_string())?;
            Command::new(program)
                .arg("serve")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .map_err(|e| format!("can't start: {e}"))?;
        }
        if Instant::now() > end {
            return Err("the switcher doesn't answer".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Passes the orders on to the process that shows the windows. One of its own gives back what the
/// graphics driver takes when it ends, so nothing of that stays in memory between two uses.
struct Shower(Option<ChildStdin>);

impl Shower {
    fn pass(&mut self, order: Order) -> std::io::Result<()> {
        let line = [order.name(), "\n"].concat();
        let sent = match &mut self.0 {
            Some(pipe) => pipe.write_all(line.as_bytes()).is_ok(),
            None => false,
        };
        if order == Order::Done {
            // What follows is for another one, also while this one closes.
            self.0 = None;
        } else if !sent {
            let mut child = Command::new(g1::current_exe()?)
                .arg("show")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()?;
            self.0 = child.stdin.take();
            std::thread::spawn(move || child.wait());
            if let Some(pipe) = &mut self.0 {
                pipe.write_all(line.as_bytes())?;
            }
        }
        Ok(())
    }
}

fn serve() -> Result<(), String> {
    let listener =
        Listener::bind(socket()?).map_err(|e| format!("can't listen (running?): {e}"))?;
    let mut shower = Shower(None);
    loop {
        let conn = listener.accept().map_err(|e| e.to_string())?;
        while let Some(call) = conn.next_call() {
            let Ok(Some(name)) = call.recv::<String>() else {
                continue;
            };
            if let Some(order) = Order::parse(&name)
                && let Err(e) = shower.pass(order)
            {
                eprintln!("tess-switch: can't show the windows: {e}");
            }
            let _ = call.reply(&String::new());
        }
    }
}

/// Icons that wake the window that is open.
fn icons(wake: &Wake) -> IconCache {
    let mut icons = IconCache::default();
    let wake = Arc::clone(wake);
    icons.start(Waker::new(move || wake.lock().wake()));
    icons
}

/// Shows the windows and follows the orders on standard input.
fn follow() -> Result<(), String> {
    let (send, orders) = channel();
    let wake = Wake::default();
    {
        let wake = Arc::clone(&wake);
        std::thread::spawn(move || {
            for order in std::io::stdin().lines().map_while(Result::ok) {
                if let Some(order) = Order::parse(&order) {
                    let _ = send.send(order);
                    wake.lock().wake();
                }
            }
        });
    }
    let Ok(order) = orders.recv() else {
        return Ok(());
    };
    let (windows, focused) = windows::open();
    let Some(selected) = first(order, windows.len(), focused) else {
        return Ok(());
    };
    let mut icons = icons(&wake);
    // They load while a tap is waited for.
    for window in &windows {
        icons.get(&window.class);
    }
    switch(&orders, &wake, &mut icons, windows, selected)
}

/// Where switching starts among `count` windows, the one used last first. `focused` says whether
/// that one has the keyboard, and not an empty workspace.
fn first(order: Order, count: usize, focused: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match order {
        Order::Back => last,
        _ if focused => last.min(1),
        _ => 0,
    })
}

fn step(order: Order, selected: usize, count: usize) -> usize {
    match order {
        Order::Next => (selected + 1) % count,
        Order::Back => (selected + count - 1) % count,
        Order::Done => selected,
    }
}

fn switch(
    orders: &Receiver<Order>,
    wake: &Wake,
    icons: &mut IconCache,
    windows: Vec<Window>,
    mut selected: usize,
) -> Result<(), String> {
    let end = Instant::now() + TAP;
    while let Ok(order) = orders.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if order == Order::Done {
            windows[selected].activate();
            return Ok(());
        }
        selected = step(order, selected, windows.len());
    }
    tess_ui::i18n::init();
    let previews = Previews::start(&windows, selected, wake);
    let look = Appearance::load();
    let mut view = Switcher::new(windows, selected, look, icons, previews, orders, wake);
    let window = WindowOptions {
        title: "tess-switch".into(),
        size: SIZE,
        transparent: true,
        linux: LinuxOptions {
            layer: Some(LayerOptions {
                layer: Layer::Overlay,
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::Exclusive,
                namespace: "tess-switch".into(),
                ..LayerOptions::default()
            }),
            ..LinuxOptions::default()
        },
        ..WindowOptions::default()
    };
    show(&mut view, window)?;
    // After the switcher is gone, as Hyprland gives the keyboard back to the old window then.
    if let Some(window) = view.chosen() {
        window.activate();
    }
    Ok(())
}

fn show(view: &mut Switcher, window: WindowOptions) -> Result<(), String> {
    let options = AppOptions {
        window,
        ..AppOptions::default()
    };
    g1::ui::run(view, options).map_err(|e| format!("can't show the windows: {e}"))
}

/// Sample windows in an ordinary window, where Tab goes on and Enter chooses.
fn simulate() -> Result<(), String> {
    tess_ui::i18n::init();
    let (_send, orders) = channel();
    let wake = Wake::default();
    let mut icons = icons(&wake);
    let look = Appearance::load();
    let windows = windows::samples();
    let previews = Previews::samples(&windows);
    let mut view = Switcher::new(windows, 1, look, &mut icons, previews, &orders, &wake);
    show(
        &mut view,
        WindowOptions {
            title: tr!("Window switcher (simulated)"),
            size: SIZE,
            ..WindowOptions::default()
        },
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["serve"] => serve(),
        ["show"] => follow(),
        ["--simulate"] => simulate(),
        [name] if Order::parse(name).is_some() => send(name),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-switch: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_goes_to_the_previous_window() {
        assert_eq!(first(Order::Next, 3, true), Some(1));
        assert_eq!(first(Order::Next, 3, false), Some(0));
        assert_eq!(first(Order::Back, 3, true), Some(2));
        assert_eq!(first(Order::Next, 1, true), Some(0));
        assert_eq!(first(Order::Next, 0, false), None);
    }

    #[test]
    fn steps_go_around() {
        assert_eq!(step(Order::Next, 2, 3), 0);
        assert_eq!(step(Order::Back, 0, 3), 2);
    }
}
