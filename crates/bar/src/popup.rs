//! Popups that open from the bar: the start menu, quick settings, power, AI, calendar, sound, what plays,
//! network, tray menus and the dock's app menu. Each runs as its own process (`tess-bar popup <kind>`) on a transparent
//! overlay over the whole monitor that takes the mouse only on its panel, and closes when something
//! else is clicked. Opening the popup that is already open closes it, and opening another replaces it.

mod ai;
mod media;
mod power;
mod quick;
mod spotify;

use crate::power as power_menu;
use crate::system;
use crate::tray::TrayItem;
use g1::dbus::{Connection, Value};
use g1::gpu::{
    Anchor, FocusGrab, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions,
};
use g1::ipc::{Conn, Listener};
use g1::ui::{
    Align, AppOptions, Color, Cx, Element, Justify, Key, Motion, Rect, Shadows, Size, TextField,
    View, Waker, column, div, image, label, row, scroll_y, spacer,
};
use g1::uic::{
    ThemeColors, UiIcon, card, current_theme, ornate, slider, text_field, tr, trn, ui_icon_styled,
};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};
use tess_bar::audio::{self, Audio, Change, Side};
use tess_bar::icons::{AppIcon, DesktopApp, IconCache};
use tess_bar::{BarConfig, BarMode, Edge, SetupPanels, StartMenuConfig, StartMenuStyle, wifi};
use tess_ui::Appearance;

/// Where the bar and the item that opened the popup are: `edge dock thickness margin-x margin-y
/// length x y width height`.
const AT: &str = "TESS_POPUP_AT";
const MONITOR: &str = "TESS_POPUP_MONITOR";
const GAP: f32 = 6.0;
/// The press that clears a popup's focus grab may also reach its own button on the bar, which
/// leaves it closed for this long.
const CLICK: Duration = Duration::from_millis(250);
/// Opacity below which a closing popup finishes and removes its surface.
const CLOSE_EPSILON: f32 = 0.02;
/// An empty input region so clicks pass through while a popup measures or fades out.
const NO_INPUT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 0.0,
    height: 0.0,
};

/// A popup and what it needs to know.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Popup {
    Start,
    Calendar,
    Audio,
    Media,
    Network,
    Quick,
    Ai,
    Power,
    Tray(TrayItem),
    /// The dock's menu for an app: its windows' addresses, and whether it is pinned.
    App {
        key: String,
        name: String,
        launch: String,
        pinned: bool,
        windows: Vec<String>,
    },
}

impl Popup {
    /// Says which popup is open, so the same click closes it.
    fn tag(&self) -> String {
        match self {
            Popup::Start => "start".into(),
            Popup::Calendar => "calendar".into(),
            Popup::Audio => "audio".into(),
            Popup::Media => "media".into(),
            Popup::Network => "network".into(),
            Popup::Quick => "quick".into(),
            Popup::Ai => "ai".into(),
            Popup::Power => "power".into(),
            Popup::Tray(item) => format!("tray:{}", item.id),
            Popup::App { key, .. } => format!("app:{key}"),
        }
    }

    fn args(&self) -> Vec<String> {
        let mut args = vec!["popup".to_owned()];
        match self {
            Popup::Start => args.push("start".into()),
            Popup::Calendar => args.push("calendar".into()),
            Popup::Audio => args.push("audio".into()),
            Popup::Media => args.push("media".into()),
            Popup::Network => args.push("network".into()),
            Popup::Quick => args.push("quick".into()),
            Popup::Ai => args.push("ai".into()),
            Popup::Power => args.push("power".into()),
            Popup::Tray(item) => {
                args.extend(["tray".into(), item.service.clone(), item.path.clone()]);
                args.push(item.menu.clone().unwrap_or_default());
                args.push(item.title.clone());
            }
            Popup::App {
                key,
                name,
                launch,
                pinned,
                windows,
            } => {
                args.extend(["app".into(), key.clone(), name.clone(), launch.clone()]);
                args.push(pinned.to_string());
                args.push(windows.join(","));
            }
        }
        args
    }

    fn parse(args: &[&str]) -> Option<Popup> {
        Some(match args {
            ["start"] => Popup::Start,
            ["calendar"] => Popup::Calendar,
            ["audio"] => Popup::Audio,
            ["media"] => Popup::Media,
            ["network"] => Popup::Network,
            ["quick"] => Popup::Quick,
            ["ai"] => Popup::Ai,
            ["power"] => Popup::Power,
            ["tray", service, path, menu, title] => Popup::Tray(TrayItem {
                id: format!("{service}{path}"),
                service: (*service).into(),
                path: (*path).into(),
                title: (*title).into(),
                icon_name: String::new(),
                pixmap: None,
                passive: false,
                menu: (!menu.is_empty()).then(|| (*menu).into()),
                owner: String::new(),
            }),
            ["app", key, name, launch, pinned, windows] => Popup::App {
                key: (*key).into(),
                name: (*name).into(),
                launch: (*launch).into(),
                pinned: *pinned == "true",
                windows: windows
                    .split(',')
                    .filter(|w| !w.is_empty())
                    .map(ToOwned::to_owned)
                    .collect(),
            },
            _ => return None,
        })
    }

    fn width(&self, start: &StartMenuConfig) -> f32 {
        match self {
            Popup::Start if start.style == StartMenuStyle::Mac => 290.0,
            Popup::Start => 540.0,
            Popup::Calendar => 300.0,
            Popup::Audio => 330.0,
            Popup::Media => 348.0,
            Popup::Network => 340.0,
            Popup::Quick => 380.0,
            Popup::Ai => 320.0,
            Popup::Power => 340.0,
            Popup::Tray(_) => 270.0,
            Popup::App { .. } => 250.0,
        }
    }
}

/// The bar the popup belongs to and the item it opened from.
#[derive(Debug, Clone, Copy, PartialEq)]
struct At {
    edge: Edge,
    dock: bool,
    thickness: f32,
    margin: (f32, f32),
    length: f32,
    item: Rect,
}

impl At {
    fn format(&self) -> String {
        let r = self.item;
        format!(
            "{} {} {} {} {} {} {} {} {} {}",
            self.edge.name(),
            self.dock,
            self.thickness,
            self.margin.0,
            self.margin.1,
            self.length,
            r.x,
            r.y,
            r.width,
            r.height
        )
    }

    fn parse(text: &str) -> Option<At> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        let [edge, dock, rest @ ..] = parts.as_slice() else {
            return None;
        };
        let n: Vec<f32> = rest.iter().filter_map(|v| v.parse().ok()).collect();
        let [thickness, mx, my, length, x, y, w, h] = n.as_slice() else {
            return None;
        };
        Some(At {
            edge: Edge::parse(edge)?,
            dock: *dock == "true",
            thickness: *thickness,
            margin: (*mx, *my),
            length: *length,
            item: Rect::new(*x, *y, *w, *h),
        })
    }

    /// The top left corner of a `panel` sized popup on a `screen` sized monitor: next to the
    /// bar, centered on the item and kept on the screen. The bar's sizes are surface pixels,
    /// which `zoom` turns into layout units; the item's place already is in them.
    fn place(&self, screen: Size, panel: Size, zoom: f32) -> (f32, f32) {
        let zoom = zoom.max(0.1);
        let clamp = |v: f32, room: f32, size: f32| v.clamp(8.0, (room - size - 8.0).max(8.0));
        let (thickness, length) = (self.thickness / zoom, self.length / zoom);
        let margin = (self.margin.0 / zoom, self.margin.1 / zoom);
        let away = thickness + GAP;
        if self.edge.is_vertical() {
            let origin = if self.dock {
                (screen.height - length) / 2.0
            } else {
                margin.1
            };
            let y = clamp(
                origin + self.item.y + self.item.height / 2.0 - panel.height / 2.0,
                screen.height,
                panel.height,
            );
            let x = match self.edge {
                Edge::Left => margin.0 + away,
                _ => screen.width - margin.0 - away - panel.width,
            };
            (x, y)
        } else {
            let origin = if self.dock {
                (screen.width - length) / 2.0
            } else {
                margin.0
            };
            let x = clamp(
                origin + self.item.x + self.item.width / 2.0 - panel.width / 2.0,
                screen.width,
                panel.width,
            );
            let y = match self.edge {
                Edge::Top => margin.1 + away,
                _ => screen.height - margin.1 - away - panel.height,
            };
            (x, y)
        }
    }
}

fn state_path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join("tess-bar-popup"))
}

fn close_socket_path(pid: u32) -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join(format!("tess-bar-popup-{pid}.sock")))
}

/// Removes the popup's close socket when the process exits.
struct SocketGuard(Option<PathBuf>);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The panel a popup belongs to, as the second line of its state names it.
fn panel_name(section: &str, monitor: Option<&str>) -> String {
    format!("{section}@{}", monitor.unwrap_or_default())
}

/// Whether `/proc/<pid>/stat` belongs to a live `tess-bar` process (not a zombie or dead one).
fn is_alive_bar(stat: &str) -> bool {
    let Some((head, tail)) = stat.rsplit_once(')') else {
        return false;
    };
    let Some((_, comm)) = head.split_once('(') else {
        return false;
    };
    let state = tail.split_whitespace().next();
    comm == "tess-bar" && !matches!(state, Some("Z" | "X" | "x") | None)
}

/// The open popup's process, tag and panel.
fn read_open() -> Option<(u32, String, String)> {
    let text = std::fs::read_to_string(state_path()?).ok()?;
    let (pid, tag, panel) = parse_state(&text)?;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    is_alive_bar(&stat).then_some((pid, tag, panel))
}

fn parse_state(text: &str) -> Option<(u32, String, String)> {
    let (first, panel) = text.split_once('\n').unwrap_or((text, ""));
    let (pid, tag) = first.trim().split_once(' ')?;
    Some((pid.parse().ok()?, tag.to_owned(), panel.trim().to_owned()))
}

/// Removes the state file when it still names `pid`.
fn clear_state_for(pid: u32) {
    let Some(path) = state_path() else {
        return;
    };
    if let Ok(text) = std::fs::read_to_string(&path)
        && text.starts_with(&format!("{pid} "))
    {
        let _ = std::fs::remove_file(path);
    }
}

/// Records that `pid` (showing `tag`) just closed because a click outside cleared its focus grab.
fn mark_closed_by_grab(pid: u32, tag: &str) {
    let Some(path) = state_path() else {
        return;
    };
    if let Ok(text) = std::fs::read_to_string(&path)
        && text.starts_with(&format!("{pid} "))
    {
        let _ = std::fs::write(path, format!("closed {tag}\n"));
    }
}

/// Whether a popup of this panel is open.
pub(crate) fn is_open(section: &str, monitor: Option<&str>) -> bool {
    read_open().is_some_and(|(_, _, panel)| panel == panel_name(section, monitor))
}

/// Whether the popup `tag` just closed because a click outside cleared its focus grab.
fn just_closed(tag: &str) -> bool {
    let Some(path) = state_path() else {
        return false;
    };
    let closed = std::fs::metadata(&path).and_then(|m| m.modified());
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    closed.is_ok_and(|closed| closed_by_click(&text, tag, closed, SystemTime::now()))
}

fn closed_by_click(state: &str, tag: &str, closed: SystemTime, now: SystemTime) -> bool {
    let first = state.lines().next().unwrap_or_default().trim();
    first.strip_prefix("closed ") == Some(tag)
        && now.duration_since(closed).is_ok_and(|ago| ago < CLICK)
}

/// Asks the open popup, if any, to close cleanly so it can animate out. Says which it was, with the
/// thread that asks: a program that ends before that thread leaves the popup open.
fn close_open() -> Option<(String, JoinHandle<()>)> {
    let (pid, tag, _) = read_open()?;
    if let Some(path) = state_path() {
        let _ = std::fs::remove_file(path);
    }
    let asking = std::thread::spawn(move || {
        let sent = close_socket_path(pid)
            .and_then(|sock| Conn::connect(sock).ok())
            .is_some_and(|conn| conn.request::<String, String>(&"close".into()).is_ok());
        if !sent {
            let _ = Command::new("kill")
                .arg(pid.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    });
    Some((tag, asking))
}

/// Opens `popup` next to the bar item at `item` (in the bar surface's coordinates), or closes it
/// when it is the one open. Returns the thread that closes what was open.
pub(crate) fn open(
    popup: Popup,
    monitor: Option<&str>,
    bar: &BarConfig,
    item: Rect,
) -> Option<JoinHandle<()>> {
    let tag = popup.tag();
    let closing = match close_open() {
        Some((open, closing)) if open == tag => return Some(closing),
        None if just_closed(&tag) => return None,
        closed => closed.map(|(_, closing)| closing),
    };
    let dock = bar.mode == BarMode::Dock;
    let at = At {
        edge: bar.edge,
        dock,
        thickness: bar.thickness as f32,
        margin: (bar.margin.0 as f32, bar.margin.1 as f32),
        length: if bar.length > 0 {
            bar.length as f32
        } else {
            crate::DEFAULT_DOCK_LENGTH as f32
        },
        item,
    };
    let Ok(exe) = g1::current_exe() else {
        return closing;
    };
    let mut command = Command::new(exe);
    command
        .args(popup.args())
        .env(AT, at.format())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(monitor) = monitor {
        command.env(MONITOR, monitor);
    }
    if let Ok(mut child) = command.spawn() {
        // Reap the popup so closed popups never linger as zombies in `/proc`.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    closing
}

/// Where the menu button of `bar` about is, for a menu opened without a click on it. `screen` is
/// the monitor's size along the bar.
fn menu_item(bar: &BarConfig, screen: f32) -> Rect {
    let has_menu = |modules: &[String]| modules.iter().any(|m| m == "menu");
    let length = match bar.mode {
        BarMode::Dock if bar.length > 0 => bar.length as f32,
        BarMode::Dock => crate::DEFAULT_DOCK_LENGTH as f32,
        BarMode::Bar => screen,
    };
    let along = if has_menu(&bar.center) {
        length / 2.0 - 14.0
    } else if has_menu(&bar.end) {
        length - 36.0
    } else {
        8.0
    };
    if bar.edge.is_vertical() {
        Rect::new(4.0, along, 28.0, 28.0)
    } else {
        Rect::new(along, 4.0, 28.0, 28.0)
    }
}

/// Opens the start menu on the focused monitor, next to the panel with the menu button, or closes
/// it. The Super key does this.
pub(crate) fn start_menu() -> Result<(), String> {
    let config = crate::load_config(crate::config_path().as_deref());
    if let Some(command) = config
        .modules
        .get("menu")
        .and_then(|m| m.on_click.as_deref())
    {
        system::spawn_shell(command);
        return Ok(());
    }
    let shell = crate::config_path()
        .and_then(|path| std::fs::read_to_string(path.with_file_name("shell.conf")).ok())
        .unwrap_or_default();
    let bar_conf = crate::config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let panels = SetupPanels::read(&bar_conf, &shell);
    let has_menu = |bar: &&BarConfig| {
        [&bar.start, &bar.center, &bar.end]
            .iter()
            .any(|modules| modules.iter().any(|m| m == "menu"))
    };
    let bar = [
        ("bar", panels.bar_enabled),
        ("taskbar", panels.taskbar_enabled),
    ]
    .into_iter()
    .filter(|(_, enabled)| *enabled)
    .filter_map(|(section, _)| config.bars.get(section))
    .find(has_menu)
    .cloned()
    .unwrap_or_default();
    let monitor = crate::hypr::focused_monitor();
    let screen = monitor.as_ref().map_or(1920.0, |(_, width, height)| {
        if bar.edge.is_vertical() {
            *height
        } else {
            *width
        }
    });
    let item = menu_item(&bar, screen);
    let closing = open(
        Popup::Start,
        monitor.as_ref().map(|(name, ..)| name.as_str()),
        &bar,
        item,
    );
    if let Some(closing) = closing {
        let _ = closing.join();
    }
    Ok(())
}

/// What a popup view shows; the shell around it is `PopupView`.
enum Content {
    Start(StartMenu),
    Calendar(Calendar),
    Audio(AudioPanel),
    Media(Box<media::MediaPanel>),
    Network(NetworkPanel),
    Quick(Box<quick::QuickPanel>),
    Ai(ai::AiPanel),
    Power(power::PowerPanel),
    Tray(TrayMenu),
    App(AppMenu),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// First frame: invisible while the panel's height is measured.
    Measuring,
    /// Open: springing in toward `1.0`, then resting there.
    Open,
    /// Closing: springing back to `0.0` before removing the surface.
    Closing,
}

/// Offset that slides a popup away from its bar edge as `progress` moves between `0.0` and `1.0`.
fn slide_offset(edge: Edge, progress: f32, motion: Motion) -> (f32, f32) {
    let travel = match motion {
        Motion::Off => 0.0,
        Motion::Subtle => 10.0,
        Motion::Fluid => 16.0,
    };
    let shift = (1.0 - progress) * travel;
    match edge {
        Edge::Top => (0.0, -shift),
        Edge::Bottom => (0.0, shift),
        Edge::Left => (-shift, 0.0),
        Edge::Right => (shift, 0.0),
    }
}

struct PopupView {
    tag: String,
    pid: u32,
    look: Appearance,
    at: At,
    width: f32,
    simulate: bool,
    content: Content,
    icons: IconCache,
    started: bool,
    phase: Phase,
    last_height: f32,
    close_flag: Arc<AtomicBool>,
    shared_waker: Arc<Mutex<Option<Waker>>>,
    early_wake: Arc<AtomicBool>,
}

impl PopupView {
    #[cfg(test)]
    fn simulated(look: Appearance, at: At, width: f32, content: Content) -> PopupView {
        PopupView {
            tag: "test".into(),
            pid: 0,
            look,
            at,
            width,
            simulate: true,
            content,
            icons: IconCache::default(),
            started: false,
            phase: Phase::Measuring,
            last_height: 0.0,
            close_flag: Arc::new(AtomicBool::new(false)),
            shared_waker: Arc::new(Mutex::new(None)),
            early_wake: Arc::new(AtomicBool::new(false)),
        }
    }

    fn start_content(&mut self, waker: Waker) {
        match &mut self.content {
            Content::Start(_) => self.icons.start(waker),
            Content::Audio(panel) => panel.start(waker, self.simulate),
            Content::Media(panel) => panel.start(waker, self.simulate),
            Content::Network(panel) => panel.start(waker, self.simulate),
            Content::Quick(panel) => panel.start(waker, self.simulate),
            Content::Ai(panel) => panel.start(waker, self.simulate),
            Content::Power(panel) => panel.start(waker, self.simulate),
            Content::Tray(menu) => menu.start(waker),
            _ => {}
        }
    }

    fn begin_close(&mut self, by_grab: bool) {
        if self.phase == Phase::Closing {
            return;
        }
        self.phase = Phase::Closing;
        if !self.simulate {
            if by_grab {
                mark_closed_by_grab(self.pid, &self.tag);
            } else {
                clear_state_for(self.pid);
            }
        }
    }
}

/// What a popup's content asks of the popup around it.
#[derive(Default)]
struct Outcome {
    close: bool,
    /// Closes immediately without animating out, for actions that open a password or lock prompt.
    close_now: bool,
    /// The look the owner chose for the desktop.
    look: Option<Appearance>,
}

impl View for PopupView {
    fn on_close(&mut self) -> bool {
        if self.phase == Phase::Measuring {
            if !self.simulate {
                mark_closed_by_grab(self.pid, &self.tag);
            }
            return true;
        }
        self.begin_close(true);
        false
    }

    fn render(&mut self, cx: &mut Cx) -> Element {
        let look = self.look;
        let theme = look.theme();
        tess_ui::use_theme(cx, theme);
        if let Ok(mut slot) = self.shared_waker.lock() {
            *slot = Some(cx.waker());
        }
        if self.early_wake.swap(false, Ordering::AcqRel) {
            cx.request_redraw();
        }
        if !self.started {
            self.started = true;
            self.start_content(cx.waker());
        }
        if matches!(self.content, Content::Start(_)) {
            self.icons.poll();
        }
        if self.close_flag.load(Ordering::Acquire) {
            self.begin_close(false);
        }
        if self.phase != Phase::Closing {
            for press in cx.key_presses() {
                if press.key == Key::Escape {
                    self.begin_close(false);
                }
            }
        }

        let colors = theme.colors();
        let screen = cx.viewport();
        let measured = cx.rect_of("popup-panel");
        if self.phase == Phase::Measuring && measured.is_some() {
            self.phase = Phase::Open;
        }
        let progress = match self.phase {
            Phase::Measuring => {
                cx.appear("popup-motion");
                0.0
            }
            Phase::Open => cx.animate("popup-motion", 1.0),
            Phase::Closing => cx.animate("popup-motion", 0.0),
        };
        let opacity = match self.phase {
            Phase::Measuring => 0.0,
            Phase::Open => (progress * 1.15).clamp(0.0, 1.0),
            Phase::Closing => progress.clamp(0.0, 1.0),
        };
        let (dx, dy) = slide_offset(self.at.edge, progress, cx.theme().motion);

        let height = measured.map_or(0.0, |r| r.height);
        let (x, y) = self
            .at
            .place(screen, Size::new(self.width, height), cx.zoom());
        let panel_rect =
            measured.map(|r| Rect::new(x.round(), y.round(), r.width.max(self.width), r.height));
        let input_region = match self.phase {
            Phase::Open => panel_rect.or(Some(NO_INPUT)),
            Phase::Measuring | Phase::Closing => Some(NO_INPUT),
        };
        cx.set_input_region(input_region);

        let simulate = self.simulate;
        let closing = self.phase == Phase::Closing;
        let mut outcome = Outcome::default();
        let width = self.width;
        let icons = &mut self.icons;
        let content = &mut self.content;
        let ui = ornate(|| {
            let body = match content {
                Content::Start(menu) => menu.render(cx, icons, &colors, &mut outcome, simulate),
                Content::Calendar(cal) => cal.render(&colors),
                Content::Audio(panel) => column()
                    .gap(10.0)
                    .child(title(&tr!("Sound"), &colors))
                    .child(panel.render(&colors)),
                Content::Media(panel) => panel.render(cx, &colors, &mut outcome),
                Content::Network(panel) => panel.render(cx, &colors),
                Content::Quick(panel) => panel.render(cx, &colors, look, &mut outcome),
                Content::Ai(panel) => panel.render(&colors, &mut outcome),
                Content::Power(panel) => panel.render(&colors, &mut outcome),
                Content::Tray(menu) => menu.render(&colors, &mut outcome),
                Content::App(menu) => menu.render(&colors, &mut outcome, simulate),
            };
            let overlay_fill = look.panel_fill();
            let panel = card()
                .id("popup-panel")
                .interactive()
                .background(overlay_fill)
                .shadows(Shadows::default())
                .width(width)
                .absolute(x.round(), y.round())
                .offset(dx, dy)
                .opacity(opacity)
                .child(body);
            let scrim = div().id("popup-scrim").interactive().full_size();
            if !closing && (scrim.clicked() || scrim.right_clicked()) {
                outcome.close = true;
            }
            div().full_size().child(scrim).child(panel)
        });
        if self.phase == Phase::Measuring || (height - self.last_height).abs() > 0.5 {
            self.last_height = height;
            cx.request_redraw();
        }
        if let Some(look) = outcome.look {
            self.look = look;
            if !simulate {
                crate::desktop::choose_look(look);
            }
            cx.request_redraw();
        }
        if outcome.close_now {
            if !simulate {
                clear_state_for(self.pid);
            }
            cx.close();
        } else if outcome.close && self.phase != Phase::Closing {
            self.begin_close(false);
            cx.set_input_region(Some(NO_INPUT));
            cx.request_redraw();
        }
        if self.phase == Phase::Closing && progress <= CLOSE_EPSILON {
            cx.close();
        }
        ui
    }
}

/// Runs the popup `args` names (`start`, `quick`, `ai`, `power`, `calendar`, `audio`, `media`,
/// `network`, `tray ...`, `app ...`).
pub(crate) fn run(args: &[&str], simulate: bool) -> Result<(), String> {
    tess_ui::i18n::init();
    let popup = Popup::parse(args).ok_or("unknown popup")?;
    let tag = popup.tag();
    let pid = std::process::id();
    let close_flag = Arc::new(AtomicBool::new(false));
    let shared_waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let early_wake = Arc::new(AtomicBool::new(false));
    let wake_view = {
        let shared = Arc::clone(&shared_waker);
        let early = Arc::clone(&early_wake);
        Waker::new(move || {
            if let Ok(slot) = shared.lock()
                && let Some(waker) = slot.as_ref()
            {
                waker.wake();
            } else {
                early.store(true, Ordering::Release);
            }
        })
    };

    let _socket_guard = if !simulate {
        let sock = close_socket_path(pid);
        if let Some(path) = &sock
            && let Ok(listener) = Listener::bind(path)
        {
            let flag = Arc::clone(&close_flag);
            let waker = wake_view.clone();
            std::thread::spawn(move || {
                while let Ok(conn) = listener.accept() {
                    while let Some(call) = conn.next_call() {
                        if let Ok(Some(req)) = call.recv::<String>()
                            && req == "close"
                        {
                            flag.store(true, Ordering::Release);
                            waker.wake();
                            let _ = call.reply(&String::new());
                            return;
                        }
                    }
                }
            });
        }
        if let Some(path) = state_path() {
            // A popup the bar opened has the bar's environment.
            let panel = tess_shell::section().map_or(String::new(), |section| {
                panel_name(&section, tess_shell::monitor().as_deref())
            });
            let _ = std::fs::write(&path, format!("{pid} {tag}\n{panel}\n"));
        }
        SocketGuard(sock)
    } else {
        SocketGuard(None)
    };

    let config = crate::load_config(crate::config_path().as_deref());
    let at = std::env::var(AT)
        .ok()
        .and_then(|text| At::parse(&text))
        .unwrap_or(At {
            edge: Edge::Top,
            dock: false,
            thickness: 36.0,
            margin: (8.0, 6.0),
            length: 0.0,
            item: Rect::new(24.0, 4.0, 28.0, 28.0),
        });
    let width = popup.width(&config.start_menu);
    let content = match popup {
        Popup::Start => Content::Start(StartMenu::new(config.start_menu.clone())),
        Popup::Calendar => Content::Calendar(Calendar::today()),
        Popup::Audio => Content::Audio(AudioPanel::default()),
        Popup::Media => Content::Media(Box::default()),
        Popup::Network => Content::Network(NetworkPanel::default()),
        Popup::Quick => Content::Quick(Box::default()),
        Popup::Ai => Content::Ai(ai::AiPanel::default()),
        Popup::Power => Content::Power(power::PowerPanel::default()),
        Popup::Tray(item) => Content::Tray(TrayMenu::new(item)),
        Popup::App {
            key,
            name,
            launch,
            pinned,
            windows,
        } => Content::App(AppMenu {
            key,
            name,
            launch,
            pinned,
            windows,
        }),
    };
    let mut view = PopupView {
        tag,
        pid,
        look: Appearance::load(),
        at,
        width,
        simulate,
        content,
        icons: IconCache::default(),
        started: true,
        phase: Phase::Measuring,
        last_height: 0.0,
        close_flag,
        shared_waker,
        early_wake,
    };
    // Start background probes before opening the GPU device and layer surface so data loads in
    // parallel with window startup.
    view.start_content(wake_view);
    let window = if simulate {
        WindowOptions {
            title: format!("tess-bar popup {} (simulated)", args.join(" ")),
            size: (1100, 760),
            transparent: true,
            ..WindowOptions::default()
        }
    } else {
        WindowOptions {
            title: "tess-popup".into(),
            size: (0, 0),
            transparent: true,
            linux: LinuxOptions {
                layer: Some(LayerOptions {
                    layer: Layer::Overlay,
                    anchor: Anchor {
                        top: true,
                        bottom: true,
                        left: true,
                        right: true,
                    },
                    exclusive_zone: -1,
                    keyboard: KeyboardInteractivity::OnDemand,
                    grab: FocusGrab::CloseOnClick,
                    namespace: "tess-popup".into(),
                    monitor: std::env::var(MONITOR).ok(),
                    ..LayerOptions::default()
                }),
                ..LinuxOptions::default()
            },
            ..WindowOptions::default()
        }
    };
    let result = g1::ui::run(
        &mut view,
        AppOptions {
            window,
            ..AppOptions::default()
        },
    )
    .map_err(|e| format!("can't show the popup: {e}"));
    if !simulate {
        clear_state_for(pid);
    }
    result
}

// Pieces the popups share.

fn title(text: &str, colors: &ThemeColors) -> Element {
    label(text.to_owned())
        .text_size(15.0)
        .medium()
        .text_color(colors.text)
        .nowrap()
}

fn caption(text: &str, colors: &ThemeColors) -> Element {
    label(text.to_owned())
        .text_size(12.0)
        .text_color(colors.muted)
        .nowrap()
}

/// A full-width row that lights up under the mouse.
fn menu_row(
    id: &str,
    icon: Option<Element>,
    text: &str,
    fg: Color,
    colors: &ThemeColors,
) -> Element {
    let radius = current_theme().style.radius.min(8.0);
    let mut inner = row().align(Align::Center).gap(10.0);
    if let Some(icon) = icon {
        inner = inner.child(icon);
    }
    inner = inner.child(
        label(text.to_owned())
            .text_size(13.0)
            .text_color(fg)
            .truncate(),
    );
    div()
        .id(id)
        .interactive()
        .padding_xy(10.0, 7.0)
        .rounded(radius)
        .hover_background(colors.text.with_alpha(0.08))
        .child(inner)
}

/// Text that wraps over several lines.
fn note(text: &str, colors: &ThemeColors) -> Element {
    label(text.to_owned())
        .text_size(12.5)
        .text_color(colors.muted)
}

fn power_action_label(name: &str) -> String {
    match name {
        "Lock" => tr!("Lock"),
        "Log out" => tr!("Log out"),
        "Suspend" => tr!("Suspend"),
        "Restart" => tr!("Restart"),
        "Shut down" => tr!("Shut down"),
        "Screen saver" => tr!("Screen saver"),
        "Boot Windows" => tr!("Boot Windows"),
        other => other.to_owned(),
    }
}

fn percent(value: f32, colors: &ThemeColors) -> Element {
    row()
        .width(36.0)
        .justify(Justify::End)
        .child(caption(&format!("{value:.0}%"), colors))
}

fn glyph(icon: UiIcon, size: f32, color: Color) -> Element {
    ui_icon_styled(icon, size, color)
}

fn app_icon(icons: &mut IconCache, app: &DesktopApp, size: f32, color: Color) -> Element {
    let key = if app.icon.is_empty() {
        &app.name
    } else {
        &app.icon
    };
    match icons.get(key) {
        AppIcon::Image(img) => image(&img).size(size, size).rounded(size * 0.2),
        AppIcon::Glyph(g) => glyph(g, size * 0.8, color),
    }
}

fn launch(command: &str, simulate: bool) {
    if !simulate {
        system::spawn_app(command);
    }
}

/// Starts a power action before this returns: the popup closes right after, which would end a
/// thread that had yet to start it.
fn launch_power(command: &str, simulate: bool) {
    if !simulate {
        system::spawn_shell(command);
    }
}

/// Runs `job` on a thread and hands its result to the view, waking it.
fn background<T: Send + 'static>(
    waker: Waker,
    job: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(job());
        waker.wake();
    });
    rx
}

// The start menu.

struct StartMenu {
    config: StartMenuConfig,
    query: TextField,
    selected: usize,
    user: String,
    apps_version: u64,
    apps: Vec<DesktopApp>,
    pinned: Vec<DesktopApp>,
    cached_query: String,
    found: Vec<DesktopApp>,
}

impl StartMenu {
    fn new(config: StartMenuConfig) -> StartMenu {
        StartMenu {
            config,
            query: TextField::new(""),
            selected: 0,
            user: user_name(),
            apps_version: u64::MAX,
            apps: Vec::new(),
            pinned: Vec::new(),
            cached_query: String::new(),
            found: Vec::new(),
        }
    }

    fn sync_cache(&mut self, icons: &IconCache, query: &str) {
        let version = icons.apps_version();
        let apps_changed = self.apps_version != version;
        if apps_changed {
            self.apps_version = version;
            self.apps = icons.all_apps().to_vec();
            self.pinned = self
                .config
                .pinned
                .iter()
                .filter_map(|pin| icons.resolve_pin(pin))
                .collect();
        }
        if apps_changed || self.cached_query != query {
            self.cached_query.clear();
            self.cached_query.push_str(query);
            self.found = if query.is_empty() {
                Vec::new()
            } else {
                let mut found: Vec<(u8, DesktopApp)> = self
                    .apps
                    .iter()
                    .filter_map(|app| {
                        let name = app.name.to_lowercase();
                        let score = if name.starts_with(query) {
                            0
                        } else if name.split_whitespace().any(|w| w.starts_with(query)) {
                            1
                        } else if name.contains(query) {
                            2
                        } else if app.exec.to_lowercase().contains(query) {
                            3
                        } else {
                            return None;
                        };
                        Some((score, app.clone()))
                    })
                    .collect();
                found.sort_by_key(|(score, _)| *score);
                found.into_iter().map(|(_, app)| app).collect()
            };
        }
    }

    fn render(
        &mut self,
        cx: &mut Cx,
        icons: &mut IconCache,
        colors: &ThemeColors,
        outcome: &mut Outcome,
        simulate: bool,
    ) -> Element {
        let query = self.query.text.trim().to_lowercase();
        self.sync_cache(icons, &query);
        self.selected = self.selected.min(self.found.len().saturating_sub(1));
        for press in cx.key_presses() {
            match press.key {
                Key::Down => {
                    self.selected = (self.selected + 1).min(self.found.len().saturating_sub(1))
                }
                Key::Up => self.selected = self.selected.saturating_sub(1),
                Key::Enter => {
                    if let Some(app) = self.found.get(self.selected) {
                        launch(&app.exec, simulate);
                        outcome.close = true;
                    } else if !query.is_empty() && !simulate {
                        // Nothing matched: Spotlight also finds files, commands and math.
                        system::spawn_shell("tess-shell toggle search");
                        outcome.close = true;
                    }
                }
                _ => {}
            }
        }

        if self.config.style == StartMenuStyle::Mac {
            return self.render_list(icons, colors, outcome, simulate);
        }

        let mut body = column().gap(14.0);
        if self.config.show_search {
            if cx.focused() != self.query.id() {
                cx.focus(self.query.id());
            }
            let before = self.query.text.clone();
            self.query.placeholder = tr!("Search apps");
            body = body.child(text_field(&mut self.query));
            if self.query.text != before {
                self.selected = 0;
            }
        }

        if query.is_empty() {
            body = body.child(caption(&tr!("Pinned"), colors));
            let mut grid = column().gap(6.0);
            for chunk in self.pinned.chunks(6) {
                let mut line = row().gap(6.0);
                for app in chunk {
                    let tile = div()
                        .id(format!("pin-{}", app.exec).as_str())
                        .interactive()
                        .width(78.0)
                        .padding_xy(4.0, 10.0)
                        .rounded(current_theme().style.radius.min(10.0))
                        .hover_background(colors.text.with_alpha(0.08))
                        .child(
                            column()
                                .align(Align::Center)
                                .gap(6.0)
                                .child(app_icon(icons, app, 34.0, colors.text))
                                .child(
                                    label(app.name.clone())
                                        .text_size(12.0)
                                        .text_color(colors.text)
                                        .truncate(),
                                ),
                        );
                    if tile.clicked() {
                        launch(&app.exec, simulate);
                        outcome.close = true;
                    }
                    line = line.child(tile);
                }
                grid = grid.child(line);
            }
            if self.pinned.is_empty() {
                grid = grid.child(caption(
                    &tr!("Pin apps with `pinned` under [start_menu] in bar.conf"),
                    colors,
                ));
            }
            body = body.child(grid);
            body = body.child(caption(&tr!("All apps"), colors));
            body = body
                .child(self.app_list("all", icons, &self.apps, None, colors, outcome, simulate));
        } else if self.found.is_empty() {
            body = body.child(caption(
                &tr!("No app matches. Enter opens Spotlight."),
                colors,
            ));
        } else {
            body = body.child(self.app_list(
                "found",
                icons,
                &self.found,
                Some(self.selected),
                colors,
                outcome,
                simulate,
            ));
        }

        if self.config.show_power {
            body = body.child(div().height(1.0).background(colors.line));
            body = body.child(self.footer(colors, outcome, simulate));
        }
        body
    }

    #[allow(clippy::too_many_arguments)]
    fn app_list(
        &self,
        id: &str,
        icons: &mut IconCache,
        apps: &[DesktopApp],
        selected: Option<usize>,
        colors: &ThemeColors,
        outcome: &mut Outcome,
        simulate: bool,
    ) -> Element {
        let mut list = scroll_y(id).height(250.0).gap(1.0);
        for (n, app) in apps.iter().enumerate() {
            let icon = app_icon(icons, app, 22.0, colors.text);
            let mut item = menu_row(
                &format!("{id}-{n}-{}", app.exec),
                Some(icon),
                &app.name,
                colors.text,
                colors,
            );
            if selected == Some(n) {
                item = item.background(colors.accent.with_alpha(0.18));
            }
            if item.clicked() {
                launch(&app.exec, simulate);
                outcome.close = true;
            }
            list = list.child(item);
        }
        list
    }

    fn footer(&self, colors: &ThemeColors, outcome: &mut Outcome, simulate: bool) -> Element {
        let mut footer = row()
            .align(Align::Center)
            .gap(6.0)
            .child(
                div()
                    .width(30.0)
                    .height(30.0)
                    .rounded(15.0)
                    .background(colors.accent)
                    .child(
                        row()
                            .full_size()
                            .align(Align::Center)
                            .justify(Justify::Center)
                            .child(
                                label(
                                    self.user
                                        .chars()
                                        .next()
                                        .unwrap_or('T')
                                        .to_uppercase()
                                        .to_string(),
                                )
                                .text_size(14.0)
                                .medium()
                                .text_color(colors.on_accent),
                            ),
                    ),
            )
            .child(
                label(self.user.clone())
                    .text_size(13.0)
                    .medium()
                    .text_color(colors.text),
            )
            .child(spacer());
        let buttons = [
            ("lock", UiIcon::Lock, power_menu::actions()[0].launcher()),
            (
                "logout",
                UiIcon::LogOut,
                power_menu::actions()[1].launcher(),
            ),
            ("settings", UiIcon::Settings, "tess-settings".to_owned()),
            ("power", UiIcon::Power, "tess-bar power-menu".to_owned()),
        ];
        for (id, icon, command) in buttons {
            let button = div()
                .id(format!("footer-{id}").as_str())
                .interactive()
                .padding(7.0)
                .rounded(current_theme().style.radius.min(8.0))
                .hover_background(colors.text.with_alpha(0.08))
                .child(glyph(icon, 17.0, colors.text));
            if button.clicked() {
                if id == "settings" {
                    launch(&command, simulate);
                    outcome.close = true;
                } else {
                    launch_power(&command, simulate);
                    outcome.close_now = true;
                }
            }
            footer = footer.child(button);
        }
        footer
    }

    /// The macOS-like style: a compact list of pinned apps and the system's actions.
    fn render_list(
        &mut self,
        icons: &mut IconCache,
        colors: &ThemeColors,
        outcome: &mut Outcome,
        simulate: bool,
    ) -> Element {
        let mut body = column().gap(1.0);
        body = body.child(
            row()
                .padding_xy(10.0, 6.0)
                .child(title(&self.config.title, colors)),
        );
        for app in &self.pinned {
            let icon = app_icon(icons, app, 20.0, colors.text);
            let item = menu_row(
                &format!("pin-{}", app.exec),
                Some(icon),
                &app.name,
                colors.text,
                colors,
            );
            if item.clicked() {
                launch(&app.exec, simulate);
                outcome.close = true;
            }
            body = body.child(item);
        }
        if self.config.show_search {
            body = body.child(div().height(1.0).margin(4.0).background(colors.line));
            let item = menu_row(
                "search",
                Some(glyph(UiIcon::Search, 18.0, colors.text)),
                &tr!("Search…"),
                colors.text,
                colors,
            );
            if item.clicked() {
                launch("tess-shell toggle search", simulate);
                outcome.close = true;
            }
            body = body.child(item);
        }
        if self.config.show_power {
            body = body.child(div().height(1.0).margin(4.0).background(colors.line));
            for action in power_menu::actions() {
                let item = menu_row(
                    &format!("power-{}", action.label),
                    Some(glyph(action.icon, 18.0, colors.text)),
                    &power_action_label(action.label),
                    colors.text,
                    colors,
                );
                if item.clicked() {
                    launch_power(&action.launcher(), simulate);
                    outcome.close_now = true;
                }
                body = body.child(item);
            }
        }
        body
    }
}

/// The owner's full name from `/etc/passwd`, else the login name.
fn user_name() -> String {
    let login = std::env::var("USER").unwrap_or_default();
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|passwd| {
            passwd.lines().find_map(|line| {
                let fields: Vec<&str> = line.split(':').collect();
                (fields.first() == Some(&login.as_str()))
                    .then(|| fields.get(4).and_then(|g| g.split(',').next()))
                    .flatten()
                    .filter(|name| !name.trim().is_empty())
                    .map(|name| name.trim().to_owned())
            })
        })
        .unwrap_or(login)
}

// The calendar.

struct Calendar {
    today: (i32, u32, u32),
    /// The month shown.
    year: i32,
    month: u32,
}

fn month_name(month: u32) -> String {
    match month {
        1 => tr!("January"),
        2 => tr!("February"),
        3 => tr!("March"),
        4 => tr!("April"),
        5 => tr!("May"),
        6 => tr!("June"),
        7 => tr!("July"),
        8 => tr!("August"),
        9 => tr!("September"),
        10 => tr!("October"),
        11 => tr!("November"),
        _ => tr!("December"),
    }
}

fn weekday_name(day: u32) -> String {
    match day {
        0 => tr!("Monday"),
        1 => tr!("Tuesday"),
        2 => tr!("Wednesday"),
        3 => tr!("Thursday"),
        4 => tr!("Friday"),
        5 => tr!("Saturday"),
        _ => tr!("Sunday"),
    }
}

fn weekday_short(day: u32) -> String {
    match day {
        0 => tr!(in "calendar", "Mo"),
        1 => tr!(in "calendar", "Tu"),
        2 => tr!(in "calendar", "We"),
        3 => tr!(in "calendar", "Th"),
        4 => tr!(in "calendar", "Fr"),
        5 => tr!(in "calendar", "Sa"),
        _ => tr!(in "calendar", "Su"),
    }
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Monday is 0.
fn weekday(year: i32, month: u32, day: u32) -> u32 {
    // Days since 1970-01-01, a Thursday (Howard Hinnant's days_from_civil).
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days + 3).rem_euclid(7) as u32
}

impl Calendar {
    fn today() -> Calendar {
        let out = Command::new("date")
            .arg("+%Y %m %d")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let n: Vec<i64> = out
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        let (year, month, day) = match n.as_slice() {
            [y, m, d] => (*y as i32, *m as u32, *d as u32),
            _ => (1970, 1, 1),
        };
        Calendar {
            today: (year, month, day),
            year,
            month,
        }
    }

    fn step(&mut self, forward: bool) {
        if forward {
            if self.month == 12 {
                self.month = 1;
                self.year += 1;
            } else {
                self.month += 1;
            }
        } else if self.month == 1 {
            self.month = 12;
            self.year -= 1;
        } else {
            self.month -= 1;
        }
    }

    fn render(&mut self, colors: &ThemeColors) -> Element {
        let (ty, tm, td) = self.today;
        let radius = current_theme().style.radius.min(8.0);
        let nav = |id: &str, icon: UiIcon| {
            div()
                .id(id)
                .interactive()
                .padding(5.0)
                .rounded(radius)
                .hover_background(colors.text.with_alpha(0.08))
                .child(glyph(icon, 16.0, colors.text))
        };
        let back = nav("cal-back", UiIcon::ChevronLeft);
        let forward = nav("cal-forward", UiIcon::ChevronRight);
        let mut month_title = label(tr!(
            "{month} {year}",
            month = month_name(self.month),
            year = self.year
        ))
        .text_size(13.0)
        .medium()
        .text_color(colors.text);
        let shown_today = (self.year, self.month) == (ty, tm);
        let reset = (!shown_today).then(|| {
            div()
                .id("cal-today")
                .interactive()
                .padding_xy(8.0, 3.0)
                .rounded(radius)
                .hover_background(colors.text.with_alpha(0.08))
                .child(
                    label(tr!("Today"))
                        .text_size(12.0)
                        .text_color(colors.accent),
                )
        });
        if back.clicked() {
            self.step(false);
        }
        if forward.clicked() {
            self.step(true);
        }
        if reset.as_ref().is_some_and(Element::clicked) {
            (self.year, self.month) = (ty, tm);
        }
        month_title = month_title.grow(1.0);

        let mut grid = column().gap(2.0);
        let mut head = row().gap(2.0);
        for day in 0..7 {
            head = head.child(
                row()
                    .width(36.0)
                    .justify(Justify::Center)
                    .child(caption(&weekday_short(day), colors)),
            );
        }
        grid = grid.child(head);
        let first = weekday(self.year, self.month, 1);
        let days = days_in_month(self.year, self.month);
        let mut week = row().gap(2.0);
        for _ in 0..first {
            week = week.child(div().width(36.0).height(32.0));
        }
        for day in 1..=days {
            let today = shown_today && day == td;
            let weekend = weekday(self.year, self.month, day) >= 5;
            let fg = if today {
                colors.on_accent
            } else if weekend {
                colors.muted
            } else {
                colors.text
            };
            let cell = div()
                .width(36.0)
                .height(32.0)
                .rounded(radius)
                .background(if today {
                    colors.accent
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    row()
                        .full_size()
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .child(label(day.to_string()).text_size(12.5).text_color(fg)),
                );
            week = week.child(cell);
            if (first + day).is_multiple_of(7) {
                grid = grid.child(week);
                week = row().gap(2.0);
            }
        }
        if !(first + days).is_multiple_of(7) {
            grid = grid.child(week);
        }

        let mut header = row().align(Align::Center).gap(4.0).child(month_title);
        if let Some(reset) = reset {
            header = header.child(reset);
        }
        header = header.child(back).child(forward);
        let today_line = tr!(
            "{weekday}, {day} {month} {year}",
            weekday = weekday_name(weekday(ty, tm, td)),
            day = td,
            month = month_name(tm),
            year = ty
        );
        column()
            .gap(10.0)
            .child(title(&today_line, colors))
            .child(div().height(1.0).background(colors.line))
            .child(header)
            .child(grid)
    }
}

// Sound.

#[derive(Default)]
struct AudioPanel {
    audio: Option<Result<Audio, String>>,
    changes: Option<Sender<Change>>,
    results: Option<Receiver<Result<Audio, String>>>,
}

impl AudioPanel {
    fn start(&mut self, waker: Waker, simulate: bool) {
        if simulate {
            self.audio = Some(Ok(Audio::sample()));
            return;
        }
        let (send, changes) = mpsc::channel();
        let (results, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = results.send(audio::read());
            waker.wake();
            audio::worker(changes, results, waker);
        });
        self.changes = Some(send);
        self.results = Some(receive);
    }

    fn poll(&mut self) {
        while let Some(audio) = self.results.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.audio = Some(audio);
        }
    }

    /// Mute, volume and its percentage; `None` without an output.
    fn volume_row(&mut self, colors: &ThemeColors) -> Option<Element> {
        let Some(Ok(audio)) = &mut self.audio else {
            return None;
        };
        let output = &mut audio.output;
        if output.devices.is_empty() {
            return None;
        }
        let muted = output.muted;
        let mute = div()
            .id("audio-mute")
            .interactive()
            .padding(7.0)
            .rounded(current_theme().style.radius.min(8.0))
            .background(if muted {
                colors.accent
            } else {
                colors.text.with_alpha(0.06)
            })
            .hover_background(if muted {
                colors.accent.lerp(colors.on_accent, 0.14)
            } else {
                colors.text.with_alpha(0.12)
            })
            .child(glyph(
                if muted { UiIcon::Mute } else { UiIcon::Volume },
                18.0,
                if muted { colors.on_accent } else { colors.text },
            ));
        let mut change = None;
        if mute.clicked() {
            output.muted = !muted;
            change = Some(Change::Mute(Side::Output, output.muted));
        }
        let mut volume = output.volume.min(1.0);
        let control = slider("audio-volume", &mut volume, 0.0, 1.0).grow(1.0);
        if control.changed() {
            output.volume = volume;
            change = Some(Change::Volume(Side::Output, volume));
        }
        let level = percent(output.volume * 100.0, colors);
        if let (Some(changes), Some(change)) = (&self.changes, change) {
            let _ = changes.send(change);
        }
        Some(
            row()
                .align(Align::Center)
                .gap(10.0)
                .child(mute)
                .child(control)
                .child(level),
        )
    }

    /// The outputs to choose from.
    fn outputs(&mut self, colors: &ThemeColors) -> Element {
        let mut list = column().gap(1.0);
        let Some(Ok(audio)) = &mut self.audio else {
            return list;
        };
        let mut chosen = None;
        for device in &audio.output.devices {
            let (icon, color) = if device.default {
                (UiIcon::CheckCircle, colors.accent)
            } else {
                (UiIcon::Speaker, colors.muted)
            };
            let item = menu_row(
                &format!("sink-{}", device.id),
                Some(glyph(icon, 16.0, color)),
                &device.name,
                colors.text,
                colors,
            );
            if item.clicked() && !device.default {
                chosen = Some(device.id);
            }
            list = list.child(item);
        }
        if let Some(id) = chosen {
            for device in &mut audio.output.devices {
                device.default = device.id == id;
            }
            if let Some(changes) = &self.changes {
                let _ = changes.send(Change::Default(id));
            }
        }
        list
    }

    fn render(&mut self, colors: &ThemeColors) -> Element {
        self.poll();
        let body = column().gap(10.0);
        let several = match &self.audio {
            None => return body.child(caption(&tr!("Reading the sound settings…"), colors)),
            Some(Err(e)) => return body.child(note(e, colors)),
            Some(Ok(audio)) => audio.output.devices.len() > 1,
        };
        let Some(volume) = self.volume_row(colors) else {
            return body.child(caption(&tr!("No sound output was found."), colors));
        };
        let body = body.child(volume);
        if !several {
            return body;
        }
        body.child(div().height(1.0).background(colors.line))
            .child(caption(&tr!("Output"), colors))
            .child(self.outputs(colors))
    }
}

// Network.

struct NetworkScan {
    state: system::NetworkState,
    wifi: Result<Option<wifi::Wifi>, String>,
}

fn snapshot_network() -> NetworkScan {
    NetworkScan {
        state: system::read_network(),
        wifi: wifi::read(),
    }
}

#[derive(Default)]
struct NetworkPanel {
    scan: Option<NetworkScan>,
    rx: Option<Receiver<NetworkScan>>,
    action: Option<Receiver<Result<(), String>>>,
    waker: Option<Waker>,
    /// The object of the network whose passphrase is being typed.
    asking: Option<String>,
    passphrase: Option<TextField>,
    status: Option<String>,
    scanning: bool,
    simulate: bool,
}

impl NetworkPanel {
    fn start(&mut self, waker: Waker, simulate: bool) {
        self.simulate = simulate;
        self.waker = Some(waker.clone());
        self.refresh(true);
    }

    fn refresh(&mut self, scan: bool) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let simulate = self.simulate;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            if simulate {
                let _ = tx.send(NetworkScan {
                    state: system::NetworkState {
                        online: true,
                        wifi: true,
                        name: "TessNet".into(),
                    },
                    wifi: Ok(Some(wifi::Wifi::sample())),
                });
                waker.wake();
                return;
            }
            let first = snapshot_network();
            let device = match &first.wifi {
                Ok(Some(w)) if w.powered => Some(w.path.clone()),
                _ => None,
            };
            if tx.send(first).is_err() {
                return;
            }
            waker.wake();
            if scan && let Some(device) = device {
                let _ = wifi::scan(&device);
                std::thread::sleep(std::time::Duration::from_secs(3));
                if tx.send(snapshot_network()).is_ok() {
                    waker.wake();
                }
            }
        });
    }

    /// Turns Wi-Fi on or off, and shows it so at once.
    fn set_wifi(&mut self, on: bool) {
        let Some(NetworkScan {
            wifi: Ok(Some(wifi)),
            ..
        }) = &mut self.scan
        else {
            return;
        };
        wifi.powered = on;
        let device = wifi.path.clone();
        let status = if on {
            tr!("Turning Wi-Fi on…")
        } else {
            tr!("Turning Wi-Fi off…")
        };
        self.run(
            move || {
                wifi::set_powered(&device, on)?;
                // iwd joins a known network, or leaves the one it has, a moment later.
                std::thread::sleep(std::time::Duration::from_secs(2));
                Ok(())
            },
            &status,
        );
    }

    fn run(&mut self, job: impl FnOnce() -> Result<(), String> + Send + 'static, done: &str) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        self.scanning = false;
        self.status = Some(done.to_owned());
        if self.simulate {
            return;
        }
        self.action = Some(background(waker, job));
    }

    fn render(&mut self, cx: &mut Cx, colors: &ThemeColors) -> Element {
        self.poll();
        self.view(cx, colors)
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            while let Ok(scan) = rx.try_recv() {
                self.scan = Some(scan);
                if self.scanning {
                    self.scanning = false;
                    self.status = None;
                }
            }
        }
        if let Some(result) = self.action.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.action = None;
            match result {
                Ok(()) => {
                    self.status = None;
                    self.asking = None;
                    self.passphrase = None;
                }
                Err(e) => {
                    self.status = Some(if e.is_empty() {
                        tr!("That didn't work.")
                    } else {
                        e
                    })
                }
            }
            self.refresh(false);
        }
    }

    fn view(&mut self, cx: &mut Cx, colors: &ThemeColors) -> Element {
        let Some(scan) = &self.scan else {
            return column()
                .gap(8.0)
                .child(title(&tr!("Network"), colors))
                .child(caption(&tr!("Looking for networks…"), colors));
        };
        let state = scan.state.clone();
        let summary = if !state.online {
            tr!("Not connected")
        } else if state.wifi {
            tr!("Connected to {name}", name = state.name)
        } else {
            tr!("Wired ({name})", name = state.name)
        };
        let rescan = div()
            .id("net-rescan")
            .interactive()
            .padding(5.0)
            .rounded(current_theme().style.radius.min(8.0))
            .hover_background(colors.text.with_alpha(0.08))
            .child(glyph(UiIcon::Refresh, 15.0, colors.text));
        let mut body = column().gap(8.0).child(
            row()
                .align(Align::Center)
                .gap(8.0)
                .child(
                    column()
                        .grow(1.0)
                        .gap(2.0)
                        .child(title(&tr!("Network"), colors))
                        .child(caption(&summary, colors)),
                )
                .child(rescan.clone()),
        );
        if rescan.clicked() {
            self.scanning = true;
            self.status = Some(tr!("Scanning…"));
            self.refresh(true);
            return body;
        }
        let wifi = match &scan.wifi {
            Ok(Some(wifi)) => wifi.clone(),
            Ok(None) => return body.child(caption(&tr!("This computer has no Wi-Fi."), colors)),
            Err(e) => return body.child(caption(e, colors)),
        };
        if !wifi.powered {
            let on = menu_row(
                "wifi-on",
                Some(glyph(UiIcon::Wifi, 16.0, colors.text)),
                &tr!("Turn Wi-Fi on"),
                colors.text,
                colors,
            );
            if on.clicked() {
                self.set_wifi(true);
            }
            return body.child(on);
        }
        let networks = wifi.networks.clone();
        body = body.child(div().height(1.0).background(colors.line));
        if networks.is_empty() {
            body = body.child(caption(&tr!("No Wi-Fi networks in range."), colors));
        }
        let mut list = scroll_y("networks").max_height(300.0).gap(1.0);
        let mut chosen = None;
        for net in &networks {
            let bars = match net.signal {
                0 | 1 => UiIcon::WifiLow,
                2 | 3 => UiIcon::WifiHigh,
                _ => UiIcon::Wifi,
            };
            let secured = net.secured();
            let fg = if net.connected {
                colors.accent
            } else {
                colors.text
            };
            let mut line = row()
                .align(Align::Center)
                .gap(10.0)
                .child(glyph(bars, 16.0, fg))
                .child(
                    label(net.name.clone())
                        .text_size(13.0)
                        .text_color(fg)
                        .truncate()
                        .grow(1.0),
                );
            if net.connected {
                line = line.child(caption(&tr!("Connected"), colors));
            } else if secured {
                line = line.child(glyph(UiIcon::Lock, 13.0, colors.muted));
            }
            let item = div()
                .id(format!("net-{}", net.name).as_str())
                .interactive()
                .padding_xy(10.0, 7.0)
                .rounded(current_theme().style.radius.min(8.0))
                .hover_background(colors.text.with_alpha(0.08))
                .child(line);
            if item.clicked() {
                chosen = Some(net.clone());
            }
            list = list.child(item);
            if self.asking.as_deref() == Some(net.path.as_str())
                && let Some(field) = &mut self.passphrase
            {
                field.placeholder = tr!("Passphrase");
                if cx.focused() != field.id() {
                    cx.focus(field.id());
                }
                let submit = cx.key_presses().iter().any(|p| p.key == Key::Enter);
                let join = div()
                    .id("net-join")
                    .interactive()
                    .padding_xy(12.0, 6.0)
                    .rounded(current_theme().style.radius.min(8.0))
                    .background(colors.accent)
                    .hover_background(colors.accent.lerp(colors.on_accent, 0.14))
                    .child(
                        label(tr!("Join"))
                            .text_size(12.5)
                            .medium()
                            .text_color(colors.on_accent),
                    );
                let form = row()
                    .padding_xy(10.0, 4.0)
                    .gap(8.0)
                    .align(Align::Center)
                    .child(text_field(field).grow(1.0))
                    .child(join.clone());
                list = list.child(form);
                if (join.clicked() || submit) && !field.text.is_empty() {
                    let pass = field.text.clone();
                    let path = net.path.clone();
                    self.run(
                        move || wifi::connect(&path, Some(&pass)),
                        &tr!("Joining {name}…", name = net.name),
                    );
                }
            }
        }
        body = body.child(list);
        if let Some(net) = chosen {
            if net.connected {
                let device = wifi.path.clone();
                self.run(move || wifi::disconnect(&device), &tr!("Disconnecting…"));
            } else if !net.secured() || net.known {
                let path = net.path.clone();
                self.run(
                    move || wifi::connect(&path, None),
                    &tr!("Joining {name}…", name = net.name),
                );
            } else {
                self.asking = Some(net.path.clone());
                self.passphrase = Some(TextField::new("").with_secret());
            }
        }
        if let Some(status) = &self.status {
            body = body.child(caption(status, colors));
        }
        body
    }
}

// Tray menus over com.canonical.dbusmenu.

const MENU_IFACE: &str = "com.canonical.dbusmenu";

#[derive(Debug, Clone, PartialEq)]
struct MenuItem {
    id: i32,
    label: String,
    enabled: bool,
    separator: bool,
    /// `Some(checked)` for check and radio items.
    toggle: Option<bool>,
    depth: usize,
}

fn prop<'a>(props: &'a [Value], name: &str) -> Option<&'a Value> {
    props.iter().find_map(|entry| match entry {
        Value::Entry(pair) => match &**pair {
            (Value::String(key), Value::Variant(value)) if key == name => Some(&**value),
            _ => None,
        },
        _ => None,
    })
}

/// Flattens a `GetLayout` reply's `(ia{sv}av)` tree into visible items, submenus indented.
fn flatten_menu(node: &Value, depth: usize, out: &mut Vec<MenuItem>) {
    let Value::Struct(fields) = node else {
        return;
    };
    let [
        Value::I32(id),
        Value::Array(_, props),
        Value::Array(_, children),
    ] = fields.as_slice()
    else {
        return;
    };
    if depth > 0 {
        let visible = !matches!(prop(props, "visible"), Some(Value::Bool(false)));
        if !visible {
            return;
        }
        let separator = matches!(prop(props, "type"), Some(Value::String(t)) if t == "separator");
        let label = match prop(props, "label") {
            Some(Value::String(text)) => text
                .replace("__", "\u{0}")
                .replace('_', "")
                .replace('\u{0}', "_"),
            _ => String::new(),
        };
        let toggle = match prop(props, "toggle-type") {
            Some(Value::String(t)) if !t.is_empty() => {
                Some(matches!(prop(props, "toggle-state"), Some(Value::I32(1))))
            }
            _ => None,
        };
        out.push(MenuItem {
            id: *id,
            label,
            enabled: !matches!(prop(props, "enabled"), Some(Value::Bool(false))),
            separator,
            toggle,
            depth: depth - 1,
        });
    }
    for child in children {
        if let Value::Variant(inner) = child {
            flatten_menu(inner, depth + 1, out);
        }
    }
}

struct TrayMenu {
    item: TrayItem,
    items: Option<Vec<MenuItem>>,
    rx: Option<Receiver<Vec<MenuItem>>>,
}

impl TrayMenu {
    fn new(item: TrayItem) -> TrayMenu {
        TrayMenu {
            item,
            items: None,
            rx: None,
        }
    }

    fn start(&mut self, waker: Waker) {
        let (service, menu) = (self.item.service.clone(), self.item.menu.clone());
        self.rx = Some(background(waker, move || {
            let Some(menu) = menu else {
                return Vec::new();
            };
            let Ok(mut bus) = Connection::session() else {
                return Vec::new();
            };
            let _ = bus.call(&service, &menu, MENU_IFACE, "AboutToShow", &[Value::I32(0)]);
            let reply = bus.call(
                &service,
                &menu,
                MENU_IFACE,
                "GetLayout",
                &[
                    Value::I32(0),
                    Value::I32(-1),
                    Value::Array("s".into(), Vec::new()),
                ],
            );
            let mut items = Vec::new();
            if let Ok(reply) = reply
                && let Some(layout) = reply.get(1)
            {
                flatten_menu(layout, 0, &mut items);
            }
            items
        }));
    }

    fn render(&mut self, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        if let Some(items) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.items = Some(items);
        }
        let mut body = column().gap(1.0);
        if !self.item.title.is_empty() {
            body = body.child(
                row()
                    .padding_xy(10.0, 4.0)
                    .child(caption(&self.item.title, colors)),
            );
        }
        let Some(items) = &self.items else {
            return body.child(caption(&tr!("Loading…"), colors));
        };
        if items.is_empty() {
            let open = menu_row("tray-activate", None, &tr!("Open"), colors.text, colors);
            if open.clicked() {
                let (service, path) = (self.item.service.clone(), self.item.path.clone());
                std::thread::spawn(move || {
                    crate::tray::activate(&service, &path, crate::tray::Click::Primary, (0, 0))
                });
                outcome.close = true;
            }
            return body.child(open);
        }
        for item in items {
            if item.separator {
                body = body.child(div().height(1.0).margin(4.0).background(colors.line));
                continue;
            }
            let icon = item.toggle.map(|on| {
                glyph(
                    if on { UiIcon::Check } else { UiIcon::Minus },
                    14.0,
                    if on {
                        colors.accent
                    } else {
                        Color::TRANSPARENT
                    },
                )
            });
            let fg = if item.enabled {
                colors.text
            } else {
                colors.muted
            };
            let mut el = menu_row(&format!("menu-{}", item.id), icon, &item.label, fg, colors);
            if item.depth > 0 {
                el = el.margin_edges(g1::ui::Edges {
                    left: 14.0 * item.depth as f32,
                    ..g1::ui::Edges::default()
                });
            }
            if el.clicked() && item.enabled {
                let (service, menu, id) = (
                    self.item.service.clone(),
                    self.item.menu.clone().unwrap_or_default(),
                    item.id,
                );
                std::thread::spawn(move || {
                    if let Ok(mut bus) = Connection::session() {
                        let _ = bus.call(
                            &service,
                            &menu,
                            MENU_IFACE,
                            "Event",
                            &[
                                Value::I32(id),
                                Value::String("clicked".into()),
                                Value::Variant(Box::new(Value::I32(0))),
                                Value::U32(0),
                            ],
                        );
                    }
                });
                outcome.close = true;
            }
            body = body.child(el);
        }
        body
    }
}

// The dock's app menu.

struct AppMenu {
    key: String,
    name: String,
    launch: String,
    pinned: bool,
    windows: Vec<String>,
}

impl AppMenu {
    fn render(&mut self, colors: &ThemeColors, outcome: &mut Outcome, simulate: bool) -> Element {
        let mut body = column()
            .gap(1.0)
            .child(row().padding_xy(10.0, 6.0).child(title(&self.name, colors)));
        let open_text = if self.windows.is_empty() {
            tr!("Open")
        } else {
            tr!("New window")
        };
        let new = menu_row(
            "app-new",
            Some(glyph(UiIcon::Plus, 16.0, colors.text)),
            &open_text,
            colors.text,
            colors,
        );
        if new.clicked() {
            launch(&self.launch, simulate);
            outcome.close = true;
        }
        body = body.child(new);
        let pin_text = if self.pinned {
            tr!("Unpin from dock")
        } else {
            tr!("Pin to dock")
        };
        let pin = menu_row(
            "app-pin",
            Some(glyph(
                if self.pinned {
                    UiIcon::PinOff
                } else {
                    UiIcon::Pin
                },
                16.0,
                colors.text,
            )),
            &pin_text,
            colors.text,
            colors,
        );
        if pin.clicked() {
            if !simulate {
                set_pinned(&self.key, !self.pinned);
            }
            outcome.close = true;
        }
        body = body.child(pin);
        if !self.windows.is_empty() {
            body = body.child(div().height(1.0).margin(4.0).background(colors.line));
            let text = trn!(
                self.windows.len() as u64,
                "Close window",
                "Close {n} windows"
            );
            let close = menu_row(
                "app-close",
                Some(glyph(UiIcon::Close, 16.0, colors.danger)),
                &text,
                colors.danger,
                colors,
            );
            if close.clicked() {
                if !simulate {
                    for address in &self.windows {
                        crate::hypr::close_window(address);
                    }
                }
                outcome.close = true;
            }
            body = body.child(close);
        }
        body
    }
}

/// Pins or unpins `key` in the `windows` module of `bar.conf`.
fn set_pinned(key: &str, pinned: bool) {
    let Some(path) = crate::config_path() else {
        return;
    };
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let config = crate::load_config(Some(&path));
    let mut pins = config
        .modules
        .get("windows")
        .map(|m| m.pinned.clone())
        .unwrap_or_default();
    pins.retain(|p| !p.eq_ignore_ascii_case(key));
    if pinned {
        pins.push(key.to_owned());
    }
    let _ = std::fs::write(
        &path,
        tess_bar::set_module_key(&text, "windows", "pinned", &pins.join(", ")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_opens_where_its_button_is() {
        let bar = BarConfig {
            start: vec!["menu".into()],
            ..BarConfig::default()
        };
        assert_eq!(menu_item(&bar, 1920.0).x, 8.0);
        let dock = BarConfig {
            mode: BarMode::Dock,
            length: 600,
            start: Vec::new(),
            center: vec!["menu".into()],
            ..BarConfig::default()
        };
        assert_eq!(menu_item(&dock, 1920.0).x, 286.0);
    }

    #[test]
    fn an_open_popup_names_its_panel() {
        let panel = panel_name("taskbar", Some("DP-1"));
        let state = format!("42 app:org.my app\n{panel}\n");
        let read = parse_state(&state).expect("a popup");
        assert_eq!(read, (42, "app:org.my app".into(), "taskbar@DP-1".into()));
        // One opened by a key belongs to none.
        let read = parse_state("42 start\n\n").expect("a popup");
        assert_eq!(read, (42, "start".into(), String::new()));
    }

    #[test]
    fn zombies_do_not_count_as_open_popups() {
        assert!(is_alive_bar("42 (tess-bar) S 1 42 42 0 -1"));
        assert!(is_alive_bar("42 (tess-bar) R 1 42 42 0 -1"));
        assert!(!is_alive_bar("42 (tess-bar) Z 1 42 42 0 -1"));
        assert!(!is_alive_bar("42 (tess-bar) X 1 42 42 0 -1"));
        assert!(!is_alive_bar("42 (other) S 1 42 42 0 -1"));
    }

    #[test]
    fn the_click_that_closed_a_popup_does_not_open_it_again() {
        let closed = SystemTime::UNIX_EPOCH;
        let after = |ms| closed + Duration::from_millis(ms);
        let state = "closed quick\n";
        assert!(closed_by_click(state, "quick", closed, after(120)));
        assert!(!closed_by_click(state, "start", closed, after(120)));
        assert!(!closed_by_click(state, "quick", closed, after(400)));
        assert!(!closed_by_click(
            "42 quick\nbar@DP-1\n",
            "quick",
            closed,
            after(120)
        ));
    }

    #[test]
    fn popups_pass_through_their_arguments() {
        let app = Popup::App {
            key: "firefox".into(),
            name: "Firefox".into(),
            launch: "firefox --new-window".into(),
            pinned: true,
            windows: vec!["0x1".into(), "0x2".into()],
        };
        let args = app.args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        assert_eq!(Popup::parse(&args[1..]), Some(app));
        assert_eq!(Popup::parse(&["calendar"]), Some(Popup::Calendar));
        assert_eq!(Popup::parse(&["nope"]), None);
    }

    #[test]
    fn popups_sit_next_to_the_bar_under_their_item() {
        let at = At {
            edge: Edge::Top,
            dock: false,
            thickness: 36.0,
            margin: (8.0, 6.0),
            length: 0.0,
            item: Rect::new(600.0, 4.0, 40.0, 28.0),
        };
        assert_eq!(at.parse_round_trip(), Some(at));
        let screen = Size::new(1920.0, 1080.0);
        assert_eq!(
            at.place(screen, Size::new(300.0, 200.0), 1.0),
            (478.0, 48.0)
        );
        let right = At {
            item: Rect::new(1900.0, 4.0, 20.0, 28.0),
            ..at
        };
        assert_eq!(right.place(screen, Size::new(300.0, 200.0), 1.0).0, 1612.0);
        let dock = At {
            edge: Edge::Bottom,
            dock: true,
            thickness: 58.0,
            margin: (0.0, 8.0),
            length: 560.0,
            item: Rect::new(10.0, 6.0, 44.0, 44.0),
        };
        assert_eq!(
            dock.place(screen, Size::new(250.0, 100.0), 1.0),
            (587.0, 908.0)
        );
        let zoomed = at.place(Size::new(1000.0, 600.0), Size::new(300.0, 200.0), 2.0);
        assert_eq!(zoomed.1, 3.0 + 18.0 + GAP);
    }

    impl At {
        fn parse_round_trip(&self) -> Option<At> {
            At::parse(&self.format())
        }
    }

    fn test_popup(content: Content, at: &str) -> PopupView {
        PopupView::simulated(
            Appearance::load(),
            At::parse(at).expect("at"),
            300.0,
            content,
        )
    }

    #[test]
    fn every_popup_renders() {
        use g1::ui::{Theme, Ui};
        let contents = [
            Content::Start(StartMenu::new(StartMenuConfig::default())),
            Content::Start(StartMenu::new(StartMenuConfig {
                style: StartMenuStyle::Mac,
                ..StartMenuConfig::default()
            })),
            Content::Calendar(Calendar::today()),
            Content::Audio(AudioPanel::default()),
            Content::Media(Box::default()),
            Content::Network(NetworkPanel::default()),
            Content::Quick(Box::default()),
            Content::Ai(ai::AiPanel::default()),
            Content::Power(power::PowerPanel::default()),
            Content::Tray(TrayMenu::new(crate::tray::simulated_items().remove(0))),
            Content::App(AppMenu {
                key: "firefox".into(),
                name: "Firefox".into(),
                launch: "firefox".into(),
                pinned: false,
                windows: vec!["0x1".into()],
            }),
        ];
        for content in contents {
            let mut view = test_popup(content, "top false 36 8 6 0 24 4 28 28");
            let mut ui = Ui::new(Theme::default());
            let size = Size::new(1280.0, 800.0);
            for _ in 0..4 {
                ui.frame(&mut view, size, 1.0, 0.016);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!ui.close_requested());
            ui.push_event(g1::ui::InputEvent::KeyDown {
                key: Key::Escape,
                repeat: false,
            });
            for _ in 0..30 {
                ui.frame(&mut view, size, 1.0, 0.016);
                if ui.close_requested() {
                    break;
                }
            }
            assert!(ui.close_requested());
        }
    }

    #[test]
    fn popups_animate_in_and_out_and_sync_their_input_region() {
        use g1::ui::{Theme, Ui};
        let mut view = test_popup(
            Content::Calendar(Calendar::today()),
            "bottom true 58 0 8 560 10 6 44 44",
        );
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, 800.0);

        // Frame 1 measures height with an empty input region so nothing blocks the bar.
        ui.frame(&mut view, size, 1.0, 0.0);
        assert_eq!(view.phase, Phase::Measuring);
        assert_eq!(ui.input_region(), Some(NO_INPUT));

        // Frame 2 transitions to Open, springs in, and aligns the input region to the placed panel.
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.phase, Phase::Open);
        let region = ui.input_region().expect("panel input region");
        assert!(region.width >= 300.0 && region.height > 100.0);
        assert!(region.y + region.height < size.height);

        // Let the appear spring settle.
        for _ in 0..25 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        assert!(!ui.close_requested());

        // Clicking outside (on_close) keeps the surface alive for the disappear animation and drops
        // the input region immediately.
        assert!(!view.on_close());
        assert_eq!(view.phase, Phase::Closing);
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(ui.input_region(), Some(NO_INPUT));
        assert!(!ui.close_requested());

        for _ in 0..30 {
            ui.frame(&mut view, size, 1.0, 0.016);
            if ui.close_requested() {
                break;
            }
        }
        assert!(ui.close_requested());
    }

    #[test]
    fn slide_moves_away_from_each_bar_edge() {
        assert_eq!(slide_offset(Edge::Top, 0.0, Motion::Subtle), (0.0, -10.0));
        assert_eq!(slide_offset(Edge::Bottom, 0.0, Motion::Subtle), (0.0, 10.0));
        assert_eq!(slide_offset(Edge::Left, 0.0, Motion::Subtle), (-10.0, 0.0));
        assert_eq!(slide_offset(Edge::Right, 0.0, Motion::Subtle), (10.0, 0.0));
        assert_eq!(slide_offset(Edge::Top, 1.0, Motion::Subtle), (0.0, 0.0));
        assert_eq!(slide_offset(Edge::Top, 0.0, Motion::Off), (0.0, 0.0));
    }

    #[test]
    fn calendar_dates() {
        assert_eq!(weekday(1970, 1, 1), 3);
        assert_eq!(weekday(2026, 12, 20), 6);
        assert_eq!(weekday(2024, 2, 29), 3);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        let mut cal = Calendar {
            today: (2026, 12, 20),
            year: 2026,
            month: 12,
        };
        cal.step(true);
        assert_eq!((cal.year, cal.month), (2027, 1));
        cal.step(false);
        cal.step(false);
        assert_eq!((cal.year, cal.month), (2026, 11));
    }

    #[test]
    fn flattens_dbusmenu_layouts() {
        let entry = |k: &str, v: Value| {
            Value::Entry(Box::new((
                Value::String(k.into()),
                Value::Variant(Box::new(v)),
            )))
        };
        let node = |id: i32, props: Vec<Value>, children: Vec<Value>| {
            Value::Struct(vec![
                Value::I32(id),
                Value::Array("{sv}".into(), props),
                Value::Array(
                    "v".into(),
                    children
                        .into_iter()
                        .map(|c| Value::Variant(Box::new(c)))
                        .collect(),
                ),
            ])
        };
        let root = node(
            0,
            vec![],
            vec![
                node(
                    1,
                    vec![entry("label", Value::String("_Open".into()))],
                    vec![],
                ),
                node(
                    2,
                    vec![entry("type", Value::String("separator".into()))],
                    vec![],
                ),
                node(3, vec![entry("visible", Value::Bool(false))], vec![]),
                node(
                    4,
                    vec![
                        entry("label", Value::String("Mute".into())),
                        entry("toggle-type", Value::String("checkmark".into())),
                        entry("toggle-state", Value::I32(1)),
                    ],
                    vec![node(
                        5,
                        vec![entry("label", Value::String("Sub".into()))],
                        vec![],
                    )],
                ),
            ],
        );
        let mut items = Vec::new();
        flatten_menu(&root, 0, &mut items);
        let summary: Vec<(i32, &str, bool, Option<bool>, usize)> = items
            .iter()
            .map(|i| (i.id, i.label.as_str(), i.separator, i.toggle, i.depth))
            .collect();
        assert_eq!(
            summary,
            [
                (1, "Open", false, None, 0),
                (2, "", true, None, 0),
                (4, "Mute", false, Some(true), 0),
                (5, "Sub", false, None, 1),
            ]
        );
    }
}
