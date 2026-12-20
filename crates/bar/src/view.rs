//! The `tess-bar` UI view: renders horizontal or vertical bars and docks with modular built-in
//! and custom script widgets, updated asynchronously by background worker threads.

use crate::hypr::{self, HyprState, LayoutMode};
use crate::icons::{self, AppIcon, IconCache};
use crate::ipc;
use crate::system::{
    self, AudioState, BatteryState, CustomState, ModuleTone, NetworkState, StrataState,
    StrataStatus,
};
use crate::tray::{self, TrayItem};
use g1::ui::{
    Align, Color, Cx, Element, Justify, View, Waker, column, div, image, label, row, spacer,
};
use g1::uic::{LucideIcon, ThemeColors, apply_theme, icon_styled, ornate, panel_frame};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use tess_bar::{BarConfig, BarMode, Config, DisplayMode, ModuleConfig, Radius};
use tess_ui::Appearance;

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

pub(crate) struct BarView {
    section: String,
    monitor: Option<String>,
    simulate: bool,
    config_path: Option<PathBuf>,
    config_text: String,
    config: Config,
    bar: BarConfig,
    look: Appearance,
    hypr: HyprState,
    floating_override: Option<bool>,
    clock: String,
    audio: AudioState,
    network: NetworkState,
    battery: BatteryState,
    strata: StrataState,
    tray: Vec<TrayItem>,
    custom: BTreeMap<String, CustomState>,
    power_open: bool,
    icons: IconCache,
    workers_started: bool,
    rx: Receiver<Update>,
    tx: Sender<Update>,
    refresh_tx: Option<Sender<String>>,
    socket_path: Option<PathBuf>,
}

impl Drop for BarView {
    fn drop(&mut self) {
        if let Some(path) = &self.socket_path {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct ChipStyle {
    fg: Color,
    bg: Color,
    border: Color,
    radius: f32,
    icon_size: f32,
    vertical: bool,
}

enum ChipIcon {
    None,
    Glyph(LucideIcon),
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

        let (hypr, audio, network, battery, strata, clock) = if simulate {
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
                system::read_clock("%a %-d %b  %H:%M"),
            )
        } else {
            (
                HyprState::default(),
                AudioState::default(),
                NetworkState::default(),
                BatteryState::default(),
                StrataState::default(),
                system::read_clock(
                    config
                        .modules
                        .get("clock")
                        .and_then(|m| m.format.as_deref())
                        .unwrap_or("%a %-d %b  %H:%M"),
                ),
            )
        };

        BarView {
            section,
            monitor,
            simulate,
            config_path,
            config_text,
            config,
            bar,
            look: Appearance::load(),
            hypr,
            floating_override: None,
            clock,
            audio,
            network,
            battery,
            strata,
            tray: Vec::new(),
            custom: BTreeMap::new(),
            power_open: false,
            icons: IconCache::default(),
            workers_started: false,
            rx,
            tx,
            refresh_tx: None,
            socket_path: None,
        }
    }

    fn start_workers(&mut self, waker: Waker) {
        if self.workers_started || self.simulate {
            self.workers_started = true;
            return;
        }
        self.workers_started = true;

        let (refresh_tx, refresh_rx) = mpsc::channel::<String>();
        self.refresh_tx = Some(refresh_tx.clone());

        // IPC listener for `tess-bar refresh [module]`.
        {
            let wake_ipc = waker.clone();
            self.socket_path = ipc::listen(
                &self.section,
                self.monitor.as_deref(),
                refresh_tx.clone(),
                move || wake_ipc.wake(),
            );
        }

        // File watcher for ~/.config/tessos (bar.conf & theme.conf).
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

        // Hyprland event stream thread.
        {
            let tx = self.tx.clone();
            let wake = waker.clone();
            let mon = self.monitor.clone();
            std::thread::spawn(move || {
                if let Some(state) = hypr::snapshot(mon.as_deref(), None) {
                    let _ = tx.send(Update::Hypr(state));
                    wake.wake();
                }
                hypr::watch_events(|| {
                    if let Some(state) = hypr::snapshot(mon.as_deref(), None) {
                        let _ = tx.send(Update::Hypr(state));
                        wake.wake();
                    }
                });
            });
        }

        // System tray D-Bus thread (only if `tray` is used in this bar).
        if self.uses_module("tray") {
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

        // Periodic + on-demand status & custom script worker thread.
        {
            let tx = self.tx.clone();
            let wake = waker;
            let mon = self.monitor.clone();
            let config = self.config.clone();
            let bar = self.bar.clone();
            std::thread::spawn(move || {
                poll_loop(tx, wake, refresh_rx, mon, config, bar);
            });
        }
    }

    fn uses_module(&self, name: &str) -> bool {
        self.bar.start.iter().any(|m| m == name)
            || self.bar.center.iter().any(|m| m == name)
            || self.bar.end.iter().any(|m| m == name)
    }

    fn request_refresh(&self, target: &str) {
        if let Some(tx) = &self.refresh_tx {
            let _ = tx.send(target.to_owned());
        }
    }

    fn drain_updates(&mut self) {
        while let Ok(update) = self.rx.try_recv() {
            match update {
                Update::Hypr(mut state) => {
                    if let Some(floating) = self.floating_override
                        && state.layout != LayoutMode::Scrolling
                    {
                        state.layout = if floating {
                            LayoutMode::Floating
                        } else {
                            LayoutMode::Tiled
                        };
                    }
                    self.hypr = state;
                }
                Update::Clock(text) => self.clock = text,
                Update::Audio(audio) => self.audio = audio,
                Update::Network(net) => self.network = net,
                Update::Battery(bat) => self.battery = bat,
                Update::Strata(strata) => self.strata = strata,
                Update::Tray(items) => self.tray = items,
                Update::Custom(name, state) => {
                    self.custom.insert(name, state);
                }
                Update::ConfigChanged => self.reload_config(),
            }
        }
    }

    fn reload_config(&mut self) {
        self.look = Appearance::load();
        if let Some(path) = &self.config_path
            && let Ok(text) = std::fs::read_to_string(path)
            && text != self.config_text
        {
            let (parsed, _) = tess_bar::parse(&text);
            if let Some(bar) = parsed.bars.get(&self.section).cloned() {
                self.bar = bar;
            }
            self.config = parsed;
            self.config_text = text;
            self.request_refresh("");
        }
    }

    fn module_cfg(&self, name: &str) -> Option<&ModuleConfig> {
        self.config.modules.get(name)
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

    fn effective_display(&self, cfg: Option<&ModuleConfig>) -> DisplayMode {
        cfg.and_then(|c| c.display).unwrap_or(self.bar.display)
    }

    fn chip(id: &str, icon: ChipIcon, text: Option<&str>, style: ChipStyle) -> Element {
        let icon_only = text.is_none_or(str::is_empty);
        let mut inner = if style.vertical {
            column()
                .align(Align::Center)
                .justify(Justify::Center)
                .gap(2.0)
        } else {
            row().align(Align::Center).justify(Justify::Center).gap(5.0)
        };
        match icon {
            ChipIcon::None => {}
            ChipIcon::Glyph(g) => {
                inner = inner.child(icon_styled(g, style.icon_size, style.fg, 1.8));
            }
            ChipIcon::Image(img) => {
                inner = inner.child(
                    image(&img)
                        .size(style.icon_size, style.icon_size)
                        .rounded(4.0),
                );
            }
        }
        if let Some(t) = text
            && !t.is_empty()
        {
            inner = inner.child(label(t.to_owned()).text_size(12.5).text_color(style.fg));
        }
        let (px, py) = if icon_only {
            (if style.icon_size >= 18.0 { 7.0 } else { 6.0 }, 5.0)
        } else if style.vertical {
            (4.0, 3.0)
        } else {
            (8.0, 3.0)
        };
        div()
            .id(id)
            .interactive()
            .padding_xy(px, py)
            .rounded(style.radius)
            .background(style.bg)
            .border(if style.border.a > 0.0 { 1.0 } else { 0.0 }, style.border)
            .child(inner)
    }

    fn apply_display(
        mode: DisplayMode,
        icon: ChipIcon,
        text: Option<&str>,
        vertical: bool,
    ) -> (ChipIcon, Option<&str>) {
        if vertical {
            return match icon {
                ChipIcon::None => (ChipIcon::None, text),
                other => (other, None),
            };
        }
        match mode {
            DisplayMode::Icon => match icon {
                ChipIcon::None => (ChipIcon::None, text),
                other => (other, None),
            },
            DisplayMode::Both => (icon, text),
            DisplayMode::Text => (ChipIcon::None, text),
        }
    }

    fn render_region(
        &mut self,
        names: &[String],
        colors: &ThemeColors,
        pill_radius: f32,
        vertical: bool,
    ) -> Element {
        let gap = self.bar.gap as f32;
        let is_dock = self.bar.mode == BarMode::Dock;
        let icon_size = if is_dock { 19.0 } else { 15.0 };
        let mut container = if vertical {
            column().align(Align::Center).gap(gap)
        } else {
            row().align(Align::Center).gap(gap)
        };
        for (idx, name) in names.iter().enumerate() {
            let key = format!("{name}-{idx}");
            match name.as_str() {
                "separator" => {
                    let sep = if vertical {
                        div().width(16.0).height(1.0).background(colors.line)
                    } else {
                        div().width(1.0).height(16.0).background(colors.line)
                    };
                    container = container.child(sep);
                }
                "spacer" => {
                    container = container.child(spacer());
                }
                "menu" => {
                    let cfg = self.module_cfg("menu").cloned().unwrap_or_default();
                    let mode = self.effective_display(Some(&cfg));
                    let glyph = cfg
                        .icon
                        .as_deref()
                        .and_then(icons::parse_icon)
                        .unwrap_or(LucideIcon::LayoutGrid);
                    let text = cfg.label.as_deref().unwrap_or("Tess");
                    let (icon, label_opt) =
                        Self::apply_display(mode, ChipIcon::Glyph(glyph), Some(text), vertical);
                    let el = Self::chip(
                        &key,
                        icon,
                        label_opt,
                        ChipStyle {
                            fg: colors.on_accent,
                            bg: colors.accent,
                            border: Color::TRANSPARENT,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked() {
                        let cmd = cfg
                            .on_click
                            .as_deref()
                            .unwrap_or("tess-shell toggle search");
                        system::spawn_shell(cmd);
                    } else if el.right_clicked()
                        && let Some(cmd) = cfg.on_right_click.as_deref()
                    {
                        system::spawn_shell(cmd);
                    }
                    container = container.child(el);
                }
                "workspaces" => {
                    let cfg = self.module_cfg("workspaces").cloned().unwrap_or_default();
                    let scope = cfg.scope.as_deref().unwrap_or("monitor");
                    let show_empty = cfg.show_empty.unwrap_or(false);
                    let mut group = if vertical {
                        column().align(Align::Center).gap(4.0)
                    } else {
                        row().align(Align::Center).gap(4.0)
                    };
                    let workspaces: Vec<_> = self
                        .hypr
                        .workspaces
                        .iter()
                        .filter(|w| {
                            (scope != "monitor"
                                || self.monitor.as_deref().is_none_or(|m| w.monitor == m))
                                && (show_empty || w.windows > 0 || w.active)
                        })
                        .cloned()
                        .collect();
                    for ws in workspaces {
                        let ws_id = format!("ws-{}", ws.id);
                        let (fg, bg, border) = if ws.active {
                            (colors.on_accent, colors.accent, Color::TRANSPARENT)
                        } else {
                            (colors.text, colors.field, colors.border)
                        };
                        let el = Self::chip(
                            &ws_id,
                            ChipIcon::None,
                            Some(&ws.name),
                            ChipStyle {
                                fg,
                                bg,
                                border,
                                radius: pill_radius,
                                icon_size,
                                vertical,
                            },
                        );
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
                    container = container.child(group);
                }
                "windows" => {
                    let cfg = self.module_cfg("windows").cloned().unwrap_or_default();
                    let mode = self.effective_display(Some(&cfg));
                    let scope = cfg.scope.as_deref().unwrap_or("monitor");
                    let max_chars = cfg.max_chars.unwrap_or(22);
                    let mut group = if vertical {
                        column().align(Align::Center).gap(4.0)
                    } else {
                        row().align(Align::Center).gap(4.0)
                    };

                    let windows: Vec<_> = self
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

                    // Pinned launchers that are not currently running.
                    for app in &cfg.pinned {
                        let running = windows.iter().any(|w| {
                            w.class
                                .to_ascii_lowercase()
                                .contains(&app.to_ascii_lowercase())
                        });
                        if !running {
                            let pin_id = format!("pin-{app}");
                            let app_icon: ChipIcon = self.icons.get(app).into();
                            let (icon, label_opt) =
                                Self::apply_display(mode, app_icon, Some(app), vertical);
                            let el = Self::chip(
                                &pin_id,
                                icon,
                                label_opt,
                                ChipStyle {
                                    fg: colors.muted,
                                    bg: colors.field,
                                    border: colors.border,
                                    radius: pill_radius,
                                    icon_size,
                                    vertical,
                                },
                            );
                            if el.clicked() && !self.simulate {
                                system::spawn_shell(app);
                            }
                            group = group.child(el);
                        }
                    }

                    for win in windows {
                        let win_id = format!("win-{}", win.address);
                        let raw = if win.title.is_empty() {
                            &win.class
                        } else {
                            &win.title
                        };
                        let title = truncate(raw, max_chars);
                        let app_icon: ChipIcon = self.icons.get(&win.class).into();
                        let (icon, label_opt) =
                            Self::apply_display(mode, app_icon, Some(&title), vertical);
                        let (fg, bg, border) = if win.focused {
                            (colors.on_accent, colors.accent, Color::TRANSPARENT)
                        } else {
                            (colors.text, colors.field, colors.border)
                        };
                        let el = Self::chip(
                            &win_id,
                            icon,
                            label_opt,
                            ChipStyle {
                                fg,
                                bg,
                                border,
                                radius: pill_radius,
                                icon_size,
                                vertical,
                            },
                        );
                        if el.clicked() {
                            if self.simulate {
                                for w in &mut self.hypr.windows {
                                    w.focused = w.address == win.address;
                                }
                            } else {
                                hypr::focus_window(&win.address);
                            }
                        } else if el.right_clicked() && !self.simulate {
                            hypr::close_window(&win.address);
                        }
                        group = group.child(el);
                    }
                    container = container.child(group);
                }
                "layout" => {
                    let cfg = self.module_cfg("layout").cloned();
                    let mode = self.effective_display(cfg.as_ref());
                    let layout_mode = self.hypr.layout;
                    let glyph = match layout_mode {
                        LayoutMode::Floating => LucideIcon::AppWindow,
                        LayoutMode::Tiled => LucideIcon::LayoutGrid,
                        LayoutMode::Scrolling => LucideIcon::Columns3,
                    };
                    let (icon, label_opt) = Self::apply_display(
                        mode,
                        ChipIcon::Glyph(glyph),
                        Some(layout_mode.label()),
                        vertical,
                    );
                    let el = Self::chip(
                        &key,
                        icon,
                        label_opt,
                        ChipStyle {
                            fg: colors.text,
                            bg: colors.field,
                            border: colors.border,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked() {
                        let next = layout_mode.next();
                        self.hypr.layout = next;
                        self.floating_override = match next {
                            LayoutMode::Floating => Some(true),
                            LayoutMode::Tiled => Some(false),
                            LayoutMode::Scrolling => None,
                        };
                        if !self.simulate {
                            hypr::apply_layout(next);
                            self.request_refresh("hypr");
                        }
                    }
                    container = container.child(el);
                }
                "strata" => {
                    let cfg = self.module_cfg("strata").cloned();
                    let mode = self.effective_display(cfg.as_ref());
                    let label_text = cfg
                        .as_ref()
                        .and_then(|c| c.label.as_deref())
                        .unwrap_or("AI");
                    let (fg, bg, border) = match self.strata.status {
                        StrataStatus::Running => {
                            (colors.on_accent, colors.accent, Color::TRANSPARENT)
                        }
                        StrataStatus::Starting => (colors.warning, colors.field, colors.warning),
                        StrataStatus::Error => (colors.danger, colors.field, colors.danger),
                        StrataStatus::Off => (colors.muted, colors.field, colors.border),
                    };
                    let (icon, label_opt) = Self::apply_display(
                        mode,
                        ChipIcon::Glyph(LucideIcon::Sparkles),
                        Some(label_text),
                        vertical,
                    );
                    let el = Self::chip(
                        &key,
                        icon,
                        label_opt,
                        ChipStyle {
                            fg,
                            bg,
                            border,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked() {
                        if self.simulate {
                            self.strata.status = match self.strata.status {
                                StrataStatus::Running => StrataStatus::Off,
                                _ => StrataStatus::Running,
                            };
                        } else {
                            let current = self.strata.status;
                            let cfg_clone = cfg.clone();
                            let refresh = self.refresh_tx.clone();
                            std::thread::spawn(move || {
                                system::toggle_strata(current, cfg_clone.as_ref());
                                std::thread::sleep(Duration::from_millis(500));
                                if let Some(tx) = refresh {
                                    let _ = tx.send("strata".into());
                                }
                            });
                        }
                    }
                    container = container.child(el);
                }
                "clock" => {
                    let cfg = self.module_cfg("clock").cloned();
                    let text = if self.clock.is_empty() {
                        "--:--"
                    } else {
                        &self.clock
                    };
                    let el = Self::chip(
                        &key,
                        if vertical {
                            ChipIcon::Glyph(LucideIcon::Clock)
                        } else {
                            ChipIcon::None
                        },
                        if vertical { None } else { Some(text) },
                        ChipStyle {
                            fg: colors.text,
                            bg: Color::TRANSPARENT,
                            border: Color::TRANSPARENT,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked()
                        && let Some(cmd) = cfg.as_ref().and_then(|c| c.on_click.as_deref())
                    {
                        system::spawn_shell(cmd);
                    }
                    container = container.child(el);
                }
                "tray" => {
                    let cfg = self.module_cfg("tray").cloned();
                    let mode = self.effective_display(cfg.as_ref());
                    if !self.tray.is_empty() {
                        let mut group = if vertical {
                            column().align(Align::Center).gap(4.0)
                        } else {
                            row().align(Align::Center).gap(4.0)
                        };
                        let items = self.tray.clone();
                        for item in items {
                            let item_id = format!("tray-{}", item.id);
                            let short = truncate(&item.title, 12);
                            let app_icon: ChipIcon = self.icons.get(&item.title).into();
                            let (icon, label_opt) =
                                Self::apply_display(mode, app_icon, Some(&short), vertical);
                            let el = Self::chip(
                                &item_id,
                                icon,
                                label_opt,
                                ChipStyle {
                                    fg: colors.text,
                                    bg: colors.field,
                                    border: colors.border,
                                    radius: pill_radius,
                                    icon_size,
                                    vertical,
                                },
                            );
                            if el.clicked() {
                                let svc = item.service.clone();
                                let path = item.path.clone();
                                std::thread::spawn(move || tray::activate(&svc, &path, false));
                            } else if el.right_clicked() {
                                let svc = item.service.clone();
                                let path = item.path.clone();
                                std::thread::spawn(move || tray::activate(&svc, &path, true));
                            }
                            group = group.child(el);
                        }
                        container = container.child(group);
                    }
                }
                "audio" => {
                    let cfg = self.module_cfg("audio").cloned();
                    let mode = self.effective_display(cfg.as_ref());
                    let step = cfg.as_ref().and_then(|c| c.step).unwrap_or(5) as i32;
                    let glyph =
                        if !self.audio.available || self.audio.muted || self.audio.percent == 0 {
                            LucideIcon::VolumeX
                        } else if self.audio.percent < 50 {
                            LucideIcon::Volume1
                        } else {
                            LucideIcon::Volume2
                        };
                    let text = if !self.audio.available {
                        "N/A".to_owned()
                    } else if self.audio.muted {
                        "Mute".to_owned()
                    } else {
                        format!("{}%", self.audio.percent)
                    };
                    let fg = if self.audio.muted || !self.audio.available {
                        colors.muted
                    } else {
                        colors.text
                    };
                    let (icon, label_opt) =
                        Self::apply_display(mode, ChipIcon::Glyph(glyph), Some(&text), vertical);
                    let el = Self::chip(
                        &key,
                        icon,
                        label_opt,
                        ChipStyle {
                            fg,
                            bg: colors.field,
                            border: colors.border,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked() {
                        if self.simulate {
                            self.audio.muted = !self.audio.muted;
                        } else if let Some(cmd) = cfg.as_ref().and_then(|c| c.on_click.as_deref()) {
                            system::spawn_shell(cmd);
                        } else {
                            let refresh = self.refresh_tx.clone();
                            std::thread::spawn(move || {
                                system::toggle_audio_mute();
                                if let Some(tx) = refresh {
                                    let _ = tx.send("audio".into());
                                }
                            });
                        }
                    } else if el.right_clicked() {
                        if let Some(cmd) = cfg.as_ref().and_then(|c| c.on_right_click.as_deref()) {
                            system::spawn_shell(cmd);
                        } else if !self.simulate {
                            let refresh = self.refresh_tx.clone();
                            std::thread::spawn(move || {
                                system::step_audio_volume(step);
                                if let Some(tx) = refresh {
                                    let _ = tx.send("audio".into());
                                }
                            });
                        }
                    }
                    container = container.child(el);
                }
                "network" => {
                    let cfg = self.module_cfg("network").cloned();
                    let mode = cfg
                        .as_ref()
                        .and_then(|c| c.display)
                        .or_else(|| {
                            cfg.as_ref().and_then(|c| c.show_name).map(|show| {
                                if show {
                                    DisplayMode::Both
                                } else {
                                    DisplayMode::Icon
                                }
                            })
                        })
                        .unwrap_or(self.bar.display);
                    let glyph = if !self.network.online {
                        LucideIcon::WifiOff
                    } else if self.network.wifi {
                        LucideIcon::Wifi
                    } else {
                        LucideIcon::EthernetPort
                    };
                    let text = if !self.network.online {
                        "Offline".to_owned()
                    } else {
                        truncate(&self.network.name, 14)
                    };
                    let fg = if self.network.online {
                        colors.text
                    } else {
                        colors.muted
                    };
                    let (icon, label_opt) =
                        Self::apply_display(mode, ChipIcon::Glyph(glyph), Some(&text), vertical);
                    let el = Self::chip(
                        &key,
                        icon,
                        label_opt,
                        ChipStyle {
                            fg,
                            bg: colors.field,
                            border: colors.border,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked()
                        && let Some(cmd) = cfg.as_ref().and_then(|c| c.on_click.as_deref())
                    {
                        system::spawn_shell(cmd);
                    }
                    container = container.child(el);
                }
                "battery" => {
                    let cfg = self.module_cfg("battery").cloned();
                    let mode = self.effective_display(cfg.as_ref());
                    let always = cfg.as_ref().and_then(|c| c.always_show).unwrap_or(false);
                    if self.battery.present || always {
                        let glyph = if self.battery.charging {
                            LucideIcon::BatteryCharging
                        } else if self.battery.percent >= 80 {
                            LucideIcon::BatteryFull
                        } else if self.battery.percent >= 40 {
                            LucideIcon::BatteryMedium
                        } else if self.battery.percent >= 15 {
                            LucideIcon::BatteryLow
                        } else {
                            LucideIcon::BatteryWarning
                        };
                        let fg = if self.battery.charging {
                            colors.success
                        } else if self.battery.percent < 15 {
                            colors.danger
                        } else {
                            colors.text
                        };
                        let text = if self.battery.present {
                            format!("{}%", self.battery.percent)
                        } else {
                            "AC".into()
                        };
                        let (icon, label_opt) = Self::apply_display(
                            mode,
                            ChipIcon::Glyph(glyph),
                            Some(&text),
                            vertical,
                        );
                        let el = Self::chip(
                            &key,
                            icon,
                            label_opt,
                            ChipStyle {
                                fg,
                                bg: colors.field,
                                border: colors.border,
                                radius: pill_radius,
                                icon_size,
                                vertical,
                            },
                        );
                        container = container.child(el);
                    }
                }
                "power" => {
                    let cfg = self.module_cfg("power").cloned();
                    let mode = self.effective_display(cfg.as_ref());
                    let glyph = cfg
                        .as_ref()
                        .and_then(|c| c.icon.as_deref())
                        .and_then(icons::parse_icon)
                        .unwrap_or(LucideIcon::Power);
                    let label_text = cfg
                        .as_ref()
                        .and_then(|c| c.label.as_deref())
                        .unwrap_or("Power");
                    if self.power_open {
                        let actions: [(&str, &str, LucideIcon, &str, bool); 4] = [
                            (
                                "suspend",
                                "Suspend",
                                LucideIcon::Moon,
                                "systemctl suspend",
                                false,
                            ),
                            (
                                "logout",
                                "Log out",
                                LucideIcon::LogOut,
                                "hyprctl dispatch exit",
                                false,
                            ),
                            (
                                "reboot",
                                "Restart",
                                LucideIcon::RotateCw,
                                "systemctl reboot",
                                false,
                            ),
                            (
                                "poweroff",
                                "Shut down",
                                LucideIcon::Power,
                                "systemctl poweroff",
                                true,
                            ),
                        ];
                        for (id, text, icon, cmd, danger) in actions {
                            let (fg, bg) = if danger {
                                (colors.on_danger, colors.danger)
                            } else {
                                (colors.text, colors.field)
                            };
                            let action_el = Self::chip(
                                &format!("{key}-{id}"),
                                ChipIcon::Glyph(icon),
                                (!vertical).then_some(text),
                                ChipStyle {
                                    fg,
                                    bg,
                                    border: colors.border,
                                    radius: pill_radius,
                                    icon_size,
                                    vertical,
                                },
                            );
                            if action_el.clicked() {
                                self.power_open = false;
                                if !self.simulate {
                                    system::spawn_shell(cmd);
                                }
                            }
                            container = container.child(action_el);
                        }
                    }
                    let (icon, label_opt) = Self::apply_display(
                        mode,
                        ChipIcon::Glyph(glyph),
                        Some(label_text),
                        vertical,
                    );
                    let (fg, bg) = if self.power_open {
                        (colors.on_accent, colors.accent)
                    } else {
                        (colors.text, colors.field)
                    };
                    let el = Self::chip(
                        &key,
                        icon,
                        label_opt,
                        ChipStyle {
                            fg,
                            bg,
                            border: colors.border,
                            radius: pill_radius,
                            icon_size,
                            vertical,
                        },
                    );
                    if el.clicked() {
                        if let Some(cmd) = cfg.as_ref().and_then(|c| c.on_click.as_deref()) {
                            if !self.simulate {
                                system::spawn_shell(cmd);
                            }
                        } else {
                            self.power_open = !self.power_open;
                        }
                    } else if el.right_clicked() {
                        self.power_open = false;
                    }
                    container = container.child(el);
                }
                custom_name => {
                    if let Some(cfg) = self.module_cfg(custom_name).cloned() {
                        let mode = self.effective_display(Some(&cfg));
                        let state =
                            self.custom
                                .get(custom_name)
                                .cloned()
                                .unwrap_or_else(|| CustomState {
                                    text: cfg
                                        .label
                                        .clone()
                                        .unwrap_or_else(|| custom_name.to_owned()),
                                    icon: cfg.icon.clone(),
                                    tone: ModuleTone::Normal,
                                    hidden: false,
                                });
                        if !state.hidden {
                            let glyph = state
                                .icon
                                .as_deref()
                                .or(cfg.icon.as_deref())
                                .and_then(icons::parse_icon)
                                .map(ChipIcon::Glyph)
                                .unwrap_or(ChipIcon::None);
                            let fg = Self::tone_color(state.tone, colors);
                            let (fg, bg, border) = if state.tone == ModuleTone::Accent {
                                (colors.on_accent, colors.accent, Color::TRANSPARENT)
                            } else {
                                (fg, colors.field, colors.border)
                            };
                            let (icon, label_opt) =
                                Self::apply_display(mode, glyph, Some(&state.text), vertical);
                            let el = Self::chip(
                                &key,
                                icon,
                                label_opt,
                                ChipStyle {
                                    fg,
                                    bg,
                                    border,
                                    radius: pill_radius,
                                    icon_size,
                                    vertical,
                                },
                            );
                            if el.clicked()
                                && let Some(cmd) = cfg.on_click.as_deref()
                            {
                                system::spawn_shell(cmd);
                                self.request_refresh(custom_name);
                            } else if el.right_clicked()
                                && let Some(cmd) = cfg.on_right_click.as_deref()
                            {
                                system::spawn_shell(cmd);
                                self.request_refresh(custom_name);
                            }
                            container = container.child(el);
                        }
                    }
                }
            }
        }
        container
    }
}

impl View for BarView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.workers_started {
            self.start_workers(cx.waker());
        }
        self.drain_updates();

        let theme = self.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
        let colors = theme.colors();
        let vertical = self.bar.edge.is_vertical();
        let bar_radius = match self.bar.radius {
            Radius::Theme => theme.style.radius,
            Radius::Pill => (self.bar.thickness as f32) * 0.5,
            Radius::Px(px) => px as f32,
        };
        let pill_radius = match self.bar.radius {
            Radius::Px(0) => 0.0,
            Radius::Pill => 999.0,
            _ => theme.style.radius.min(8.0),
        };

        let start_names = self.bar.start.clone();
        let center_names = self.bar.center.clone();
        let end_names = self.bar.end.clone();

        let start = self.render_region(&start_names, &colors, pill_radius, vertical);
        let center = self.render_region(&center_names, &colors, pill_radius, vertical);
        let end = self.render_region(&end_names, &colors, pill_radius, vertical);

        let (px, py) = self.bar.padding;
        let layout = if vertical {
            column()
                .full_size()
                .align(Align::Center)
                .padding_xy(px as f32, py as f32)
                .child(start)
                .child(spacer())
                .child(center)
                .child(spacer())
                .child(end)
        } else {
            row()
                .full_size()
                .align(Align::Center)
                .padding_xy(px as f32, py as f32)
                .child(start)
                .child(spacer())
                .child(center)
                .child(spacer())
                .child(end)
        };

        let fill = theme.surface_fill();
        let blur = theme.surface_blur();
        let border_color = if self.bar.border {
            if colors.panel_border.a > 0.0 {
                colors.panel_border
            } else {
                colors.border
            }
        } else {
            Color::TRANSPARENT
        };

        ornate(|| {
            let surface = div()
                .full_size()
                .background(fill)
                .backdrop_blur(blur)
                .rounded(bar_radius)
                .border(if self.bar.border { 1.0 } else { 0.0 }, border_color)
                .child(layout);
            if self.bar.border {
                panel_frame(surface)
            } else {
                surface
            }
        })
    }
}

fn poll_loop(
    tx: Sender<Update>,
    wake: Waker,
    refresh_rx: Receiver<String>,
    monitor: Option<String>,
    config: Config,
    bar: BarConfig,
) {
    let uses = |name: &str| {
        bar.start.iter().any(|m| m == name)
            || bar.center.iter().any(|m| m == name)
            || bar.end.iter().any(|m| m == name)
    };
    let clock_fmt = config
        .modules
        .get("clock")
        .and_then(|m| m.format.clone())
        .unwrap_or_else(|| "%a %-d %b  %H:%M".into());
    let clock_interval = Duration::from_secs(
        config
            .modules
            .get("clock")
            .and_then(|m| m.interval)
            .unwrap_or(1),
    );
    let custom_names: Vec<String> = bar
        .start
        .iter()
        .chain(bar.center.iter())
        .chain(bar.end.iter())
        .filter(|name| {
            !matches!(
                name.as_str(),
                "menu"
                    | "workspaces"
                    | "windows"
                    | "clock"
                    | "tray"
                    | "audio"
                    | "network"
                    | "battery"
                    | "layout"
                    | "strata"
                    | "power"
                    | "separator"
                    | "spacer"
            ) && config.modules.contains_key(name.as_str())
        })
        .cloned()
        .collect();

    let mut next_clock = Instant::now();
    let mut next_audio = Instant::now();
    let mut next_net = Instant::now();
    let mut next_bat = Instant::now();
    let mut next_strata = Instant::now();
    let mut next_custom: BTreeMap<String, Instant> = custom_names
        .iter()
        .map(|n| (n.clone(), Instant::now()))
        .collect();

    loop {
        let now = Instant::now();
        let mut updated = false;

        if uses("clock") && now >= next_clock {
            let text = system::read_clock(&clock_fmt);
            if tx.send(Update::Clock(text)).is_err() {
                break;
            }
            next_clock = now + clock_interval;
            updated = true;
        }
        if uses("audio") && now >= next_audio {
            if tx.send(Update::Audio(system::read_audio())).is_err() {
                break;
            }
            next_audio = now + Duration::from_secs(2);
            updated = true;
        }
        if uses("network") && now >= next_net {
            if tx.send(Update::Network(system::read_network())).is_err() {
                break;
            }
            next_net = now + Duration::from_secs(5);
            updated = true;
        }
        if uses("battery") && now >= next_bat {
            if tx.send(Update::Battery(system::read_battery())).is_err() {
                break;
            }
            next_bat = now + Duration::from_secs(15);
            updated = true;
        }
        if uses("strata") && now >= next_strata {
            let state = system::read_strata(config.modules.get("strata"));
            if tx.send(Update::Strata(state)).is_err() {
                break;
            }
            next_strata = now + Duration::from_secs(5);
            updated = true;
        }
        for name in &custom_names {
            if next_custom.get(name).is_some_and(|&due| now >= due)
                && let Some(cfg) = config.modules.get(name)
            {
                if let Some(exec) = &cfg.exec {
                    let state = system::run_custom_exec(exec, cfg.label.as_deref());
                    if tx.send(Update::Custom(name.clone(), state)).is_err() {
                        return;
                    }
                    updated = true;
                }
                let interval = Duration::from_secs(cfg.interval.unwrap_or(5));
                next_custom.insert(name.clone(), now + interval);
            }
        }
        if updated {
            wake.wake();
        }

        match refresh_rx.recv_timeout(Duration::from_millis(500)) {
            Ok(target) => match target.as_str() {
                "" => {
                    next_clock = Instant::now();
                    next_audio = Instant::now();
                    next_net = Instant::now();
                    next_bat = Instant::now();
                    next_strata = Instant::now();
                    for due in next_custom.values_mut() {
                        *due = Instant::now();
                    }
                    if let Some(state) = hypr::snapshot(monitor.as_deref(), None) {
                        let _ = tx.send(Update::Hypr(state));
                        wake.wake();
                    }
                }
                "audio" => next_audio = Instant::now(),
                "network" => next_net = Instant::now(),
                "battery" => next_bat = Instant::now(),
                "strata" => next_strata = Instant::now(),
                "hypr" => {
                    if let Some(state) = hypr::snapshot(monitor.as_deref(), None) {
                        let _ = tx.send(Update::Hypr(state));
                        wake.wake();
                    }
                }
                other => {
                    if let Some(due) = next_custom.get_mut(other) {
                        *due = Instant::now();
                    }
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}
