//! Popups that open from the bar: the start menu, calendar, sound, network, tray menus and the
//! dock's app menu. Each runs as its own process (`tess-bar popup <kind>`) on a transparent
//! overlay over the whole monitor, so a click outside the panel closes it. Opening the popup that
//! is already open closes it, and opening another replaces it.

use crate::icons::{AppIcon, DesktopApp, IconCache};
use crate::power;
use crate::system;
use crate::tray::TrayItem;
use g1::dbus::{Connection, Value};
use g1::gpu::{Anchor, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ui::{
    Align, AppOptions, Color, Cx, Element, Justify, Key, Rect, Shadows, Size, TextField, View,
    Waker, column, div, image, label, row, scroll_y, spacer,
};
use g1::uic::{
    ThemeColors, UiIcon, card, current_theme, ornate, slider, text_field, ui_icon_styled,
};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use tess_bar::{BarConfig, BarMode, Edge, StartMenuConfig, StartMenuStyle};
use tess_ui::Appearance;

/// Where the bar and the item that opened the popup are: `edge dock thickness margin-x margin-y
/// length x y width height`.
const AT: &str = "TESS_POPUP_AT";
const MONITOR: &str = "TESS_POPUP_MONITOR";
const GAP: f32 = 6.0;

/// A popup and what it needs to know.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Popup {
    Start,
    Calendar,
    Audio,
    Network,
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
            Popup::Network => "network".into(),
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
            Popup::Network => args.push("network".into()),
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
            ["network"] => Popup::Network,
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
            Popup::Network => 340.0,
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

/// Closes the open popup, if any, and says which it was.
fn close_open() -> Option<String> {
    let path = state_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let (pid, tag) = text.trim().split_once(' ')?;
    let pid: u32 = pid.parse().ok()?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    if comm.trim() != "tess-bar" {
        return None;
    }
    let _ = std::fs::remove_file(&path);
    let _ = Command::new("kill")
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    Some(tag.to_owned())
}

/// Opens `popup` next to the bar item at `item` (in the bar surface's coordinates), or closes it
/// when it is the one open.
pub(crate) fn open(popup: Popup, monitor: Option<&str>, bar: &BarConfig, item: Rect) {
    let tag = popup.tag();
    if close_open().as_deref() == Some(tag.as_str()) {
        return;
    }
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
    let Ok(exe) = std::env::current_exe() else {
        return;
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
    let _ = command.spawn();
}

/// What a popup view shows; the shell around it is `PopupView`.
enum Content {
    Start(StartMenu),
    Calendar(Calendar),
    Audio(AudioPanel),
    Network(NetworkPanel),
    Tray(TrayMenu),
    App(AppMenu),
}

struct PopupView {
    look: Appearance,
    at: At,
    width: f32,
    simulate: bool,
    content: Content,
    icons: IconCache,
    started: bool,
}

/// What a popup's content asks of the popup around it.
#[derive(Default)]
struct Outcome {
    close: bool,
}

impl View for PopupView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        if !self.started {
            self.started = true;
            match &mut self.content {
                Content::Start(_) => self.icons.start(cx.waker()),
                Content::Audio(panel) => panel.start(cx.waker(), self.simulate),
                Content::Network(panel) => panel.start(cx.waker(), self.simulate),
                Content::Tray(menu) => menu.start(cx.waker()),
                _ => {}
            }
        }
        if matches!(self.content, Content::Start(_)) {
            self.icons.poll();
        }
        for press in cx.key_presses() {
            if press.key == Key::Escape {
                cx.close();
            }
        }

        let colors = theme.colors();
        let screen = cx.viewport();
        let measured = cx.rect_of("popup-panel");
        let height = measured.map_or(0.0, |r| r.height);
        let (x, y) = self
            .at
            .place(screen, Size::new(self.width, height), cx.zoom());
        let simulate = self.simulate;
        let mut outcome = Outcome::default();
        let width = self.width;
        let icons = &mut self.icons;
        let content = &mut self.content;
        let ui = ornate(|| {
            let body = match content {
                Content::Start(menu) => menu.render(cx, icons, &colors, &mut outcome, simulate),
                Content::Calendar(cal) => cal.render(&colors),
                Content::Audio(panel) => panel.render(&colors, &mut outcome),
                Content::Network(panel) => panel.render(cx, &colors, &mut outcome),
                Content::Tray(menu) => menu.render(&colors, &mut outcome),
                Content::App(menu) => menu.render(&colors, &mut outcome, simulate),
            };
            let fill = theme.surface_fill();
            let overlay_fill = if fill.a < 0.86 {
                fill.with_alpha(0.86)
            } else {
                fill
            };
            let panel = card()
                .id("popup-panel")
                .interactive()
                .background(overlay_fill)
                .shadows(Shadows::default())
                .width(width)
                .absolute(x.round(), y.round())
                .opacity(if measured.is_some() { 1.0 } else { 0.0 })
                .child(body);
            let scrim = div().id("popup-scrim").interactive().full_size();
            if scrim.clicked() || scrim.right_clicked() {
                outcome.close = true;
            }
            div().full_size().child(scrim).child(panel)
        });
        if measured.is_none() {
            cx.request_redraw();
        }
        if outcome.close {
            cx.close();
        }
        ui
    }
}

/// Runs the popup `args` names (`start`, `calendar`, `audio`, `network`, `tray ...`, `app ...`).
pub(crate) fn run(args: &[&str], simulate: bool) -> Result<(), String> {
    let popup = Popup::parse(args).ok_or("unknown popup")?;
    tess_ui::avoid_broken_vulkan()?;
    if !simulate && let Some(path) = state_path() {
        let _ = std::fs::write(&path, format!("{} {}", std::process::id(), popup.tag()));
    }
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
        Popup::Network => Content::Network(NetworkPanel::default()),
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
        look: Appearance::load(),
        at,
        width,
        simulate,
        content,
        icons: IconCache::default(),
        started: false,
    };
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
                    keyboard: KeyboardInteractivity::Exclusive,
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
    if !simulate
        && let Some(path) = state_path()
        && std::fs::read_to_string(&path)
            .is_ok_and(|text| text.starts_with(&format!("{} ", std::process::id())))
    {
        let _ = std::fs::remove_file(path);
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
            query: TextField::new("").with_placeholder("Search apps"),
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
            body = body.child(text_field(&mut self.query));
            if self.query.text != before {
                self.selected = 0;
            }
        }

        if query.is_empty() {
            body = body.child(caption("Pinned", colors));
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
                    "Pin apps with `pinned` under [start_menu] in bar.conf",
                    colors,
                ));
            }
            body = body.child(grid);
            body = body.child(caption("All apps", colors));
            body = body
                .child(self.app_list("all", icons, &self.apps, None, colors, outcome, simulate));
        } else if self.found.is_empty() {
            body = body.child(caption("No app matches. Enter opens Spotlight.", colors));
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
            ("lock", UiIcon::Lock, power::ACTIONS[0].command),
            ("logout", UiIcon::LogOut, power::ACTIONS[1].command),
            ("settings", UiIcon::Settings, "tess-settings"),
            ("power", UiIcon::Power, "tess-bar power-menu"),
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
                launch(command, simulate);
                outcome.close = true;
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
                "Search…",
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
            for action in &power::ACTIONS {
                let item = menu_row(
                    &format!("power-{}", action.label),
                    Some(glyph(action.icon, 18.0, colors.text)),
                    action.label,
                    colors.text,
                    colors,
                );
                if item.clicked() {
                    launch(action.command, simulate);
                    outcome.close = true;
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

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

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
        let mut month_title = label(format!("{} {}", MONTHS[self.month as usize - 1], self.year))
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
                .child(label("Today").text_size(12.0).text_color(colors.accent))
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
        for day in WEEKDAYS {
            head = head.child(
                row()
                    .width(36.0)
                    .justify(Justify::Center)
                    .child(caption(&day[..2], colors)),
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
        let today_line = format!(
            "{}, {} {} {}",
            WEEKDAYS[weekday(ty, tm, td) as usize],
            td,
            MONTHS[tm as usize - 1],
            ty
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

/// An output from `wpctl status`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sink {
    id: u32,
    name: String,
    default: bool,
}

/// The `Sinks:` of the `Audio` part of `wpctl status`, and the default sink's volume when shown.
fn parse_sinks_and_default(status: &str) -> (Vec<Sink>, Option<system::AudioState>) {
    let mut sinks = Vec::new();
    let mut default_audio = None;
    let mut in_audio = false;
    let mut in_sinks = false;
    for line in status.lines() {
        let clean: String = line
            .chars()
            .map(|c| if "│├└─".contains(c) { ' ' } else { c })
            .collect();
        let text = clean.trim();
        if !line.starts_with(' ') && !line.starts_with('│') && !text.is_empty() {
            in_audio = text == "Audio";
            in_sinks = false;
            continue;
        }
        if !in_audio {
            continue;
        }
        if text.ends_with(':') {
            in_sinks = text == "Sinks:";
            continue;
        }
        if !in_sinks || text.is_empty() {
            continue;
        }
        let default = text.starts_with('*');
        let text = text.trim_start_matches('*').trim();
        let Some((id, rest)) = text.split_once('.') else {
            continue;
        };
        let Ok(id) = id.trim().parse() else {
            continue;
        };
        if default
            && let Some((_, vol_part)) = rest.split_once("[vol:")
            && let Some(inner) = vol_part.split(']').next()
            && let Some(level) = inner
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f32>().ok())
        {
            default_audio = Some(system::AudioState {
                available: true,
                percent: (level * 100.0).round().clamp(0.0, 200.0) as u32,
                muted: inner.contains("MUTED"),
            });
        }
        let name = rest
            .split(" [vol:")
            .next()
            .unwrap_or(rest)
            .trim()
            .to_owned();
        sinks.push(Sink { id, name, default });
    }
    (sinks, default_audio)
}

#[cfg(test)]
fn parse_sinks(status: &str) -> Vec<Sink> {
    parse_sinks_and_default(status).0
}

#[derive(Default)]
struct AudioPanel {
    state: Option<system::AudioState>,
    sinks: Vec<Sink>,
    volume: f32,
    sent: f32,
    pending_volume: Arc<AtomicI32>,
    volume_tx: Option<Sender<()>>,
    rx: Option<Receiver<(system::AudioState, Vec<Sink>)>>,
    waker: Option<Waker>,
    simulate: bool,
}

impl AudioPanel {
    fn start(&mut self, waker: Waker, simulate: bool) {
        self.simulate = simulate;
        self.waker = Some(waker.clone());
        self.pending_volume.store(-1, Ordering::Relaxed);
        self.load(waker);
    }

    fn load(&mut self, waker: Waker) {
        let simulate = self.simulate;
        self.rx = Some(background(waker, move || {
            if simulate {
                let state = system::AudioState {
                    available: true,
                    percent: 68,
                    muted: false,
                };
                let sinks = vec![
                    Sink {
                        id: 48,
                        name: "Built-in Audio Analog Stereo".into(),
                        default: true,
                    },
                    Sink {
                        id: 51,
                        name: "USB Headset".into(),
                        default: false,
                    },
                ];
                return (state, sinks);
            }
            let status = Command::new("wpctl")
                .arg("status")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let (sinks, parsed) = parse_sinks_and_default(&status);
            let state = parsed.unwrap_or_else(system::read_audio);
            (state, sinks)
        }));
    }

    fn set_volume_async(&mut self, percent: f32) {
        self.pending_volume
            .store(percent.round().clamp(0.0, 150.0) as i32, Ordering::SeqCst);
        let tx = self.volume_tx.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<()>();
            let pending = Arc::clone(&self.pending_volume);
            std::thread::spawn(move || {
                while rx.recv().is_ok() {
                    while rx.try_recv().is_ok() {}
                    let target = pending.swap(-1, Ordering::SeqCst);
                    if target >= 0 {
                        let value = format!("{:.2}", target as f32 / 100.0);
                        let _ = Command::new("wpctl")
                            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &value])
                            .status();
                    }
                }
            });
            tx
        });
        let _ = tx.send(());
    }

    fn render(&mut self, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        if let Some((state, sinks)) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.volume = state.percent.min(150) as f32;
            self.sent = self.volume;
            self.state = Some(state);
            self.sinks = sinks;
        }
        let _ = outcome;
        let Some(state) = self.state.clone() else {
            return caption("Reading the sound settings…", colors);
        };
        if !state.available {
            return column()
                .gap(8.0)
                .child(title("Sound", colors))
                .child(caption("No sound output was found.", colors));
        }
        let muted = state.muted;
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
            .hover_background(colors.text.with_alpha(0.12))
            .child(glyph(
                if muted { UiIcon::Mute } else { UiIcon::Volume },
                18.0,
                if muted { colors.on_accent } else { colors.text },
            ));
        if mute.clicked() {
            if let Some(s) = &mut self.state {
                s.muted = !s.muted;
            }
            if !self.simulate {
                std::thread::spawn(system::toggle_audio_mute);
            }
        }
        let mut level = self.volume;
        let control = slider("audio-volume", &mut level, 0.0, 100.0).grow(1.0);
        if (level - self.volume).abs() > f32::EPSILON {
            self.volume = level.round();
        }
        if (self.volume - self.sent).abs() >= 1.0 {
            self.sent = self.volume;
            if !self.simulate {
                self.set_volume_async(self.volume);
            }
        }
        let mut body = column()
            .gap(10.0)
            .child(
                row()
                    .align(Align::Center)
                    .child(title("Sound", colors).grow(1.0))
                    .child(caption(&format!("{}%", self.volume as u32), colors)),
            )
            .child(
                row()
                    .align(Align::Center)
                    .gap(10.0)
                    .child(mute)
                    .child(control),
            );
        if self.sinks.len() > 1 {
            body = body
                .child(div().height(1.0).background(colors.line))
                .child(caption("Output", colors));
            let mut chosen = None;
            for sink in &self.sinks {
                let icon = glyph(
                    if sink.default {
                        UiIcon::CheckCircle
                    } else {
                        UiIcon::Speaker
                    },
                    16.0,
                    if sink.default {
                        colors.accent
                    } else {
                        colors.muted
                    },
                );
                let item = menu_row(
                    &format!("sink-{}", sink.id),
                    Some(icon),
                    &sink.name,
                    colors.text,
                    colors,
                );
                if item.clicked() && !sink.default {
                    chosen = Some(sink.id);
                }
                body = body.child(item);
            }
            if let Some(id) = chosen {
                for sink in &mut self.sinks {
                    sink.default = sink.id == id;
                }
                if !self.simulate {
                    std::thread::spawn(move || {
                        let _ = Command::new("wpctl")
                            .args(["set-default", &id.to_string()])
                            .status();
                    });
                }
            }
        }
        body
    }
}

// Network.

/// A Wi-Fi network from `iwctl station <device> get-networks`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WifiNetwork {
    name: String,
    security: String,
    /// Out of 4.
    signal: u8,
    connected: bool,
}

/// Removes the terminal colors `iwctl` writes.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_networks(output: &str) -> Vec<WifiNetwork> {
    let text = strip_ansi(output);
    let mut rows = Vec::new();
    let mut dashes = 0;
    for line in text.lines() {
        if line.trim_start().starts_with("----") {
            dashes += 1;
            continue;
        }
        if dashes < 2 || line.trim().is_empty() {
            continue;
        }
        let connected = line.trim_start().starts_with('>');
        let line = line.trim_start().trim_start_matches('>');
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [name @ .., security, signal] = parts.as_slice() else {
            continue;
        };
        if name.is_empty() || !signal.chars().all(|c| c == '*') {
            continue;
        }
        rows.push(WifiNetwork {
            name: name.join(" "),
            security: (*security).to_owned(),
            signal: signal.len().min(4) as u8,
            connected,
        });
    }
    rows
}

fn known_networks() -> Vec<String> {
    let out = Command::new("iwctl")
        .args(["known-networks", "list"])
        .output()
        .map(|o| strip_ansi(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default();
    let mut dashes = 0;
    let mut names = Vec::new();
    for line in out.lines() {
        if line.trim_start().starts_with("----") {
            dashes += 1;
            continue;
        }
        if dashes < 2 {
            continue;
        }
        // Name, security, then the last-connected time, which has spaces of its own.
        let parts: Vec<&str> = line
            .split("  ")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if let Some(name) = parts.first() {
            names.push((*name).to_owned());
        }
    }
    names
}

fn wifi_device() -> Option<String> {
    std::fs::read_dir("/sys/class/net")
        .ok()?
        .flatten()
        .find_map(|entry| {
            entry
                .path()
                .join("wireless")
                .is_dir()
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
}

struct NetworkScan {
    state: system::NetworkState,
    device: Option<String>,
    networks: Vec<WifiNetwork>,
    known: Vec<String>,
}

#[derive(Default)]
struct NetworkPanel {
    scan: Option<NetworkScan>,
    rx: Option<Receiver<NetworkScan>>,
    action: Option<Receiver<Result<(), String>>>,
    waker: Option<Waker>,
    /// The network whose passphrase is being typed.
    asking: Option<String>,
    passphrase: Option<TextField>,
    status: Option<String>,
    simulate: bool,
}

fn read_networks(dev: &str) -> Vec<WifiNetwork> {
    Command::new("iwctl")
        .args(["station", dev, "get-networks"])
        .output()
        .map(|o| parse_networks(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn snapshot_network(device: Option<String>) -> NetworkScan {
    let networks = device.as_deref().map(read_networks).unwrap_or_default();
    let known = if device.is_some() {
        known_networks()
    } else {
        Vec::new()
    };
    NetworkScan {
        state: system::read_network(),
        device,
        networks,
        known,
    }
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
                    device: Some("wlan0".into()),
                    networks: parse_networks(
                        "  Available networks\n----\n  Network name  Security  Signal\n----\n  > TessNet    psk    ****\n    Café Guest    open   **\n",
                    ),
                    known: vec!["TessNet".into()],
                });
                waker.wake();
                return;
            }
            let device = wifi_device();
            if tx.send(snapshot_network(device.clone())).is_err() {
                return;
            }
            waker.wake();
            if scan && let Some(dev) = device {
                let _ = Command::new("iwctl")
                    .args(["station", &dev, "scan"])
                    .status();
                std::thread::sleep(std::time::Duration::from_secs(2));
                if tx.send(snapshot_network(Some(dev))).is_ok() {
                    waker.wake();
                }
            }
        });
    }

    fn run(&mut self, args: Vec<String>, done: &str) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        self.status = Some(done.to_owned());
        if self.simulate {
            return;
        }
        self.action = Some(background(waker, move || {
            let out = Command::new("iwctl")
                .args(&args)
                .output()
                .map_err(|e| e.to_string())?;
            if out.status.success() {
                Ok(())
            } else {
                let err = strip_ansi(&String::from_utf8_lossy(&out.stdout))
                    + &String::from_utf8_lossy(&out.stderr);
                Err(err.trim().to_owned())
            }
        }));
    }

    fn render(&mut self, cx: &mut Cx, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        let _ = outcome;
        if let Some(rx) = &self.rx {
            while let Ok(scan) = rx.try_recv() {
                self.scan = Some(scan);
                if self.status.as_deref() == Some("Scanning…") {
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
                        "That didn't work.".into()
                    } else {
                        e
                    })
                }
            }
            self.refresh(false);
        }
        let Some(scan) = &self.scan else {
            return column()
                .gap(8.0)
                .child(title("Network", colors))
                .child(caption("Looking for networks…", colors));
        };
        let state = scan.state.clone();
        let summary = if !state.online {
            "Not connected".to_owned()
        } else if state.wifi {
            format!("Connected to {}", state.name)
        } else {
            format!("Wired ({})", state.name)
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
                        .child(title("Network", colors))
                        .child(caption(&summary, colors)),
                )
                .child(rescan.clone()),
        );
        if rescan.clicked() {
            self.status = Some("Scanning…".into());
            self.refresh(true);
            return body;
        }
        let Some(device) = scan.device.clone() else {
            return body.child(caption("This computer has no Wi-Fi.", colors));
        };
        let networks = scan.networks.clone();
        let known = scan.known.clone();
        body = body.child(div().height(1.0).background(colors.line));
        if networks.is_empty() {
            body = body.child(caption("No Wi-Fi networks in range.", colors));
        }
        let mut list = scroll_y("networks").max_height(300.0).gap(1.0);
        let mut chosen = None;
        for net in &networks {
            let bars = match net.signal {
                0 | 1 => UiIcon::WifiLow,
                2 | 3 => UiIcon::WifiHigh,
                _ => UiIcon::Wifi,
            };
            let secured = net.security != "open";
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
                line = line.child(caption("Connected", colors));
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
            if self.asking.as_deref() == Some(net.name.as_str())
                && let Some(field) = &mut self.passphrase
            {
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
                        label("Join")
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
                    let name = net.name.clone();
                    self.run(
                        vec![
                            "--passphrase".into(),
                            pass,
                            "station".into(),
                            device.clone(),
                            "connect".into(),
                            name.clone(),
                        ],
                        &format!("Joining {name}…"),
                    );
                }
            }
        }
        body = body.child(list);
        if let Some(net) = chosen {
            if net.connected {
                self.run(
                    vec!["station".into(), device.clone(), "disconnect".into()],
                    "Disconnecting…",
                );
            } else if net.security == "open" || known.contains(&net.name) {
                self.run(
                    vec![
                        "station".into(),
                        device.clone(),
                        "connect".into(),
                        net.name.clone(),
                    ],
                    &format!("Joining {}…", net.name),
                );
            } else {
                self.asking = Some(net.name.clone());
                self.passphrase = Some(
                    TextField::new("")
                        .with_placeholder("Passphrase")
                        .with_secret(),
                );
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
            return body.child(caption("Loading…", colors));
        };
        if items.is_empty() {
            let open = menu_row("tray-activate", None, "Open", colors.text, colors);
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
        let new = menu_row(
            "app-new",
            Some(glyph(UiIcon::Plus, 16.0, colors.text)),
            if self.windows.is_empty() {
                "Open"
            } else {
                "New window"
            },
            colors.text,
            colors,
        );
        if new.clicked() {
            launch(&self.launch, simulate);
            outcome.close = true;
        }
        body = body.child(new);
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
            if self.pinned {
                "Unpin from dock"
            } else {
                "Pin to dock"
            },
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
            let text = if self.windows.len() == 1 {
                "Close window".to_owned()
            } else {
                format!("Close {} windows", self.windows.len())
            };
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
            Content::Network(NetworkPanel::default()),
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
            let mut view = PopupView {
                look: Appearance::load(),
                at: At::parse("top false 36 8 6 0 24 4 28 28").expect("at"),
                width: 300.0,
                simulate: true,
                content,
                icons: IconCache::default(),
                started: false,
            };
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
            ui.frame(&mut view, size, 1.0, 0.016);
            assert!(ui.close_requested());
        }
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
    fn reads_sinks_from_wpctl_status() {
        let status = "PipeWire 'pipewire-0' [1.2.7]\n └─ Clients:\n        33. WirePlumber\n\nAudio\n ├─ Devices:\n │      42. Built-in Audio                      [alsa]\n │  \n ├─ Sinks:\n │  *   48. Built-in Audio Analog Stereo        [vol: 0.40]\n │      51. USB Headset                         [vol: 1.00 MUTED]\n │  \n ├─ Sources:\n │  *   49. Built-in Audio Analog Stereo        [vol: 1.00]\n\nVideo\n ├─ Sinks:\n │      70. Fake                                [vol: 1.00]\n";
        let (sinks, audio) = parse_sinks_and_default(status);
        assert_eq!(
            sinks,
            vec![
                Sink {
                    id: 48,
                    name: "Built-in Audio Analog Stereo".into(),
                    default: true
                },
                Sink {
                    id: 51,
                    name: "USB Headset".into(),
                    default: false
                },
            ]
        );
        assert_eq!(
            audio,
            Some(system::AudioState {
                available: true,
                percent: 40,
                muted: false,
            })
        );
        assert_eq!(parse_sinks(status), sinks);
        let muted = "Audio\n ├─ Sinks:\n │  *   51. USB Headset [vol: 0.75 MUTED]\n";
        assert_eq!(
            parse_sinks_and_default(muted).1,
            Some(system::AudioState {
                available: true,
                percent: 75,
                muted: true,
            })
        );
    }

    #[test]
    fn reads_wifi_networks_from_iwctl() {
        let out = "\u{1b}[1;37m                               Available networks\u{1b}[0m\n--------------------------------------------------------------------------------\n\u{1b}[1;90m      Network name                      Security            Signal\u{1b}[0m\n--------------------------------------------------------------------------------\n  \u{1b}[1;90m> \u{1b}[0m  Home Net                          psk                 ****\u{1b}[1;90m\u{1b}[0m\n      Café                              open                **\u{1b}[1;90m**\u{1b}[0m\n";
        assert_eq!(
            parse_networks(out),
            vec![
                WifiNetwork {
                    name: "Home Net".into(),
                    security: "psk".into(),
                    signal: 4,
                    connected: true
                },
                WifiNetwork {
                    name: "Café".into(),
                    security: "open".into(),
                    signal: 4,
                    connected: false
                },
            ]
        );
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
