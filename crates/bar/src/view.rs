//! The `tess-bar` UI view: renders horizontal or vertical bars and docks with modular built-in
//! and custom script widgets, updated by background worker threads.

use crate::hypr::{self, HyprState, WindowItem};
use crate::ipc;
use crate::popup::{self, Popup};
use crate::presence::{Answer, Held, Place, Presence, Question, Shift, Show, Watch};
use crate::system::{
    self, AudioState, BatteryState, CustomState, ModuleTone, NetworkState, StrataState,
    StrataStatus,
};
use crate::tray::{self, TrayItem};
use g1::ui::{
    Align, Color, Cursor, Cx, Element, ElementId, InputEvent, Justify, Rect, View, Visual, Waker,
    column, div, image, label, row,
};
use g1::uic::{Mode, ThemeColors, UiIcon, ornate, panel_frame, tr, ui_icon_styled};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tess_bar::icons::{self, AppIcon, IconCache};
use tess_bar::{
    BarConfig, BarMode, Config, DisplayMode, Layout, ModuleConfig, ModuleStyle, Radius,
};
use tess_music::{Command, Feed};
use tess_ui::oled::{Oled, PanelMode, Protection};
use tess_ui::{Appearance, Titlebar};

/// The modules the bar draws itself; any other name is a `[module.<name>]` script.
const BUILT_IN: [&str; 15] = [
    "menu",
    "workspaces",
    "windows",
    "clock",
    "tray",
    "media",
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
    Look(Question, Answer),
    ConfigChanged,
}

/// The most pixels of a cover on the bar, enough for a dock on a scaled monitor.
const COVER: u32 = 128;

/// How deep the strip at the edge is that brings a hidden panel back, in logical pixels.
pub(crate) const STRIP: u32 = 1;
/// How often an open menu is looked for while it keeps the panel on the screen.
const MENU: Duration = Duration::from_millis(300);

/// What a bar shows on the screen: itself, or the strip at the edge while it is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Surface {
    Panel,
    Strip,
}

/// The strip in place of the hidden panel `0`.
pub(crate) struct Strip<'a>(pub(crate) &'a mut BarView);

impl View for Strip<'_> {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.0.begin(cx);
        self.0.present(cx);
        div().full_size()
    }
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
    /// The players, while the bar has the `media` module.
    media: Option<Feed>,
    /// How wide that module is without the mouse on it.
    media_width: f32,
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
    /// The window to focus next in each app group, for cycling.
    cycle: HashMap<String, usize>,
    pub(crate) protection: Protection,
    presence: Presence,
    shift: Shift,
    watch: Watch,
    question: Question,
    mouse: bool,
    covered: bool,
    /// How long the dock is, in surface pixels.
    pub(crate) dock_length: Option<f64>,
    surface: Surface,
    /// The mode the open surface was made for.
    opened: PanelMode,
    /// The surface closes to open again as `surface` says.
    reopen: bool,
    /// The bar closes for good.
    ending: bool,
    /// Wakes the open surface, whichever that is.
    waker: Arc<Mutex<Waker>>,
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

/// How many windows of a group have a dot.
const DOTS: usize = 3;

/// The windows of a group that have a dot: the first ones, or those up to the focused one.
fn dotted(windows: &[WindowItem]) -> &[WindowItem] {
    let focused = windows.iter().position(|w| w.focused).unwrap_or(0);
    let start = (focused + 1).saturating_sub(DOTS);
    &windows[start..windows.len().min(start + DOTS)]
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

        let protection = if config_path.is_some() {
            read_protection(monitor.as_deref())
        } else {
            Protection::default()
        };
        let now = Instant::now();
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
            media: None,
            media_width: 0.0,
            icons: IconCache::default(),
            workers_started: false,
            rx,
            tx,
            refresh_tx: None,
            socket_path: None,
            hover_hit: Cell::new(false),
            hovered_module: None,
            cycle: HashMap::new(),
            protection,
            presence: Presence::new(now),
            shift: Shift::new(now),
            watch: Watch::default(),
            question: Question::default(),
            mouse: false,
            covered: false,
            dock_length: None,
            surface: Surface::Panel,
            opened: PanelMode::Always,
            reopen: false,
            ending: false,
            waker: Arc::default(),
        }
    }

    pub(crate) fn mode(&self) -> PanelMode {
        self.protection.panel(&self.section)
    }

    /// The surface to open next, right before it is.
    pub(crate) fn open(&mut self) -> (Surface, PanelMode) {
        self.opened = self.mode();
        self.reopen = false;
        (self.surface, self.opened)
    }

    /// Whether the surface that closed opens again.
    pub(crate) fn reopens(&self) -> bool {
        self.reopen && !self.ending
    }

    fn switch(&mut self, surface: Surface, cx: &mut Cx) {
        self.surface = surface;
        self.reopen = true;
        cx.close();
    }

    /// Starts a frame of either surface: the workers and what they found.
    fn begin(&mut self, cx: &mut Cx) {
        if let Ok(mut waker) = self.waker.lock() {
            *waker = cx.waker();
        }
        if !self.workers_started {
            let waker = self.waker.clone();
            self.start_workers(Waker::new(move || {
                if let Ok(waker) = waker.lock() {
                    waker.wake();
                }
            }));
        }
        self.drain_updates(cx);
        self.follow_media();
        self.icons.poll();
    }

    /// Follows the players as long as the bar shows them.
    fn follow_media(&mut self) {
        if !uses(&self.bar, "media") {
            self.media = None;
            return;
        }
        if self.media.is_none() {
            let waker = self.waker.clone();
            self.media = Some(if self.simulate {
                Feed::sample()
            } else {
                let wake = move || {
                    if let Ok(waker) = waker.lock() {
                        waker.wake();
                    }
                };
                Feed::start(Waker::new(wake), COVER)
            });
        }
        if let Some(feed) = &mut self.media {
            feed.poll(|players| players.first());
        }
    }

    fn place(&self, depth: u32) -> Place {
        let margin = if self.bar.edge.is_vertical() {
            self.bar.margin.0
        } else {
            self.bar.margin.1
        };
        Place {
            edge: self.bar.edge,
            depth: f64::from(depth) + f64::from(margin.max(0)),
            length: self.dock_length.filter(|_| self.bar.mode == BarMode::Dock),
        }
    }

    /// Follows the panel's mode: how it shows now, after changing the surface when that takes
    /// another one.
    fn present(&mut self, cx: &mut Cx) -> Show {
        let now = Instant::now();
        let mode = self.mode();
        let pointer = |e: &InputEvent| {
            matches!(
                e,
                InputEvent::MouseMoved(_) | InputEvent::MouseDown(_) | InputEvent::Scroll { .. }
            )
        };
        self.mouse |= cx.events().iter().any(pointer);
        let menu = mode != PanelMode::Always
            && !self.mouse
            && !self.simulate
            && popup::is_open(&self.section, self.monitor.as_deref());
        let held = Held {
            mouse: self.mouse,
            menu,
            covered: self.covered,
        };
        let (show, again) = self.presence.step(now, mode, &self.protection, held);
        for wait in again.into_iter().chain(menu.then_some(MENU)) {
            cx.request_redraw_after(wait);
        }

        let watched = mode != PanelMode::Always || self.protection.shift;
        let around = match self.surface {
            Surface::Panel => self.place(self.bar.thickness),
            // The strip itself lies on the edge, whatever the panel's margin is.
            Surface::Strip => Place {
                depth: f64::from(STRIP),
                ..self.place(0)
            },
        };
        let floating_titles = self.look.titlebar != Titlebar::Off;
        self.question = Question {
            mouse: (self.mouse && watched).then_some(around),
            windows: (mode == PanelMode::Overlap).then(|| self.place(self.bar.thickness)),
            title: if floating_titles {
                f64::from(self.look.theme().style.height)
            } else {
                0.0
            },
        };
        if !self.simulate {
            self.watch.ask(&self.question);
        }

        let surface = if show == Show::Hidden {
            Surface::Strip
        } else {
            Surface::Panel
        };
        if surface != self.surface {
            self.switch(surface, cx);
        } else if surface == Surface::Panel && mode.hides() != self.opened.hides() {
            // Whether windows stay out of its place is fixed when the surface opens.
            self.switch(surface, cx);
        }
        show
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
                    hypr::set_float_gaps();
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

        // The mouse and the windows around the panel.
        if let Some(monitor) = self.monitor.clone() {
            let tx = self.tx.clone();
            let wake = waker.clone();
            self.watch.start(monitor, move |question, answer| {
                let sent = tx.send(Update::Look(question, answer)).is_ok();
                wake.wake();
                sent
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
                Update::Look(question, answer) => {
                    // An answer to an earlier question says nothing about this one.
                    if question == self.question {
                        self.mouse &= question.mouse.is_none() || answer.mouse;
                        self.covered = answer.covered;
                    }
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
        if !self.simulate {
            self.request_refresh("hypr");
        }
        let Some(path) = &self.config_path else {
            return;
        };
        self.protection = read_protection(self.monitor.as_deref());
        if !self.simulate {
            std::thread::spawn(hypr::set_float_gaps);
        }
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
            self.ending = true;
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
        let press = if look == Look::Accent {
            c.accent.lerp(c.on_accent, 0.24)
        } else if bg.a > 0.0 {
            bg.lerp(c.text, 0.16)
        } else {
            p.active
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
            .cursor(Cursor::Pointer)
            .padding_xy(px, py)
            .rounded(p.radius)
            .background(bg)
            .border(if border.a > 0.0 { 1.0 } else { 0.0 }, border)
            .hover_background(hover)
            .active(Visual::background(press))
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

    fn pressed_now(cx: &Cx, id: &str) -> bool {
        cx.just_pressed() == ElementId::new(id)
    }

    fn open_popup(&self, kind: Popup, cx: &Cx, id: &str) {
        if self.simulate {
            return;
        }
        let rect = cx.rect_of(id).unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        let _ = popup::open(kind, self.monitor.as_deref(), &self.bar, rect);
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
        if Self::pressed_now(cx, key) {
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

    fn render_workspaces(&mut self, cx: &Cx, p: &Paint) -> Element {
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
            if Self::pressed_now(cx, &id) {
                for w in &mut self.hypr.workspaces {
                    w.active = w.id == ws.id;
                }
                self.hypr.active_workspace = ws.id;
                if !self.simulate {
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
            .is_none_or(|v| matches!(v.as_str(), "true" | "yes" | "1"));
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
            // Dots under the icon, wide and accented when focused.
            let mut dots = row().gap(3.0).height(4.0).justify(Justify::Center);
            for win in dotted(&group.windows) {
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
                    system::spawn_app(&self.icons.launch_command(&group.key));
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

    fn render_layout(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("layout");
        let mode = self.display(&cfg, None);
        let layout = self.hypr.layout;
        let glyph = match layout {
            Layout::Floating => UiIcon::AppWindow,
            Layout::Tiled => UiIcon::Grid,
            Layout::Scrolling => UiIcon::Columns3,
        };
        let label_text = match layout {
            Layout::Floating => tr!("Floating"),
            Layout::Tiled => tr!("Tiling"),
            Layout::Scrolling => tr!("Scrolling"),
        };
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            &label_text,
            p.colors.text,
            Look::Plain,
            p,
        );
        if Self::pressed_now(cx, key) {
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

    fn render_strata(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("strata");
        let mode = self.display(&cfg, None);
        let c = &p.colors;
        let fg = match self.strata.status {
            StrataStatus::Running => c.accent,
            StrataStatus::Starting => c.warning,
            StrataStatus::Error => c.danger,
            StrataStatus::Off => c.muted,
        };
        let text = cfg
            .label
            .clone()
            .unwrap_or_else(|| match self.strata.detail.as_str() {
                "" => tr!("AI"),
                "On" => tr!("AI on"),
                "Off" => tr!("AI off"),
                "Error" => tr!("AI error"),
                "Downloading" => tr!("AI downloading"),
                "Starting" => tr!("AI starting"),
                "Paused" => tr!("AI paused"),
                other => tr!("AI {detail}", detail = other.to_lowercase()),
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
        if Self::pressed_now(cx, key) && !self.simulate {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None if self.strata.status == StrataStatus::Running => {
                    system::spawn_shell("tess-shell toggle tess")
                }
                None => self.open_popup(Popup::Ai, cx, key),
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
            (ChipIcon::None, short_clock(text))
        } else {
            (ChipIcon::None, text)
        };
        let content = Self::content(icon, Some(text), p.colors.text, p);
        let el = self.item(key, content, Look::Plain, true, p);
        if Self::pressed_now(cx, key) {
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

    /// What plays: its cover and title, with the controls in place of the artist under the mouse.
    /// It is gone while no player is open.
    fn render_media(&mut self, key: &str, cx: &Cx, p: &Paint) -> Option<Element> {
        let cfg = self.module_cfg("media");
        let feed = self.media.as_ref()?;
        let player = feed.current()?.clone();
        let compact = p.vertical
            || p.dock
            || self.display(&cfg, Some(DisplayMode::Both)) == DisplayMode::Icon;
        let ids = ["previous", "play", "next"].map(|name| format!("{key}-{name}"));
        let hovered = cx.is_hovered(key) || ids.iter().any(|id| cx.is_hovered(id.as_str()));
        let size = if p.dock { p.icon } else { p.icon * 1.25 };
        let cover = tess_music::ui::cover(feed.picture(), size, size, size * 0.22, &p.colors);
        let mut inner = row().align(Align::Center).gap(8.0).child(cover);
        if !compact {
            let text = |text: &str, most: usize, color: Color| {
                label(truncate(text, most))
                    .text_size(p.text)
                    .text_color(color)
                    .nowrap()
            };
            let title = text(
                &player.track.title,
                cfg.max_chars.unwrap_or(28),
                p.colors.text,
            );
            inner = inner.child(title.medium());
            if hovered {
                let play = if player.playing() {
                    UiIcon::Pause
                } else {
                    UiIcon::Play
                };
                let mut buttons = row().align(Align::Center).gap(2.0);
                for (id, icon, command, there) in [
                    (
                        &ids[0],
                        UiIcon::SkipBack,
                        Command::Previous,
                        player.can_previous,
                    ),
                    (&ids[1], play, Command::PlayPause, true),
                    (&ids[2], UiIcon::SkipForward, Command::Next, player.can_next),
                ] {
                    if !there {
                        continue;
                    }
                    let button =
                        tess_music::ui::control(id, icon, 24.0, p.colors.text, false, &p.colors);
                    if button.clicked() {
                        feed.send(&player, command);
                    }
                    buttons = buttons.child(button);
                }
                inner = inner.child(g1::ui::spacer()).child(buttons);
            } else if !player.track.byline().is_empty() {
                inner = inner.child(text(player.track.byline(), 20, p.colors.muted));
            }
        }
        let quiet = if player.playing() { 1.0 } else { 0.6 };
        let mut el = self
            .item(key, inner.opacity(quiet), Look::Plain, false, p)
            .shrink(0.0);
        if !compact {
            // The module keeps its width under the mouse, so what is beside it stays in place.
            if hovered {
                el = el.min_width(self.media_width);
            } else if let Some(rect) = cx.rect_of(key) {
                self.media_width = rect.width;
            }
        }
        if hovered {
            self.hover_hit.set(true);
        }
        if Self::pressed_now(cx, key) {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Media, cx, key),
            }
        } else if el.right_clicked() {
            match cfg.on_right_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None if self.simulate => {}
                None => drop(std::thread::spawn(move || hypr::show_player(&player))),
            }
        }
        Some(el)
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
            tr!("No audio")
        } else if a.muted {
            tr!("Muted")
        } else {
            format!("{}%", a.percent)
        };
        let fg = if a.muted || !a.available {
            p.colors.muted
        } else {
            p.colors.text
        };
        let el = self.simple(key, mode, ChipIcon::Glyph(glyph), &text, fg, Look::Plain, p);
        if Self::pressed_now(cx, key) {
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
            tr!("Offline")
        };
        let fg = if n.online {
            p.colors.text
        } else {
            p.colors.muted
        };
        let el = self.simple(key, mode, ChipIcon::Glyph(glyph), &text, fg, Look::Plain, p);
        if Self::pressed_now(cx, key) {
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

    fn render_battery(&mut self, key: &str, cx: &Cx, p: &Paint) -> Option<Element> {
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
            tr!("AC")
        };
        let el = self.simple(key, mode, ChipIcon::Glyph(glyph), &text, fg, Look::Plain, p);
        if Self::pressed_now(cx, key) {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Power, cx, key),
            }
        }
        Some(el)
    }

    fn render_power(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("power");
        let mode = self.display(&cfg, None);
        let glyph = cfg
            .icon
            .as_deref()
            .and_then(icons::parse_icon)
            .unwrap_or(UiIcon::Power);
        let text = cfg.label.clone().unwrap_or_else(|| tr!("Power"));
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            &text,
            p.colors.text,
            Look::Plain,
            p,
        );
        if Self::pressed_now(cx, key) && !self.simulate {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Power, cx, key),
            }
        }
        el
    }

    /// The cog that opens quick settings, and the settings app with the right button.
    fn render_settings(&mut self, key: &str, cx: &Cx, p: &Paint) -> Element {
        let cfg = self.module_cfg("settings");
        let mode = self.display(&cfg, None);
        let glyph = cfg
            .icon
            .as_deref()
            .and_then(icons::parse_icon)
            .unwrap_or(UiIcon::Settings);
        let text = cfg.label.clone().unwrap_or_else(|| tr!("Settings"));
        let el = self.simple(
            key,
            mode,
            ChipIcon::Glyph(glyph),
            &text,
            p.colors.text,
            Look::Plain,
            p,
        );
        if Self::pressed_now(cx, key) && !self.simulate {
            match cfg.on_click.as_deref() {
                Some(cmd) => system::spawn_shell(cmd),
                None => self.open_popup(Popup::Quick, cx, key),
            }
        } else if el.right_clicked() && !self.simulate {
            system::spawn_shell(cfg.on_right_click.as_deref().unwrap_or("tess-settings"));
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
                "workspaces" => Some(self.render_workspaces(cx, p)),
                "windows" => Some(self.render_windows(cx, p)),
                "layout" => Some(self.render_layout(&key, cx, p)),
                "strata" => Some(self.render_strata(&key, cx, p)),
                "clock" => Some(self.render_clock(&key, cx, p)),
                "tray" => Some(self.render_tray(cx, p)),
                "media" => self.render_media(&key, cx, p),
                "audio" => Some(self.render_audio(&key, cx, p)),
                "network" => Some(self.render_network(&key, cx, p)),
                "battery" => self.render_battery(&key, cx, p),
                "settings" => Some(self.render_settings(&key, cx, p)),
                "power" => Some(self.render_power(&key, cx, p)),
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
            "media" => {
                let step = cfg.step.unwrap_or(5) as i32;
                let player = self.media.as_ref().filter(|feed| feed.live());
                if let Some(player) = player.and_then(Feed::current).cloned() {
                    std::thread::spawn(move || {
                        tess_music::volume::step(&player, if up { step } else { -step });
                    });
                }
            }
            "workspaces" if !self.simulate => hypr::step_workspace(!up),
            _ => {}
        }
    }
}

impl View for BarView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.begin(cx);
        let show = self.present(cx);
        self.handle_wheel(cx);
        self.hovered_module = None;

        let dark_panel = self.protection.dark_panels;
        let theme = if dark_panel {
            Appearance {
                mode: Mode::Dark,
                ..self.look
            }
            .theme()
        } else {
            self.look.theme()
        };
        tess_ui::use_theme(cx, theme);
        let mut colors = theme.colors();
        if self.protection.soft_text {
            // In a light theme the text is the dark part already.
            if dark_panel || self.look.mode == Mode::Dark {
                colors.text = colors
                    .text
                    .lerp(Color::BLACK.with_alpha(colors.text.a), 0.3);
            }
            colors.accent = colors.accent.lerp(Color::BLACK, 0.3);
        }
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
        let shifted = if self.protection.shift {
            let used = self.mouse || self.question.mouse.is_some();
            let (offset, again) = self.shift.offset(Instant::now(), used, vertical, (px, py));
            if let Some(wait) = again {
                cx.request_redraw_after(wait);
            }
            offset
        } else {
            (0.0, 0.0)
        };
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

        let (fill, blur) = if dark_panel {
            (Color::BLACK, 0.0)
        } else {
            (self.look.surface_fill(), theme.surface_blur())
        };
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
                .child(content.offset(shifted.0, shifted.1));
            if bordered { panel_frame(panel) } else { panel }
        };
        let target = if show == Show::Dimmed {
            1.0 - f32::from(self.protection.dim_level) / 100.0
        } else {
            0.0
        };
        let dark = cx.animate("dim", target);
        // Black over the panel, as a see-through one would show a bright wallpaper instead.
        let dimmed = |panel: Element| {
            if dark < 0.005 {
                return panel;
            }
            let shade = div()
                .absolute(0.0, 0.0)
                .full_size()
                .rounded(surface_radius)
                .background(Color::BLACK.with_alpha(dark));
            panel.child(shade)
        };
        if dock && let Some(rect) = cx.rect_of("dock-panel") {
            let length = if vertical { rect.height } else { rect.width };
            self.dock_length = Some(f64::from((length * zoom).round()));
        }

        ornate(|| {
            if dock {
                let panel = dimmed(div().id("dock-panel").child(surface(content, false)));
                let holder = if vertical { column() } else { row() };
                holder
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(panel)
            } else {
                dimmed(div().full_size().child(surface(content, true)))
            }
        })
    }
}

/// The protection of this monitor. Without a monitor of its own a panel has none.
fn read_protection(monitor: Option<&str>) -> Protection {
    std::env::var_os("HOME")
        .zip(monitor)
        .map(|(home, monitor)| Oled::load(&PathBuf::from(home)).of(monitor))
        .unwrap_or_default()
}

fn uses(bar: &BarConfig, name: &str) -> bool {
    bar.start
        .iter()
        .chain(&bar.center)
        .chain(&bar.end)
        .any(|m| m == name)
}

/// What a vertical bar has room for: the time, without AM or PM.
fn short_clock(text: &str) -> &str {
    text.rsplit(' ')
        .find(|word| word.contains(|c: char| c.is_ascii_digit()))
        .unwrap_or(text)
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

    #[test]
    fn the_focused_window_always_has_a_dot() {
        let dots = |focused: usize| -> Vec<String> {
            let windows: Vec<WindowItem> = (0..5)
                .map(|i| win(&i.to_string(), "steam", i == focused))
                .collect();
            dotted(&windows).iter().map(|w| w.address.clone()).collect()
        };
        assert_eq!(dots(1), ["0", "1", "2"]);
        assert_eq!(dots(4), ["2", "3", "4"]);
        assert_eq!(dots(9), ["0", "1", "2"]);
        assert!(dotted(&[]).is_empty());
        assert_eq!(dotted(&[win("0", "steam", true)]).len(), 1);
    }

    #[test]
    fn windows_of_one_app_share_a_button_in_the_bar() {
        use g1::ui::{Size, Theme, Ui};
        let mut view = simulated("bar");
        view.bar.start = vec!["windows".into()];
        view.hypr.windows = vec![win("0x1", "steam", true), win("0x2", "steam", false)];
        for w in &mut view.hypr.windows {
            w.monitor = "sim-1".into();
        }
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, 44.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        ui.frame(&mut view, size, 1.0, 0.016);
        let (rect, zoom) = button_rect(&mut view, &mut ui, size, "app-steam");
        let at = g1::ui::Point::new(
            (rect.x + rect.width / 2.0) * zoom,
            (rect.y + rect.height / 2.0) * zoom,
        );
        for second in [true, false] {
            click(&mut ui, at);
            ui.frame(&mut view, size, 1.0, 0.016);
            assert_eq!(view.hypr.windows[1].focused, second);
        }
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
    fn what_plays_has_its_controls_under_the_mouse() {
        use g1::ui::{Point, Size, Theme, Ui};
        let mut view = simulated("bar");
        view.bar.end.insert(0, "media".into());
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, 36.0);
        for _ in 0..2 {
            ui.frame(&mut view, size, 1.0, 0.0);
        }
        let (before, zoom) = button_rect(&mut view, &mut ui, size, "media-0");
        assert!(ui.rect_of("media-0-next").is_none());
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (before.x + 12.0) * zoom,
            (before.y + before.height / 2.0) * zoom,
        )));
        for _ in 0..3 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        let (next, _) = button_rect(&mut view, &mut ui, size, "media-0-next");
        assert_eq!(view.hovered_module.as_deref(), Some("media"));
        // The controls stay while the mouse is on them.
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (next.x + next.width / 2.0) * zoom,
            (next.y + next.height / 2.0) * zoom,
        )));
        for _ in 0..3 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        button_rect(&mut view, &mut ui, size, "media-0-next");
        let (after, _) = button_rect(&mut view, &mut ui, size, "media-0");
        assert!((after.x + after.width - before.x - before.width).abs() < 1.0);
        view.media.as_mut().expect("a feed").players.clear();
        for _ in 0..2 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        assert!(ui.rect_of("media-0").is_none());
        view.bar.end.remove(0);
        ui.frame(&mut view, size, 1.0, 0.016);
        assert!(view.media.is_none());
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
    fn a_panel_that_hides_makes_way_for_the_strip_and_comes_back() {
        use g1::ui::{Point, Size, Theme, Ui};
        let mut view = simulated("bar");
        view.protection = Protection {
            bar: PanelMode::AutoHide,
            hide_delay: 0,
            reveal_delay: 0,
            ..Protection::default()
        };
        assert_eq!(view.open(), (Surface::Panel, PanelMode::AutoHide));
        let mut ui = Ui::new(Theme::default());
        ui.frame(&mut view, Size::new(1280.0, 36.0), 1.0, 0.0);
        assert!(ui.close_requested() && view.reopens());

        assert_eq!(view.open(), (Surface::Strip, PanelMode::AutoHide));
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, STRIP as f32);
        ui.frame(&mut Strip(&mut view), size, 1.0, 0.0);
        assert!(!ui.close_requested());
        ui.push_event(InputEvent::MouseMoved(Point::new(400.0, 0.0)));
        ui.frame(&mut Strip(&mut view), size, 1.0, 0.016);
        assert!(ui.close_requested() && view.reopens());
        assert_eq!(view.open().0, Surface::Panel);

        // Windows get the place back when the panel stays.
        view.protection.bar = PanelMode::Dim;
        let mut ui = Ui::new(Theme::default());
        ui.frame(&mut view, Size::new(1280.0, 36.0), 1.0, 0.0);
        assert!(ui.close_requested() && view.reopens());
    }

    #[test]
    fn a_dimmed_and_shifted_bar_takes_clicks_where_its_buttons_are() {
        use g1::ui::{Point, Size, Theme, Ui};
        let mut view = simulated("bar");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, 36.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        let (before, zoom) = button_rect(&mut view, &mut ui, size, "ws-2");
        view.protection = Protection {
            bar: PanelMode::Dim,
            hide_delay: 0,
            shift: true,
            ..Protection::default()
        };
        let past = Instant::now().checked_sub(Duration::from_secs(600));
        view.shift = Shift::new(past.expect("a clock past ten minutes"));
        for _ in 0..90 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        let (after, _) = button_rect(&mut view, &mut ui, size, "ws-2");
        assert_eq!((after.x - before.x, after.y - before.y), (2.0, 0.0));
        assert_eq!(view.presence.show, Show::Dimmed);
        click(
            &mut ui,
            Point::new(
                (after.x + after.width / 2.0) * zoom,
                (after.y + after.height / 2.0) * zoom,
            ),
        );
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.presence.show, Show::Bright);
        assert_eq!(view.hypr.active_workspace, 2);
        assert!(!ui.close_requested());
    }

    #[test]
    fn bar_buttons_respond_on_mouse_down() {
        use g1::ui::{MouseButton, Point, Size, Theme, Ui};
        let mut view = simulated("bar");
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(1280.0, 36.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        ui.frame(&mut view, size, 1.0, 0.016);

        let (ws, zoom) = button_rect(&mut view, &mut ui, size, "ws-2");
        let at = Point::new(
            (ws.x + ws.width / 2.0) * zoom,
            (ws.y + ws.height / 2.0) * zoom,
        );
        ui.push_event(InputEvent::MouseMoved(at));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.hypr.active_workspace, 2);
    }

    #[test]
    fn a_vertical_bar_shows_the_time_of_either_clock() {
        assert_eq!(short_clock("Mon 21 Dec  14:05"), "14:05");
        assert_eq!(short_clock("Mon 21 Dec  2:05 PM"), "2:05");
        assert_eq!(short_clock("--:--"), "--:--");
    }

    #[test]
    fn truncates_on_characters() {
        assert_eq!(truncate("Ghostty — tessos", 7), "Ghostty…");
        assert_eq!(truncate("short", 7), "short");
    }
}
