//! The `tess-bar` UI view: renders horizontal or vertical bars and docks with modular built-in
//! and custom script widgets, updated by background worker threads.

use crate::hypr::{self, HyprState, WindowItem};
use crate::icons::{self, AppIcon, IconCache};
use crate::ipc;
use crate::popup::{self, Popup};
use crate::system::{
    self, AudioState, BatteryState, CustomState, ModuleTone, NetworkState, StrataState,
    StrataStatus,
};
use crate::tray::{self, TrayItem};
use g1::ui::{
    Align, Color, Cx, Element, InputEvent, Justify, Rect, View, Waker, column, div, image, label,
    row,
};
use g1::uic::{ThemeColors, UiIcon, ornate, panel_frame, ui_icon_styled};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tess_bar::{
    BarConfig, BarMode, Config, DisplayMode, Layout, ModuleConfig, ModuleStyle, Radius,
};
use tess_ui::{Appearance, Titlebar};

/// The modules the bar draws itself; any other name is a `[module.<name>]` script.
const BUILT_IN: [&str; 14] = [
    "menu",
    "workspaces",
    "windows",
    "clock",
    "tray",
    "audio",
    "network",
    "battery",
    "layout",
    "strata",
    "settings",
    "power",
    "separator",
    "spacer",
];

enum Update {
    Hypr(HyprState),
    Clock(String),
    Audio(AudioState),
    Network(NetworkState),
    Battery(BatteryState),
    Strata(StrataState),
    Tray(Vec<TrayItem>),
    Custom(String, CustomState),
    ConfigChanged,
}

/// What the poll thread reads, replaced when `bar.conf` changes.
type Shared = Arc<Mutex<(Config, BarConfig)>>;

pub(crate) struct BarView {
    section: String,
    monitor: Option<String>,
    simulate: bool,
    config_path: Option<PathBuf>,
    config_text: String,
    config: Config,
    bar: BarConfig,
    shared: Shared,
    look: Appearance,
    hypr: HyprState,
    clock: String,
    audio: AudioState,
    network: NetworkState,
    battery: BatteryState,
    strata: StrataState,
    tray: Vec<TrayItem>,
    tray_images: HashMap<String, g1::ui::Image>,
    custom: BTreeMap<String, CustomState>,
    icons: IconCache,
    workers_started: bool,
    rx: Receiver<Update>,
    tx: Sender<Update>,
    refresh_tx: Option<Sender<String>>,
    socket_path: Option<PathBuf>,
    /// Set by `item` when the element it builds is under the mouse.
    hover_hit: Cell<bool>,
    /// The module under the mouse in the last frame, which the wheel goes to.
    hovered_module: Option<String>,
    /// The window to focus next in each app group of the dock, for cycling.
    cycle: HashMap<String, usize>,
}

impl Drop for BarView {
    fn drop(&mut self) {
        if let Some(path) = &self.socket_path {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How a module item stands out from the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    /// Selected, such as the focused window.
    Active,
    /// Filled with the accent color.
    Accent,
}

/// Colors and sizes of one frame.
struct Paint {
    colors: ThemeColors,
    hover: Color,
    active: Color,
    radius: f32,
    icon: f32,
    text: f32,
    vertical: bool,
    dock: bool,
    style: ModuleStyle,
}

enum ChipIcon {
    None,
    Glyph(UiIcon),
    Image(g1::ui::Image),
}

impl From<AppIcon> for ChipIcon {
    fn from(icon: AppIcon) -> ChipIcon {
        match icon {
            AppIcon::Image(img) => ChipIcon::Image(img),
            AppIcon::Glyph(glyph) => ChipIcon::Glyph(glyph),
        }
    }
}

/// One app in the `windows` module: pinned, running or both.
#[derive(Debug, Clone, PartialEq)]
struct AppGroup {
    /// The pinned name, or the window class.
    key: String,
    pinned: bool,
    windows: Vec<WindowItem>,
}

/// Whether a window belongs to a pinned app (`firefox` matches `org.mozilla.firefox`).
fn matches_pin(class: &str, pin: &str) -> bool {
    let (class, pin) = (class.to_ascii_lowercase(), pin.trim().to_ascii_lowercase());
    !pin.is_empty() && (class == pin || class.contains(&pin))
}

/// Pinned apps in their order, then the other running apps in the order their windows appear.
fn group_windows(pinned: &[String], windows: &[WindowItem]) -> Vec<AppGroup> {
    let mut groups: Vec<AppGroup> = pinned
        .iter()
        .map(|pin| AppGroup {
            key: pin.clone(),
            pinned: true,
            windows: Vec::new(),
        })
        .collect();
    for win in windows {
        let pinned_at = groups
            .iter()
            .position(|g| g.pinned && matches_pin(&win.class, &g.key));
        let index = pinned_at.or_else(|| {
            groups
                .iter()
                .position(|g| !g.pinned && g.key.eq_ignore_ascii_case(&win.class))
        });
        match index {
            Some(i) => groups[i].windows.push(win.clone()),
            None => groups.push(AppGroup {
                key: win.class.clone(),
                pinned: false,
                windows: vec![win.clone()],
            }),
        }
    }
    groups
}

/// The window a click on a group focuses: the one after the focused one, else the first.
fn next_in_group(group: &AppGroup, cursor: usize) -> Option<&WindowItem> {
    if group.windows.is_empty() {
        return None;
    }
    match group.windows.iter().position(|w| w.focused) {
        Some(focused) => group.windows.get((focused + 1) % group.windows.len()),
        None => group.windows.get(cursor % group.windows.len()),
    }
}

impl BarView {
    pub(crate) fn new(
        section: String,
        monitor: Option<String>,
        config_path: Option<PathBuf>,
        config: Config,
        bar: BarConfig,
        simulate: bool,
    ) -> BarView {
        let (tx, rx) = mpsc::channel();
        let config_text = config_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let clock_format = clock_format(&config);

        let (hypr, audio, network, battery, strata, tray) = if simulate {
            (
                hypr::simulated_state(),
                AudioState {
                    available: true,
                    percent: 68,
                    muted: false,
                },
                NetworkState {
                    online: true,
                    wifi: true,
                    name: "TessNet".into(),
                },
                BatteryState {
                    present: true,
                    percent: 84,
                    charging: false,
                },
                StrataState {
                    status: StrataStatus::Running,
                    detail: "On".into(),
                },
                tray::simulated_items(),
            )
        } else {
            Default::default()
        };

        BarView {
            section,
            monitor,
            simulate,
            config_path,
            config_text,
            shared: Arc::new(Mutex::new((config.clone(), bar.clone()))),
            config,
            bar,
            look: Appearance::load(),
            hypr,
            clock: system::read_clock(&clock_format).0,
            audio,
            network,
            battery,
            strata,
            tray,
            tray_images: HashMap::new(),
            custom: BTreeMap::new(),
            icons: IconCache::default(),
            workers_started: false,
            rx,
            tx,
            refresh_tx: None,
            socket_path: None,
            hover_hit: Cell::new(false),
            hovered_module: None,
            cycle: HashMap::new(),
        }
    }

    fn start_workers(&mut self, waker: Waker) {
        self.workers_started = true;
        self.icons.start(waker.clone());
        if self.simulate {
            return;
        }

        let (refresh_tx, refresh_rx) = mpsc::channel::<String>();
        self.refresh_tx = Some(refresh_tx.clone());

        // `tess-bar refresh [module]`.
        {
            let wake_ipc = waker.clone();
            self.socket_path = ipc::listen(
                &self.section,
                self.monitor.as_deref(),
                refresh_tx,
                move || wake_ipc.wake(),
            );
        }

        // bar.conf, theme.conf and desktop.lua in ~/.config/tessos.
        if let Some(dir) = self.config_path.as_ref().and_then(|p| p.parent()) {
            let dir = dir.to_path_buf();
            let tx = self.tx.clone();
            let wake = waker.clone();
            std::thread::spawn(move || {
                let Ok(mut watcher) = g1::fs::Watcher::new(&dir) else {
                    return;
                };
                loop {
                    std::thread::sleep(Duration::from_millis(300));
                    let mut saw = false;
                    while let Ok(Some(_)) = watcher.try_next() {
                        saw = true;
                    }
                    if saw {
                        if tx.send(Update::ConfigChanged).is_err() {
                            break;
                        }
                        wake.wake();
                    }
                }
            });
        }

        // Hyprland's event stream, reconnecting if Hyprland restarts its socket.
        {
            let tx = self.tx.clone();
            let wake = waker.clone();
            let mon = self.monitor.clone();
            std::thread::spawn(move || {
                loop {
                    if let Some(state) = hypr::snapshot(mon.as_deref()) {
                        if tx.send(Update::Hypr(state)).is_err() {
                            return;
                        }
                        wake.wake();
                    }
                    hypr::watch_events(|| {
                        if let Some(state) = hypr::snapshot(mon.as_deref()) {
                            let _ = tx.send(Update::Hypr(state));
                            wake.wake();
                        }
                    });
                    std::thread::sleep(Duration::from_secs(2));
                }
            });
        }

        // The tray, whether or not this bar shows it now, so a reload can add it.
        {
            let (tray_tx, tray_rx) = mpsc::channel();
            let tx = self.tx.clone();
            let wake = waker.clone();
            let wake_fwd = waker.clone();
            std::thread::spawn(move || {
                tray::run(tray_tx, move || wake.wake());
            });
            std::thread::spawn(move || {
                while let Ok(items) = tray_rx.recv() {
                    if tx.send(Update::Tray(items)).is_err() {
                        break;
                    }
                    wake_fwd.wake();
                }
            });
        }

        // Status and custom scripts.
        {
            let tx = self.tx.clone();
            let shared = self.shared.clone();
            let mon = self.monitor.clone();
            std::thread::spawn(move || {
                poll_loop(tx, waker, refresh_rx, shared, mon);
            });
        }
    }

    fn request_refresh(&self, target: &str) {
        if let Some(tx) = &self.refresh_tx {
            let _ = tx.send(target.to_owned());
        }
    }

    fn drain_updates(&mut self, cx: &mut Cx) {
        while let Ok(update) = self.rx.try_recv() {
            match update {
                Update::Hypr(state) => self.hypr = state,
                Update::Clock(text) => self.clock = text,
                Update::Audio(audio) => self.audio = audio,
                Update::Network(net) => self.network = net,
                Update::Battery(bat) => self.battery = bat,
                Update::Strata(strata) => self.strata = strata,
                Update::Tray(items) => self.set_tray(items),
                Update::Custom(name, state) => {
                    self.custom.insert(name, state);
                }
                Update::ConfigChanged => self.reload_config(cx),
            }
        }
    }

    fn set_tray(&mut self, items: Vec<TrayItem>) {
        self.tray_images.clear();
        for item in &items {
            if let Some((w, h, argb)) = &item.pixmap
                && let Some(img) = icons::pixmap_image(*w, *h, argb)
            {
                self.tray_images.insert(item.id.clone(), img);
            }
        }
        self.tray = items;
    }

    fn reload_config(&mut self, cx: &mut Cx) {
        self.look = Appearance::load();
        if let Some(state) = (!self.simulate)
            .then(|| hypr::snapshot(self.monitor.as_deref()))
            .flatten()
        {
            self.hypr = state;
        }
        let Some(path) = &self.config_path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        if text == self.config_text {
            return;
        }
        let (parsed, problems) = tess_bar::parse(&text);
        for problem in problems {
            eprintln!("tess-bar: {}: {problem}", path.display());
        }
        let mut bar = parsed.bars.get(&self.section).cloned().unwrap_or_default();
        crate::apply_env_overrides(&mut bar);
        if crate::geometry(&bar) != crate::geometry(&self.bar) {
            // The surface's size and place are fixed when it is made: tess-shell starts the bar
            // again with the new ones.
            cx.close();
        }
        if let Ok(mut shared) = self.shared.lock() {
            *shared = (parsed.clone(), bar.clone());
        }
        self.bar = bar;
        self.config = parsed;
        self.config_text = text;
        self.request_refresh("");
    }

    fn module_cfg(&self, name: &str) -> ModuleConfig {
        self.config.modules.get(name).cloned().unwrap_or_default()
    }

    fn tone_color(tone: ModuleTone, colors: &ThemeColors) -> Color {
        match tone {
            ModuleTone::Normal => colors.text,
            ModuleTone::Muted => colors.muted,
            ModuleTone::Accent => colors.accent,
            ModuleTone::Success => colors.success,
            ModuleTone::Warning => colors.warning,
            ModuleTone::Danger => colors.danger,
        }
    }

    /// A module's display mode: its own, else `default` for modules that read better with text,
    /// else the bar's.
    fn display(&self, cfg: &ModuleConfig, default: Option<DisplayMode>) -> DisplayMode {
        cfg.display.or(default).unwrap_or(self.bar.display)
    }

    /// Icon and text side by side (or stacked on a vertical bar).
    fn content(icon: ChipIcon, text: Option<&str>, fg: Color, p: &Paint) -> Element {
        let mut inner = if p.vertical {
            column().align(Align::Center).gap(2.0)
        } else {
            row().align(Align::Center).gap(6.0)
        };
        match icon {
            ChipIcon::None => {}
            ChipIcon::Glyph(g) => inner = inner.child(ui_icon_styled(g, p.icon, fg)),
            ChipIcon::Image(img) => {
                inner = inner.child(image(&img).size(p.icon, p.icon).rounded(p.icon * 0.22));
            }
        }
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            inner = inner.child(
                label(t.to_owned())
                    .text_size(p.text)
                    .text_color(fg)
                    .medium()
                    .nowrap(),
            );
        }
        inner
    }

    /// An interactive module item around `content`.
    fn item(&self, id: &str, content: Element, look: Look, text_only: bool, p: &Paint) -> Element {
        let c = &p.colors;
        let (bg, border) = match (look, p.style) {
            (Look::Accent, _) => (c.accent, Color::TRANSPARENT),
            (Look::Active, ModuleStyle::Flat) => (p.active, Color::TRANSPARENT),
            (Look::Active, ModuleStyle::Chips) => (p.active, c.border),
            (Look::Plain, ModuleStyle::Flat) => (Color::TRANSPARENT, Color::TRANSPARENT),
            (Look::Plain, ModuleStyle::Chips) => (c.field, c.border),
        };
        let hover = if look == Look::Accent {
            c.accent.lerp(c.on_accent, 0.14)
        } else if bg.a > 0.0 {
            bg.lerp(c.text, 0.08)
        } else {
            p.hover
        };
        let (px, py) = if p.dock {
            (6.0, 5.0)
        } else if text_only {
            (9.0, 4.0)
        } else if p.vertical {
            (5.0, 6.0)
        } else {
            (7.0, 5.0)
        };
        let el = div()
            .id(id)
            .interactive()
            .padding_xy(px, py)
            .rounded(p.radius)
            .background(bg)
            .border(if border.a > 0.0 { 1.0 } else { 0.0 }, border)
            .hover_background(hover)
            .child(content);
        if el.hovered() {
            self.hover_hit.set(true);
        }
        el
    }

    fn apply_display(
        mode: DisplayMode,
        icon: ChipIcon,
        text: Option<&str>,
        vertical: bool,
    ) -> (ChipIcon, Option<&str>) {
        let has_icon = !matches!(icon, ChipIcon::None);
        match mode {
            _ if vertical && has_icon => (icon, None),
            DisplayMode::Icon if has_icon => (icon, None),
            DisplayMode::Text => (ChipIcon::None, text),
            _ => (icon, text),
        }
    }

    /// A simple module: icon and text, a look, and its own click handling by the caller.
    #[allow(clippy::too_many_arguments)]
    fn simple(
        &self,
        id: &str,
        mode: DisplayMode,
        icon: ChipIcon,
        text: &str,
        fg: Color,
        look: Look,
        p: &Paint,
    ) -> Element {
        let (icon, text) = Self::apply_display(mode, icon, Some(text), p.vertical);
        let text_only = matches!(icon, ChipIcon::None);
        let fg = if look == Look::Accent {
            p.colors.on_accent
        } else {
            fg
        };
        self.item(id, Self::content(icon, text, fg, p), look, text_only, p)
    }

    fn open_popup(&self, kind: Popup, cx: &Cx, id: &str) {
        if self.simulate {
            return;
        }
        let rect = cx.rect_of(id).unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        popup::open(kind, self.monitor.as_deref(), &self.bar, rect);
    }

    fn render_menu(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("menu");
        let glyph = cfg
            .icon
            .as_deref()
            .and_then(icons::parse_icon)
            .unwrap_or(UiIcon::Grid);
        let text = cfg.label.as_deref().unwrap_or("Tess");
        let mode = self.display(&cfg, None);
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            text,
            p.colors.accent,
            if p.dock { Look::Plain } else { Look::Accent },
            p,
        );
        if el.clicked() {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Start, cx, key),
            }
        } else if el.right_clicked() {
            match cfg.on_right_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => system::spawn_shell("tess-shell toggle search"),
            }
        }
        el
    }

    fn render_workspaces(&mut self, p: &Paint) -> Element {
        let cfg = self.module_cfg("workspaces");
        let scope = cfg.scope.as_deref().unwrap_or("monitor");
        let show_empty = cfg.show_empty.unwrap_or(false);
        let dots = cfg.extra.get("style").is_some_and(|s| s == "dots");
        let mut group = if p.vertical {
            column().align(Align::Center).gap(3.0)
        } else {
            row().align(Align::Center).gap(3.0)
        };
        let workspaces: Vec<_> = self
            .hypr
            .workspaces
            .iter()
            .filter(|w| {
                (scope != "monitor" || self.monitor.as_deref().is_none_or(|m| w.monitor == m))
                    && (show_empty || w.windows > 0 || w.active)
            })
            .cloned()
            .collect();
        let c = &p.colors;
        for ws in workspaces {
            let id = format!("ws-{}", ws.id);
            let fg = if ws.active {
                c.on_accent
            } else if ws.windows > 0 {
                c.text
            } else {
                c.muted
            };
            let look = if ws.active { Look::Accent } else { Look::Plain };
            let el = if dots {
                let (w, h) = match (ws.active, p.vertical) {
                    (true, false) => (18.0, 8.0),
                    (true, true) => (8.0, 18.0),
                    _ => (8.0, 8.0),
                };
                let dot = div()
                    .width(w)
                    .height(h)
                    .rounded(4.0)
                    .background(if ws.active {
                        c.accent
                    } else if ws.windows > 0 {
                        c.text.with_alpha(0.6)
                    } else {
                        c.muted.with_alpha(0.5)
                    });
                self.item(&id, dot, Look::Plain, false, p)
            } else {
                let text = label(ws.name.clone())
                    .text_size(p.text)
                    .text_color(fg)
                    .medium()
                    .nowrap();
                let content = row()
                    .min_width(p.icon + 2.0)
                    .justify(Justify::Center)
                    .child(text);
                self.item(&id, content, look, true, p)
            };
            if el.clicked() {
                if self.simulate {
                    for w in &mut self.hypr.workspaces {
                        w.active = w.id == ws.id;
                    }
                    self.hypr.active_workspace = ws.id;
                } else {
                    hypr::switch_workspace(ws.id);
                }
            }
            group = group.child(el);
        }
        group
    }

    fn render_windows(&mut self, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("windows");
        let mode = self.display(&cfg, None);
        let scope = cfg.scope.as_deref().unwrap_or("monitor");
        let max_chars = cfg.max_chars.unwrap_or(24);
        let grouped = cfg
            .extra
            .get("group")
            .map_or(p.dock, |v| matches!(v.as_str(), "true" | "yes" | "1"));
        let windows: Vec<WindowItem> = self
            .hypr
            .windows
            .iter()
            .filter(|w| match scope {
                "workspace" => w.workspace_id == self.hypr.active_workspace,
                "all" => true,
                _ => self.monitor.as_deref().is_none_or(|m| w.monitor == m),
            })
            .cloned()
            .collect();

        let groups: Vec<AppGroup> = if grouped {
            group_windows(&cfg.pinned, &windows)
        } else {
            let mut groups = group_windows(&cfg.pinned, &[]);
            groups.retain(|g| !windows.iter().any(|w| matches_pin(&w.class, &g.key)));
            groups.extend(windows.iter().map(|w| AppGroup {
                key: w.class.clone(),
                pinned: false,
                windows: vec![w.clone()],
            }));
            groups
        };

        let mut list = if p.vertical {
            column().align(Align::Center).gap(self.bar.gap as f32)
        } else {
            row().align(Align::Center).gap(self.bar.gap as f32)
        };
        let c = p.colors;
        for group in &groups {
            let id = match group.windows.first() {
                Some(w) if !grouped => format!("win-{}", w.address),
                _ => format!("app-{}", group.key),
            };
            let focused = group.windows.iter().any(|w| w.focused);
            let running = !group.windows.is_empty();
            let app_icon: ChipIcon = self.icons.get(&group.key).into();
            let title = match group
                .windows
                .iter()
                .find(|w| w.focused)
                .or(group.windows.first())
            {
                Some(w) if !w.title.is_empty() => truncate(&w.title, max_chars),
                _ => truncate(&self.icons.display_name(&group.key), max_chars),
            };
            let (icon, text) = Self::apply_display(mode, app_icon, Some(&title), p.vertical);
            let fg = if group.windows.iter().any(|w| !w.minimized) {
                c.text
            } else {
                c.muted
            };
            let mut stack = column().align(Align::Center).gap(3.0);
            stack = stack.child(Self::content(icon, text, fg, p));
            // Dots under the icon: one per window up to three, wide and accented when focused.
            let mut dots = row().gap(3.0).height(4.0).justify(Justify::Center);
            for win in group.windows.iter().take(3) {
                let (width, color) = if win.focused {
                    (12.0, c.accent)
                } else if win.minimized {
                    (8.0, c.text.with_alpha(0.35))
                } else {
                    (4.0, c.text.with_alpha(0.55))
                };
                dots = dots.child(
                    div()
                        .width(width)
                        .height(4.0)
                        .rounded(2.0)
                        .background(color),
                );
            }
            stack = stack.child(dots);
            let look = if focused && !p.dock {
                Look::Active
            } else {
                Look::Plain
            };
            let el = self.item(&id, stack, look, false, p);
            if el.clicked() {
                if self.simulate {
                    let target = next_in_group(group, 0).map(|w| w.address.clone());
                    for w in &mut self.hypr.windows {
                        let selected = Some(&w.address) == target.as_ref();
                        if selected {
                            w.minimized = group.windows.len() == 1 && w.focused;
                        }
                        w.focused = selected && !w.minimized;
                    }
                } else if running {
                    let cursor = self.cycle.entry(group.key.clone()).or_default();
                    if let Some(win) = next_in_group(group, *cursor) {
                        hypr::activate_window(win, group.windows.len() == 1);
                    }
                    *cursor += 1;
                } else {
                    system::spawn_shell(&self.icons.launch_command(&group.key));
                }
            } else if el.right_clicked() && !self.simulate {
                let addresses: Vec<String> =
                    group.windows.iter().map(|w| w.address.clone()).collect();
                let name = self.icons.display_name(&group.key);
                let launch = self.icons.launch_command(&group.key);
                self.open_popup(
                    Popup::App {
                        key: group.key.clone(),
                        name,
                        launch,
                        pinned: group.pinned,
                        windows: addresses,
                    },
                    cx,
                    &id,
                );
            }
            list = list.child(el);
        }
        list
    }

    fn render_layout(&mut self, key: &str, p: &Paint) -> Element {
        let cfg = self.module_cfg("layout");
        let mode = self.display(&cfg, None);
        let layout = self.hypr.layout;
        let glyph = match layout {
            Layout::Floating => UiIcon::AppWindow,
            Layout::Tiled => UiIcon::Grid,
            Layout::Scrolling => UiIcon::Columns3,
        };
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            layout.label(),
            p.colors.text,
            Look::Plain,
            p,
        );
        if el.clicked() {
            let next = layout.next();
            self.hypr.layout = next;
            if !self.simulate {
                let titlebars = self.look.titlebar != Titlebar::Off;
                let refresh = self.refresh_tx.clone();
                std::thread::spawn(move || {
                    hypr::apply_layout(next, titlebars);
                    if let Some(tx) = refresh {
                        let _ = tx.send("hypr".into());
                    }
                });
            }
        }
        el
    }

    fn render_strata(&mut self, key: &str, p: &Paint) -> Element {
        let cfg = self.module_cfg("strata");
        let mode = self.display(&cfg, None);
        let c = &p.colors;
        let fg = match self.strata.status {
            StrataStatus::Running => c.accent,
            StrataStatus::Starting => c.warning,
            StrataStatus::Error => c.danger,
            StrataStatus::Off => c.muted,
        };
        let text = cfg.label.clone().unwrap_or_else(|| {
            if self.strata.detail.is_empty() {
                "AI".into()
            } else {
                format!("AI {}", self.strata.detail.to_lowercase())
            }
        });
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(UiIcon::Sparkles),
            &text,
            fg,
            Look::Plain,
            p,
        );
        if el.clicked() {
            if self.simulate {
                self.strata.status = match self.strata.status {
                    StrataStatus::Running => StrataStatus::Off,
                    _ => StrataStatus::Running,
                };
            } else {
                let current = self.strata.status;
                let refresh = self.refresh_tx.clone();
                std::thread::spawn(move || {
                    system::toggle_strata(current, Some(&cfg));
                    std::thread::sleep(Duration::from_millis(500));
                    if let Some(tx) = refresh {
                        let _ = tx.send("strata".into());
                    }
                });
            }
        }
        el
    }

    fn render_clock(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("clock");
        let text = if self.clock.is_empty() {
            "--:--"
        } else {
            &self.clock
        };
        let (icon, text) = if p.vertical {
            // A vertical bar has room for the time only, one part above the other.
            (
                ChipIcon::None,
                self.clock.rsplit(' ').next().unwrap_or(text),
            )
        } else {
            (ChipIcon::None, text)
        };
        let content = Self::content(icon, Some(text), p.colors.text, p);
        let el = self.item(key, content, Look::Plain, true, p);
        if el.clicked() {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Calendar, cx, key),
            }
        }
        el
    }

    fn render_tray(&mut self, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("tray");
        let mode = self.display(&cfg, None);
        let mut group = if p.vertical {
            column().align(Align::Center).gap(2.0)
        } else {
            row().align(Align::Center).gap(2.0)
        };
        let items: Vec<TrayItem> = self.tray.iter().filter(|i| !i.passive).cloned().collect();
        for item in items {
            let id = format!("tray-{}", item.id);
            let icon = match self.tray_images.get(&item.id) {
                Some(img) => ChipIcon::Image(img.clone()),
                None if !item.icon_name.is_empty() => match self.icons.get(&item.icon_name) {
                    AppIcon::Image(img) => ChipIcon::Image(img),
                    AppIcon::Glyph(_) => self.icons.get(&item.title).into(),
                },
                None => self.icons.get(&item.title).into(),
            };
            let short = truncate(&item.title, 14);
            let el = self.simple(&id, mode, icon, &short, p.colors.text, Look::Plain, p);
            let rect = cx.rect_of(id.as_str());
            let at = rect.map_or((0, 0), |r| (r.x as i32, r.y as i32));
            if el.clicked() && !self.simulate {
                let (svc, path) = (item.service.clone(), item.path.clone());
                std::thread::spawn(move || tray::activate(&svc, &path, tray::Click::Primary, at));
            } else if el.right_clicked() && !self.simulate {
                if item.menu.is_some() {
                    self.open_popup(Popup::Tray(item.clone()), cx, &id);
                } else {
                    let (svc, path) = (item.service.clone(), item.path.clone());
                    std::thread::spawn(move || {
                        tray::activate(&svc, &path, tray::Click::Context, at)
                    });
                }
            }
            group = group.child(el);
        }
        group
    }

    fn render_audio(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("audio");
        let mode = self.display(&cfg, None);
        let a = &self.audio;
        let glyph = if !a.available || a.muted || a.percent == 0 {
            UiIcon::Mute
        } else if a.percent < 34 {
            UiIcon::VolumeQuiet
        } else if a.percent < 67 {
            UiIcon::Volume1
        } else {
            UiIcon::Volume
        };
        let text = if !a.available {
            "No audio".to_owned()
        } else if a.muted {
            "Muted".to_owned()
        } else {
            format!("{}%", a.percent)
        };
        let fg = if a.muted || !a.available {
            p.colors.muted
        } else {
            p.colors.text
        };
        let el = self.simple(key, mode, ChipIcon::Glyph(glyph), &text, fg, Look::Plain, p);
        if el.clicked() {
            if self.simulate {
                self.audio.muted = !self.audio.muted;
            } else if let Some(cmd) = cfg.on_click.as_deref() {
                system::spawn_shell(cmd);
            } else {
                self.open_popup(Popup::Audio, cx, key);
            }
        } else if el.right_clicked() {
            if let Some(cmd) = cfg.on_right_click.as_deref() {
                system::spawn_shell(cmd);
            } else if self.simulate {
                self.audio.muted = !self.audio.muted;
            } else {
                self.audio.muted = !self.audio.muted;
                let refresh = self.refresh_tx.clone();
                std::thread::spawn(move || {
                    system::toggle_audio_mute();
                    if let Some(tx) = refresh {
                        let _ = tx.send("audio".into());
                    }
                });
            }
        }
        el
    }

    fn render_network(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("network");
        let mode = cfg
            .display
            .or_else(|| {
                cfg.show_name.map(|show| {
                    if show {
                        DisplayMode::Both
                    } else {
                        DisplayMode::Icon
                    }
                })
            })
            .unwrap_or(self.bar.display);
        let n = &self.network;
        let glyph = if !n.online {
            UiIcon::WifiOff
        } else if n.wifi {
            UiIcon::Wifi
        } else {
            UiIcon::EthernetPort
        };
        let text = if n.online {
            truncate(&n.name, 16)
        } else {
            "Offline".to_owned()
        };
        let fg = if n.online {
            p.colors.text
        } else {
            p.colors.muted
        };
        let el = self.simple(key, mode, ChipIcon::Glyph(glyph), &text, fg, Look::Plain, p);
        if el.clicked() {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Network, cx, key),
            }
        } else if el.right_clicked()
            && let Some(cmd) = cfg.on_right_click.as_deref()
        {
            system::spawn_shell(cmd);
        }
        el
    }

    fn render_battery(&mut self, key: &str, p: &Paint) -> Option<Element> {
        let cfg = self.module_cfg("battery");
        let always = cfg.always_show.unwrap_or(false);
        if !self.battery.present && !always {
            return None;
        }
        let mode = self.display(&cfg, Some(DisplayMode::Both));
        let b = &self.battery;
        let glyph = if b.charging {
            UiIcon::BatteryCharging
        } else if b.percent >= 80 {
            UiIcon::BatteryFull
        } else if b.percent >= 40 {
            UiIcon::BatteryMedium
        } else if b.percent >= 15 {
            UiIcon::BatteryLow
        } else {
            UiIcon::BatteryWarning
        };
        let fg = if b.charging {
            p.colors.success
        } else if b.present && b.percent < 15 {
            p.colors.danger
        } else {
            p.colors.text
        };
        let text = if b.present {
            format!("{}%", b.percent)
        } else {
            "AC".into()
        };
        let el = self.simple(key, mode, ChipIcon::Glyph(glyph), &text, fg, Look::Plain, p);
        if el.clicked()
            && let Some(cmd) = cfg.on_click.as_deref()
        {
            system::spawn_shell(cmd);
        }
        Some(el)
    }

    fn render_power(&mut self, key: &str, p: &Paint) -> Element {
        let cfg = self.module_cfg("power");
        let mode = self.display(&cfg, None);
        let glyph = cfg
            .icon
            .as_deref()
            .and_then(icons::parse_icon)
            .unwrap_or(UiIcon::Power);
        let text = cfg.label.as_deref().unwrap_or("Power");
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            text,
            p.colors.text,
            Look::Plain,
            p,
        );
        if el.clicked() && !self.simulate {
            system::spawn_shell(cfg.on_click.as_deref().unwrap_or("tess-bar power-menu"));
        }
        el
    }

    /// The cog that opens the settings app.
    fn render_settings(&mut self, key: &str, p: &Paint) -> Element {
        let cfg = self.module_cfg("settings");
        let mode = self.display(&cfg, None);
        let glyph = cfg
            .icon
            .as_deref()
            .and_then(icons::parse_icon)
            .unwrap_or(UiIcon::Settings);
        let text = cfg.label.as_deref().unwrap_or("Settings");
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            text,
            p.colors.text,
            Look::Plain,
            p,
        );
        if el.clicked() && !self.simulate {
            system::spawn_shell(cfg.on_click.as_deref().unwrap_or("tess-settings"));
        }
        el
    }

    fn render_custom(&mut self, name: &str, key: &str, p: &Paint) -> Option<Element> {
        let cfg = self.config.modules.get(name).cloned()?;
        let state = self
            .custom
            .get(name)
            .cloned()
            .unwrap_or_else(|| CustomState {
                text: cfg.label.clone().unwrap_or_else(|| name.to_owned()),
                icon: cfg.icon.clone(),
                tone: ModuleTone::Normal,
                hidden: false,
            });
        if state.hidden {
            return None;
        }
        let mode = self.display(&cfg, None);
        let glyph = state
            .icon
            .as_deref()
            .or(cfg.icon.as_deref())
            .and_then(icons::parse_icon)
            .map(ChipIcon::Glyph)
            .unwrap_or(ChipIcon::None);
        let look = if state.tone == ModuleTone::Accent {
            Look::Accent
        } else {
            Look::Plain
        };
        let fg = Self::tone_color(state.tone, &p.colors);
        let el = self.simple(key, mode, glyph, &state.text, fg, look, p);
        let command = if el.clicked() {
            cfg.on_click.as_deref()
        } else if el.right_clicked() {
            cfg.on_right_click.as_deref()
        } else {
            None
        };
        if let Some(cmd) = command {
            system::spawn_shell(cmd);
            self.request_refresh(name);
        }
        Some(el)
    }

    fn render_region(&mut self, names: &[String], cx: &Cx, p: &Paint) -> Element {
        let gap = self.bar.gap as f32;
        let mut container = if p.vertical {
            column().align(Align::Center).gap(gap)
        } else {
            row().align(Align::Center).gap(gap)
        };
        for (idx, name) in names.iter().enumerate() {
            let key = format!("{name}-{idx}");
            self.hover_hit.set(false);
            let el = match name.as_str() {
                "separator" => Some(if p.vertical {
                    div().width(18.0).height(1.0).background(p.colors.line)
                } else {
                    div().width(1.0).height(18.0).background(p.colors.line)
                }),
                "spacer" => Some(g1::ui::spacer()),
                "menu" => Some(self.render_menu(&key, cx, p)),
                "workspaces" => Some(self.render_workspaces(p)),
                "windows" => Some(self.render_windows(cx, p)),
                "layout" => Some(self.render_layout(&key, p)),
                "strata" => Some(self.render_strata(&key, p)),
                "clock" => Some(self.render_clock(&key, cx, p)),
                "tray" => Some(self.render_tray(cx, p)),
                "audio" => Some(self.render_audio(&key, cx, p)),
                "network" => Some(self.render_network(&key, cx, p)),
                "battery" => self.render_battery(&key, p),
                "settings" => Some(self.render_settings(&key, p)),
                "power" => Some(self.render_power(&key, p)),
                custom => self.render_custom(custom, &key, p),
            };
            if self.hover_hit.get() {
                self.hovered_module = Some(name.clone());
            }
            if let Some(el) = el {
                container = container.child(el);
            }
        }
        container
    }

    /// Sends the wheel to the module under the mouse: volume, workspaces or a script's
    /// `on_scroll_up` / `on_scroll_down`.
    fn handle_wheel(&mut self, cx: &Cx) {
        let steps: f32 = cx
            .events()
            .iter()
            .filter_map(|e| match e {
                InputEvent::Scroll { y, .. } => Some(*y),
                _ => None,
            })
            .sum();
        let Some(module) = self.hovered_module.clone() else {
            return;
        };
        if steps.abs() < 0.5 {
            return;
        }
        let up = steps > 0.0;
        let cfg = self.module_cfg(&module);
        let custom = if up {
            cfg.on_scroll_up.as_deref()
        } else {
            cfg.on_scroll_down.as_deref()
        };
        if let Some(cmd) = custom {
            system::spawn_shell(cmd);
            self.request_refresh(&module);
            return;
        }
        match module.as_str() {
            "audio" => {
                let step = cfg.step.unwrap_or(5) as i32;
                let delta = if up { step } else { -step };
                self.audio.percent = (self.audio.percent as i32 + delta).clamp(0, 150) as u32;
                if self.simulate {
                    return;
                }
                let refresh = self.refresh_tx.clone();
                std::thread::spawn(move || {
                    system::step_audio_volume(delta);
                    if let Some(tx) = refresh {
                        let _ = tx.send("audio".into());
                    }
                });
            }
            "workspaces" if !self.simulate => hypr::step_workspace(!up),
            _ => {}
        }
    }
}

impl View for BarView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.workers_started {
            self.start_workers(cx.waker());
        }
        self.drain_updates(cx);
        self.icons.poll();
        self.handle_wheel(cx);
        self.hovered_module = None;

        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        let colors = theme.colors();
        let vertical = self.bar.edge.is_vertical();
        let dock = self.bar.mode == BarMode::Dock;
        // bar.conf is in surface pixels; the layout is in the theme's zoomed units.
        let zoom = cx.zoom();
        let thickness = self.bar.thickness as f32 / zoom;
        let surface_radius = match self.bar.radius {
            Radius::Theme => theme.style.panel_radius.max(theme.style.radius),
            Radius::Pill => thickness * 0.5,
            Radius::Px(px) => px as f32,
        };
        let item_radius = match self.bar.radius {
            Radius::Px(0) => 0.0,
            Radius::Pill => 999.0,
            _ if dock => (theme.style.radius * 1.2).min(14.0),
            _ => theme.style.radius.min(9.0),
        };
        let pad_y = self.bar.padding.1 as f32 / zoom;
        let icon = if dock {
            // Room for the item's padding and the window dots under the icon.
            (thickness - 2.0 * pad_y - 18.0).clamp(16.0, 48.0)
        } else {
            (thickness * 0.44).clamp(14.0, 20.0)
        };
        let paint = Paint {
            hover: colors.text.with_alpha(0.09),
            active: colors.text.with_alpha(0.12),
            colors,
            radius: item_radius,
            icon,
            text: (thickness * 0.37).clamp(12.0, 14.0),
            vertical,
            dock,
            style: self.bar.style,
        };

        let (start_names, center_names, end_names) = (
            self.bar.start.clone(),
            self.bar.center.clone(),
            self.bar.end.clone(),
        );
        let start = self.render_region(&start_names, cx, &paint);
        let center = self.render_region(&center_names, cx, &paint);
        let end = self.render_region(&end_names, cx, &paint);

        let (px, py) = (
            self.bar.padding.0 as f32 / zoom,
            self.bar.padding.1 as f32 / zoom,
        );
        let line = |vertical: bool| {
            if vertical {
                div().width(22.0).height(1.0).background(colors.line)
            } else {
                div().width(1.0).height(icon + 8.0).background(colors.line)
            }
        };
        let content = if dock {
            // The dock is as long as what it holds, with a divider between regions.
            let mut regions = Vec::new();
            for (names, el) in [
                (&start_names, start),
                (&center_names, center),
                (&end_names, end),
            ] {
                if !names.is_empty() {
                    regions.push(el);
                }
            }
            let mut strip = if vertical { column() } else { row() }
                .align(Align::Center)
                .gap(self.bar.gap as f32 + 2.0);
            for (n, el) in regions.into_iter().enumerate() {
                if n > 0 {
                    strip = strip.child(line(vertical));
                }
                strip = strip.child(el);
            }
            strip
        } else if vertical {
            column()
                .full_size()
                .align(Align::Center)
                .child(column().grow(1.0).align(Align::Center).child(start))
                .child(center)
                .child(
                    column()
                        .grow(1.0)
                        .align(Align::Center)
                        .justify(Justify::End)
                        .child(end),
                )
        } else {
            // Start and end take equal room, so the center region sits in the middle.
            row()
                .full_size()
                .align(Align::Center)
                .child(
                    row()
                        .grow(1.0)
                        .shrink(1.0)
                        .align(Align::Center)
                        .child(start),
                )
                .child(center)
                .child(
                    row()
                        .grow(1.0)
                        .shrink(1.0)
                        .align(Align::Center)
                        .justify(Justify::End)
                        .child(end),
                )
        };

        let fill = theme.surface_fill();
        let blur = theme.surface_blur();
        let border_color = if colors.panel_border.a > 0.0 {
            colors.panel_border
        } else {
            colors.border
        };
        let bordered = self.bar.border;
        let surface = |content: Element, full: bool| {
            let panel = if full { div().full_size() } else { div() }
                .padding_xy(px, py)
                .background(fill)
                .backdrop_blur(blur)
                .rounded(surface_radius)
                .border(if bordered { 1.0 } else { 0.0 }, border_color)
                .child(content);
            if bordered { panel_frame(panel) } else { panel }
        };

        ornate(|| {
            if dock {
                let panel = surface(content, false);
                let holder = if vertical { column() } else { row() };
                holder
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(panel)
            } else {
                surface(content, true)
            }
        })
    }
}

fn uses(bar: &BarConfig, name: &str) -> bool {
    bar.start
        .iter()
        .chain(&bar.center)
        .chain(&bar.end)
        .any(|m| m == name)
}

fn clock_format(config: &Config) -> String {
    config
        .modules
        .get("clock")
        .and_then(|m| m.format.clone())
        .unwrap_or_else(|| "%a %-d %b  %H:%M".into())
}

fn poll_loop(
    tx: Sender<Update>,
    wake: Waker,
    refresh_rx: Receiver<String>,
    shared: Shared,
    monitor: Option<String>,
) {
    let mut due: HashMap<String, Instant> = HashMap::new();
    loop {
        let Ok(guard) = shared.lock() else {
            return;
        };
        let (config, bar) = guard.clone();
        drop(guard);
        let now = Instant::now();
        let mut updated = false;
        let is_due = |name: &str| due.get(name).is_none_or(|&at| now >= at);

        let mut next: Vec<(String, Duration)> = Vec::new();
        if uses(&bar, "clock") && is_due("clock") {
            let (text, wait) = system::read_clock(&clock_format(&config));
            if tx.send(Update::Clock(text)).is_err() {
                return;
            }
            next.push(("clock".into(), wait));
            updated = true;
        }
        if uses(&bar, "audio") && is_due("audio") {
            if tx.send(Update::Audio(system::read_audio())).is_err() {
                return;
            }
            next.push(("audio".into(), Duration::from_secs(2)));
            updated = true;
        }
        if uses(&bar, "network") && is_due("network") {
            if tx.send(Update::Network(system::read_network())).is_err() {
                return;
            }
            next.push(("network".into(), Duration::from_secs(5)));
            updated = true;
        }
        if uses(&bar, "battery") && is_due("battery") {
            if tx.send(Update::Battery(system::read_battery())).is_err() {
                return;
            }
            next.push(("battery".into(), Duration::from_secs(20)));
            updated = true;
        }
        if uses(&bar, "strata") && is_due("strata") {
            let state = system::read_strata(config.modules.get("strata"));
            if tx.send(Update::Strata(state)).is_err() {
                return;
            }
            next.push(("strata".into(), Duration::from_secs(5)));
            updated = true;
        }
        let customs = bar
            .start
            .iter()
            .chain(&bar.center)
            .chain(&bar.end)
            .filter(|name| !BUILT_IN.contains(&name.as_str()));
        for name in customs {
            let Some(cfg) = config.modules.get(name) else {
                continue;
            };
            if !is_due(name) {
                continue;
            }
            if let Some(exec) = &cfg.exec {
                let state = system::run_custom_exec(exec, cfg.label.as_deref());
                if tx.send(Update::Custom(name.clone(), state)).is_err() {
                    return;
                }
                updated = true;
            }
            next.push((name.clone(), Duration::from_secs(cfg.interval.unwrap_or(5))));
        }
        for (name, wait) in next {
            due.insert(name, now + wait);
        }
        if updated {
            wake.wake();
        }

        let sleep = due
            .values()
            .map(|at| at.saturating_duration_since(Instant::now()))
            .min()
            .unwrap_or(Duration::from_secs(5))
            .clamp(Duration::from_millis(100), Duration::from_secs(5));
        match refresh_rx.recv_timeout(sleep) {
            Ok(target) => match target.as_str() {
                "" => due.clear(),
                "hypr" => {
                    if let Some(state) = hypr::snapshot(monitor.as_deref()) {
                        let _ = tx.send(Update::Hypr(state));
                        wake.wake();
                    }
                }
                other => {
                    due.remove(other);
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", taken.trim_end())
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(address: &str, class: &str, focused: bool) -> WindowItem {
        WindowItem {
            address: address.into(),
            title: format!("{class} window"),
            class: class.into(),
            workspace_id: 1,
            monitor: "DP-1".into(),
            floating: true,
            focused,
            minimized: false,
        }
    }

    #[test]
    fn pinned_apps_come_first_and_collect_their_windows() {
        let windows = [
            win("0x1", "firefox", false),
            win("0x2", "com.mitchellh.ghostty", true),
            win("0x3", "com.mitchellh.ghostty", false),
        ];
        let groups = group_windows(&["ghostty".into(), "code".into()], &windows);
        let keys: Vec<&str> = groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["ghostty", "code", "firefox"]);
        assert_eq!(groups[0].windows.len(), 2);
        assert!(groups[1].windows.is_empty());
        assert!(!groups[2].pinned);
    }

    #[test]
    fn clicking_a_focused_group_cycles_its_windows() {
        let group = AppGroup {
            key: "ghostty".into(),
            pinned: true,
            windows: vec![win("0x1", "ghostty", false), win("0x2", "ghostty", true)],
        };
        assert_eq!(
            next_in_group(&group, 0).map(|w| w.address.as_str()),
            Some("0x1")
        );
        let unfocused = AppGroup {
            windows: vec![win("0x1", "ghostty", false), win("0x2", "ghostty", false)],
            ..group
        };
        assert_eq!(
            next_in_group(&unfocused, 1).map(|w| w.address.as_str()),
            Some("0x2")
        );
    }

    fn simulated(section: &str) -> BarView {
        let config = tess_bar::SetupPanels::default().to_config();
        let bar = config.bars.get(section).cloned().unwrap_or_default();
        BarView::new(
            section.into(),
            Some("sim-1".into()),
            None,
            config,
            bar,
            true,
        )
    }

    fn click(ui: &mut g1::ui::Ui, at: g1::ui::Point) {
        use g1::ui::MouseButton;
        ui.push_event(InputEvent::MouseMoved(at));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    }

    fn button_rect(
        view: &mut BarView,
        ui: &mut g1::ui::Ui,
        size: g1::ui::Size,
        id: &str,
    ) -> (Rect, f32) {
        struct Probe<'a>(&'a mut BarView, f32);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let el = self.0.render(cx);
                self.1 = cx.zoom();
                el
            }
        }
        let mut probe = Probe(view, 1.0);
        ui.frame(&mut probe, size, 1.0, 0.016);
        (ui.rect_of(id).expect("button"), probe.1)
    }

    #[test]
    fn the_bar_switches_workspaces_and_takes_the_wheel_for_volume() {
        use g1::ui::{Point, Size, Theme, Ui};
        let mut view = simulated("bar");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, 36.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        ui.frame(&mut view, size, 1.0, 0.016);

        let (ws, zoom) = button_rect(&mut view, &mut ui, size, "ws-2");
        click(
            &mut ui,
            Point::new(
                (ws.x + ws.width / 2.0) * zoom,
                (ws.y + ws.height / 2.0) * zoom,
            ),
        );
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.hypr.active_workspace, 2);

        let mut audio = None;
        struct AudioProbe<'a>(&'a mut BarView, &'a mut Option<Rect>);
        impl View for AudioProbe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let el = self.0.render(cx);
                let names = self.0.bar.end.clone();
                let index = names.iter().position(|n| n == "audio").unwrap_or(0);
                *self.1 = cx.rect_of(format!("audio-{index}").as_str());
                el
            }
        }
        ui.frame(&mut AudioProbe(&mut view, &mut audio), size, 1.0, 0.016);
        let audio = audio.expect("the audio module is drawn");
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (audio.x + audio.width / 2.0) * zoom,
            (audio.y + audio.height / 2.0) * zoom,
        )));
        ui.frame(&mut view, size, 1.0, 0.016);
        let before = view.audio.percent;
        ui.push_event(InputEvent::Scroll { x: 0.0, y: 1.0 });
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.audio.percent, before + 5);
    }

    #[test]
    fn the_dock_draws_pinned_and_running_apps() {
        use g1::ui::{Size, Theme, Ui};
        let mut view = simulated("taskbar");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(640.0, 58.0);
        for _ in 0..3 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        assert!(view.bar.mode == BarMode::Dock);
        assert!(!ui.close_requested());
    }

    #[test]
    fn the_dock_minimizes_and_restores_a_single_window() {
        use g1::ui::{Point, Size, Theme, Ui};
        let mut view = simulated("taskbar");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(960.0, 60.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        ui.frame(&mut view, size, 1.0, 0.016);
        let (rect, zoom) = button_rect(&mut view, &mut ui, size, "app-ghostty");
        let at = Point::new(
            (rect.x + rect.width * 0.5) * zoom,
            (rect.y + rect.height * 0.5) * zoom,
        );
        for minimized in [true, false] {
            click(&mut ui, at);
            ui.frame(&mut view, size, 1.0, 0.016);
            assert_eq!(view.hypr.windows[0].minimized, minimized);
            assert_ne!(view.hypr.windows[0].focused, minimized);
        }
    }

    #[test]
    fn truncates_on_characters() {
        assert_eq!(truncate("Ghostty — tessos", 7), "Ghostty…");
        assert_eq!(truncate("short", 7), "short");
    }
}
