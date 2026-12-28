//! `desktop-simulator`, a normal desktop window that simulates a TessOS session (wallpaper/theme
//! backdrop, interactive windows, `tess-bar` bar and taskbar/dock, wallpaper clock) with a live
//! settings drawer so desktop UI changes can be tested on a development host without a VM.

#![allow(clippy::print_stderr)]

use g1::gpu::WindowOptions;
use g1::ui::{
    Action, Align, AppOptions, Color, Cx, Element, ElementId, Justify, Key, Size, TextField, View,
    column, div, label, row, scroll_y, spacer,
};
use g1::uic::{
    Mode, Seed, ThemeColors, ThemePreset, Tone, UiIcon, badge, btn_outline, btn_primary, card,
    checkbox, code_block, drawer, heading, muted, ornate, panel_frame, presence, separator, slider,
    switch_toggle, text_field, theme_backdrop, tr, ui_icon_styled,
};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use tess_bar::{
    BarConfig, BarMode, Config, DisplayMode, Edge, Preset, Radius, SetupPanels, StartMenuConfig,
    StartMenuStyle,
};
use tess_ui::{Appearance, Titlebar};

const TOGGLE_SETTINGS: Action = Action::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ActivePopover {
    #[default]
    None,
    StartMenu,
    Audio,
    Network,
    Battery,
    Strata,
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutMode {
    Floating,
    Tiled,
    Scrolling,
}

impl LayoutMode {
    fn id_name(self) -> &'static str {
        match self {
            LayoutMode::Floating => "Floating",
            LayoutMode::Tiled => "Tiled",
            LayoutMode::Scrolling => "Scrolling",
        }
    }

    fn label(self) -> String {
        match self {
            LayoutMode::Floating => tr!("Floating"),
            LayoutMode::Tiled => tr!("Tiled"),
            LayoutMode::Scrolling => tr!("Scrolling"),
        }
    }

    fn next(self) -> LayoutMode {
        match self {
            LayoutMode::Floating => LayoutMode::Tiled,
            LayoutMode::Tiled => LayoutMode::Scrolling,
            LayoutMode::Scrolling => LayoutMode::Floating,
        }
    }

    fn icon(self) -> UiIcon {
        match self {
            LayoutMode::Floating => UiIcon::AppWindow,
            LayoutMode::Tiled => UiIcon::Grid,
            LayoutMode::Scrolling => UiIcon::Columns3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrataStatus {
    Off,
    Starting,
    Running,
    Error,
}

impl StrataStatus {
    fn next(self) -> StrataStatus {
        match self {
            StrataStatus::Off => StrataStatus::Running,
            StrataStatus::Running => StrataStatus::Starting,
            StrataStatus::Starting => StrataStatus::Error,
            StrataStatus::Error => StrataStatus::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NetStatus {
    Wifi,
    Ethernet,
    Offline,
}

impl NetStatus {
    fn label(self) -> String {
        match self {
            NetStatus::Wifi => tr!("Wi-Fi"),
            NetStatus::Ethernet => tr!("Ethernet"),
            NetStatus::Offline => tr!("Offline"),
        }
    }

    fn next(self) -> NetStatus {
        match self {
            NetStatus::Wifi => NetStatus::Ethernet,
            NetStatus::Ethernet => NetStatus::Offline,
            NetStatus::Offline => NetStatus::Wifi,
        }
    }
}

#[derive(Debug, Clone)]
struct SimApp {
    id: &'static str,
    icon: UiIcon,
    workspace: i32,
    open: bool,
    focused: bool,
    pos: (f32, f32),
    size: (f32, f32),
}

impl SimApp {
    fn title(&self) -> String {
        match self.id {
            "terminal" => "Ghostty — ~/Dev/TessOS".into(),
            "browser" => tr!("Firefox — TessOS Docs"),
            "files" => tr!("Files — ~/.config/tessos"),
            "code" => tr!("Editor — crates/bar/src/view.rs"),
            "music" => tr!("Music — Now Playing"),
            _ => self.id.to_owned(),
        }
    }

    fn preview_lines(&self) -> [String; 3] {
        match self.id {
            "terminal" => [
                "thomas@tessos ~/Dev/TessOS $ cargo xtask check".into(),
                "== cargo fmt --check / clippy / test".into(),
                "xtask check: all passed".into(),
            ],
            "browser" => [
                "https://tessos.local/docs/bar".into(),
                tr!("Modular bar and taskbar supervised by tess-shell."),
                tr!("Edit ~/.config/tessos/bar.conf for live reload."),
            ],
            "files" => [
                "bar.conf      desktop.lua".into(),
                "shell.conf    theme.conf".into(),
                "themes/       prompt.bash".into(),
            ],
            "code" => [
                "pub fn render(&mut self, cx: &mut Cx) -> Element {".into(),
                "    let theme = self.look.theme();".into(),
                "    ornate(|| panel_frame(surface))".into(),
            ],
            "music" => [
                tr!("Playing: Ambient Synthwave Mix"),
                "02:14 ━━━━━━━━━●───── 04:08".into(),
                tr!("Output: PipeWire Default Sink"),
            ],
            _ => [String::new(), String::new(), String::new()],
        }
    }
}

struct DesktopSimulator {
    look: Appearance,
    panels: SetupPanels,
    start_menu: StartMenuConfig,
    start_search: TextField,
    popover: ActivePopover,
    bar_display: DisplayMode,
    taskbar_display: DisplayMode,
    bar_radius: Radius,
    bar_border: bool,
    bar_thickness: u32,
    show_clock_widget: bool,
    layout: LayoutMode,
    active_workspace: i32,
    strata: StrataStatus,
    audio_muted: bool,
    audio_percent: u32,
    audio_output: usize,
    mic_muted: bool,
    network: NetStatus,
    wifi_enabled: bool,
    wifi_ssid: String,
    battery_present: bool,
    battery_charging: bool,
    battery_percent: u32,
    power_profile: usize,
    apps: Vec<SimApp>,
    settings_open: bool,
    clock_time: String,
    clock_date: String,
    next_clock: Instant,
}

impl Default for DesktopSimulator {
    fn default() -> DesktopSimulator {
        let mut sim = DesktopSimulator {
            look: Appearance::load(),
            panels: SetupPanels::from_preset(Preset::Mac),
            start_menu: StartMenuConfig::default(),
            start_search: TextField::default(),
            popover: ActivePopover::None,
            bar_display: DisplayMode::Icon,
            taskbar_display: DisplayMode::Icon,
            bar_radius: Radius::Theme,
            bar_border: true,
            bar_thickness: 36,
            show_clock_widget: true,
            layout: LayoutMode::Floating,
            active_workspace: 1,
            strata: StrataStatus::Running,
            audio_muted: false,
            audio_percent: 68,
            audio_output: 0,
            mic_muted: false,
            network: NetStatus::Wifi,
            wifi_enabled: true,
            wifi_ssid: "TessNet".into(),
            battery_present: true,
            battery_charging: false,
            battery_percent: 84,
            power_profile: 1,
            apps: vec![
                SimApp {
                    id: "terminal",
                    icon: UiIcon::Terminal,
                    workspace: 1,
                    open: true,
                    focused: true,
                    pos: (56.0, 48.0),
                    size: (460.0, 290.0),
                },
                SimApp {
                    id: "browser",
                    icon: UiIcon::Globe,
                    workspace: 1,
                    open: true,
                    focused: false,
                    pos: (430.0, 128.0),
                    size: (490.0, 310.0),
                },
                SimApp {
                    id: "files",
                    icon: UiIcon::Folder,
                    workspace: 2,
                    open: true,
                    focused: false,
                    pos: (110.0, 80.0),
                    size: (440.0, 270.0),
                },
                SimApp {
                    id: "code",
                    icon: UiIcon::Code,
                    workspace: 1,
                    open: false,
                    focused: false,
                    pos: (220.0, 96.0),
                    size: (470.0, 290.0),
                },
                SimApp {
                    id: "music",
                    icon: UiIcon::Music,
                    workspace: 2,
                    open: false,
                    focused: false,
                    pos: (280.0, 140.0),
                    size: (380.0, 220.0),
                },
            ],
            settings_open: false,
            clock_time: "16:42".into(),
            clock_date: "Sun 20 Dec".into(),
            next_clock: Instant::now(),
        };
        sim.refresh_clock();
        sim
    }
}

struct ChipLook {
    fg: Color,
    bg: Color,
    border: Color,
    radius: f32,
    icon_size: f32,
}

impl DesktopSimulator {
    fn app_label(id: &str) -> String {
        match id {
            "terminal" | "ghostty" => tr!("Terminal"),
            "browser" | "firefox" => tr!("Browser"),
            "files" => tr!("Files"),
            "code" => tr!("Code"),
            "music" => tr!("Music"),
            "settings" => tr!("Settings"),
            _ => tr!("App"),
        }
    }

    fn refresh_clock(&mut self) {
        if let Ok(out) = Command::new("date").arg("+%H:%M%n%a %-d %b").output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut lines = text.lines();
            if let Some(t) = lines.next() {
                self.clock_time = t.to_owned();
            }
            if let Some(d) = lines.next() {
                self.clock_date = d.to_owned();
            }
        }
        self.next_clock = Instant::now() + Duration::from_secs(15);
    }

    fn effective_config(&self) -> Config {
        let mut config = self.panels.to_config();
        if let Some(bar) = config.bars.get_mut("bar") {
            bar.display = self.bar_display;
            bar.radius = self.bar_radius;
            bar.border = self.bar_border;
            bar.thickness = self.bar_thickness;
        }
        if let Some(taskbar) = config.bars.get_mut("taskbar") {
            taskbar.display = self.taskbar_display;
            taskbar.border = self.bar_border;
        }
        config.start_menu = self.start_menu.clone();
        config
    }

    fn toggle_popover(&mut self, target: ActivePopover) {
        if self.popover == target {
            self.popover = ActivePopover::None;
        } else {
            self.popover = target;
            self.settings_open = false;
        }
    }

    fn focus_or_open_app(&mut self, id: &str) {
        let mut target_ws = None;
        for app in &mut self.apps {
            if app.id == id {
                app.open = true;
                app.focused = true;
                target_ws = Some(app.workspace);
            } else {
                app.focused = false;
            }
        }
        if let Some(ws) = target_ws {
            self.active_workspace = ws;
        }
    }

    fn close_app(&mut self, id: &str) {
        for app in &mut self.apps {
            if app.id == id {
                app.open = false;
                app.focused = false;
            }
        }
        if !self
            .apps
            .iter()
            .any(|a| a.open && a.focused && a.workspace == self.active_workspace)
            && let Some(first) = self
                .apps
                .iter_mut()
                .find(|a| a.open && a.workspace == self.active_workspace)
        {
            first.focused = true;
        }
    }

    fn insets(&self) -> (f32, f32, f32, f32) {
        let mut top = 0.0_f32;
        let mut bottom = 0.0_f32;
        let mut left = 0.0_f32;
        let mut right = 0.0_f32;
        let bt = self.bar_thickness as f32;
        if self.panels.bar_enabled {
            match self.panels.bar_edge {
                Edge::Top => top += bt,
                Edge::Bottom => bottom += bt,
                Edge::Left => left += bt.max(46.0),
                Edge::Right => right += bt.max(46.0),
            }
        }
        if self.panels.taskbar_enabled {
            let tt = if self.panels.taskbar_dock { 56.0 } else { 46.0 };
            match self.panels.taskbar_edge {
                Edge::Top => top += tt,
                Edge::Bottom => bottom += tt,
                Edge::Left => left += tt,
                Edge::Right => right += tt,
            }
        }
        (top, bottom, left, right)
    }

    fn render_chip(id: &str, glyph: Option<UiIcon>, text: Option<&str>, look: ChipLook) -> Element {
        let icon_only = text.is_none_or(str::is_empty);
        let mut inner = row().align_center().justify(Justify::Center).gap(5.0);
        if let Some(g) = glyph {
            inner = inner.child(ui_icon_styled(g, look.icon_size, look.fg));
        }
        if let Some(t) = text
            && !t.is_empty()
        {
            inner = inner.child(label(t).text_size(12.0).text_color(look.fg));
        }
        div()
            .id(id)
            .interactive()
            .padding_xy(if icon_only { 7.0 } else { 9.0 }, 5.0)
            .rounded(look.radius)
            .background(look.bg)
            .border(if look.border.a > 0.0 { 1.0 } else { 0.0 }, look.border)
            .child(inner)
    }

    fn apply_display(
        mode: DisplayMode,
        glyph: UiIcon,
        text: &str,
        vertical: bool,
    ) -> (Option<UiIcon>, Option<&str>) {
        if vertical {
            return (Some(glyph), None);
        }
        match mode {
            DisplayMode::Icon => (Some(glyph), None),
            DisplayMode::Both => (Some(glyph), Some(text)),
            DisplayMode::Text => (None, Some(text)),
        }
    }

    fn render_bar(
        &mut self,
        bar: &BarConfig,
        section: &str,
        viewport: Size,
        colors: &ThemeColors,
        offset_same_edge: f32,
    ) -> Element {
        let theme = self.look.theme();
        let fill = theme.surface_fill();
        let blur = theme.surface_blur();
        let vertical = bar.edge.is_vertical();
        let is_dock = bar.mode == BarMode::Dock;
        let thickness = if vertical {
            bar.thickness.max(46) as f32
        } else {
            bar.thickness as f32
        };
        let pill_radius = match bar.radius {
            Radius::Px(0) => 0.0,
            Radius::Pill => 999.0,
            _ => self.look.theme().style.radius.min(8.0),
        };
        let bar_radius = match bar.radius {
            Radius::Theme => {
                if is_dock {
                    14.0
                } else {
                    0.0
                }
            }
            Radius::Pill => thickness * 0.5,
            Radius::Px(px) => px as f32,
        };
        let icon_size = if is_dock { 19.0 } else { 15.0 };

        let mut render_list = |names: &[String], region: &str| {
            let mut box_el = if vertical {
                column().align(Align::Center).gap(bar.gap as f32)
            } else {
                row().align_center().gap(bar.gap as f32)
            };
            for (idx, name) in names.iter().enumerate() {
                let id = format!("sim-{section}-{region}-{name}-{idx}");
                match name.as_str() {
                    "menu" => {
                        let (g, t) =
                            Self::apply_display(bar.display, UiIcon::Grid, "Tess", vertical);
                        let el = Self::render_chip(
                            &id,
                            g,
                            t,
                            ChipLook {
                                fg: colors.on_accent,
                                bg: colors.accent,
                                border: Color::TRANSPARENT,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        if el.clicked() {
                            self.toggle_popover(ActivePopover::StartMenu);
                        }
                        box_el = box_el.child(el);
                    }
                    "workspaces" => {
                        let mut grp = if vertical {
                            column().align(Align::Center).gap(4.0)
                        } else {
                            row().align_center().gap(4.0)
                        };
                        for ws in 1..=3 {
                            let active = self.active_workspace == ws;
                            let (fg, bg, border) = if active {
                                (colors.on_accent, colors.accent, Color::TRANSPARENT)
                            } else {
                                (colors.text, colors.field, colors.border)
                            };
                            let el = Self::render_chip(
                                &format!("{id}-ws-{ws}"),
                                None,
                                Some(&ws.to_string()),
                                ChipLook {
                                    fg,
                                    bg,
                                    border,
                                    radius: pill_radius,
                                    icon_size,
                                },
                            );
                            if el.clicked() {
                                self.active_workspace = ws;
                            }
                            grp = grp.child(el);
                        }
                        box_el = box_el.child(grp);
                    }
                    "windows" => {
                        let mut grp = if vertical {
                            column().align(Align::Center).gap(5.0)
                        } else {
                            row().align_center().gap(5.0)
                        };
                        let snapshot: Vec<_> = self
                            .apps
                            .iter()
                            .map(|a| (a.id, a.title(), a.icon, a.open, a.focused))
                            .collect();
                        for (app_id, title, glyph, open, focused) in snapshot {
                            if !open && !is_dock {
                                continue;
                            }
                            let short = title.split(" — ").next().unwrap_or(&title);
                            let (g, t) = Self::apply_display(bar.display, glyph, short, vertical);
                            let (fg, bg, border) = if focused && open {
                                (colors.on_accent, colors.accent, Color::TRANSPARENT)
                            } else if open {
                                (colors.text, colors.field, colors.border)
                            } else {
                                (colors.muted, Color::TRANSPARENT, colors.line)
                            };
                            let el = Self::render_chip(
                                &format!("{id}-app-{app_id}"),
                                g,
                                t,
                                ChipLook {
                                    fg,
                                    bg,
                                    border,
                                    radius: pill_radius,
                                    icon_size,
                                },
                            );
                            if el.clicked() {
                                self.focus_or_open_app(app_id);
                            } else if el.right_clicked() {
                                self.close_app(app_id);
                            }
                            grp = grp.child(el);
                        }
                        box_el = box_el.child(grp);
                    }
                    "layout" => {
                        let layout_label = self.layout.label();
                        let (g, t) = Self::apply_display(
                            bar.display,
                            self.layout.icon(),
                            &layout_label,
                            vertical,
                        );
                        let el = Self::render_chip(
                            &id,
                            g,
                            t,
                            ChipLook {
                                fg: colors.text,
                                bg: colors.field,
                                border: colors.border,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        if el.clicked() {
                            self.layout = self.layout.next();
                        }
                        box_el = box_el.child(el);
                    }
                    "strata" => {
                        let (fg, bg, border) = match self.strata {
                            StrataStatus::Running => {
                                (colors.on_accent, colors.accent, Color::TRANSPARENT)
                            }
                            StrataStatus::Starting => {
                                (colors.warning, colors.field, colors.warning)
                            }
                            StrataStatus::Error => (colors.danger, colors.field, colors.danger),
                            StrataStatus::Off => (colors.muted, colors.field, colors.border),
                        };
                        let ai_label = tr!("AI");
                        let (g, t) =
                            Self::apply_display(bar.display, UiIcon::Sparkles, &ai_label, vertical);
                        let el = Self::render_chip(
                            &id,
                            g,
                            t,
                            ChipLook {
                                fg,
                                bg,
                                border,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        if el.clicked() {
                            self.toggle_popover(ActivePopover::Strata);
                        } else if el.right_clicked() {
                            self.strata = self.strata.next();
                        }
                        box_el = box_el.child(el);
                    }
                    "clock" => {
                        let text = format!("{}  {}", self.clock_date, self.clock_time);
                        let el = Self::render_chip(
                            &id,
                            if vertical { Some(UiIcon::Clock) } else { None },
                            if vertical { None } else { Some(&text) },
                            ChipLook {
                                fg: colors.text,
                                bg: Color::TRANSPARENT,
                                border: Color::TRANSPARENT,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        if el.clicked() {
                            self.toggle_popover(ActivePopover::Clock);
                        }
                        box_el = box_el.child(el);
                    }
                    "audio" => {
                        let glyph = if self.audio_muted {
                            UiIcon::Mute
                        } else {
                            UiIcon::Volume
                        };
                        let text = if self.audio_muted {
                            tr!("Mute")
                        } else {
                            format!("{}%", self.audio_percent)
                        };
                        let fg = if self.audio_muted {
                            colors.muted
                        } else {
                            colors.text
                        };
                        let (g, t) = Self::apply_display(bar.display, glyph, &text, vertical);
                        let el = Self::render_chip(
                            &id,
                            g,
                            t,
                            ChipLook {
                                fg,
                                bg: colors.field,
                                border: colors.border,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        if el.clicked() {
                            self.toggle_popover(ActivePopover::Audio);
                        } else if el.right_clicked() {
                            self.audio_muted = !self.audio_muted;
                        }
                        box_el = box_el.child(el);
                    }
                    "network" => {
                        let glyph = match self.network {
                            NetStatus::Wifi => UiIcon::Wifi,
                            NetStatus::Ethernet => UiIcon::EthernetPort,
                            NetStatus::Offline => UiIcon::WifiOff,
                        };
                        let fg = if self.network == NetStatus::Offline {
                            colors.muted
                        } else {
                            colors.text
                        };
                        let net_label = self.network.label();
                        let (g, t) = Self::apply_display(bar.display, glyph, &net_label, vertical);
                        let el = Self::render_chip(
                            &id,
                            g,
                            t,
                            ChipLook {
                                fg,
                                bg: colors.field,
                                border: colors.border,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        if el.clicked() {
                            self.toggle_popover(ActivePopover::Network);
                        } else if el.right_clicked() {
                            self.network = self.network.next();
                        }
                        box_el = box_el.child(el);
                    }
                    "battery" => {
                        if self.battery_present {
                            let glyph = if self.battery_charging {
                                UiIcon::BatteryCharging
                            } else {
                                UiIcon::BatteryFull
                            };
                            let text = format!("{}%", self.battery_percent);
                            let fg = if self.battery_charging {
                                colors.success
                            } else {
                                colors.text
                            };
                            let (g, t) = Self::apply_display(bar.display, glyph, &text, vertical);
                            let el = Self::render_chip(
                                &id,
                                g,
                                t,
                                ChipLook {
                                    fg,
                                    bg: colors.field,
                                    border: colors.border,
                                    radius: pill_radius,
                                    icon_size,
                                },
                            );
                            if el.clicked() {
                                self.toggle_popover(ActivePopover::Battery);
                            } else if el.right_clicked() {
                                self.battery_charging = !self.battery_charging;
                            }
                            box_el = box_el.child(el);
                        }
                    }
                    "tray" => {
                        let tray_label = tr!("Tray");
                        let (g, t) =
                            Self::apply_display(bar.display, UiIcon::Bell, &tray_label, vertical);
                        let el = Self::render_chip(
                            &id,
                            g,
                            t,
                            ChipLook {
                                fg: colors.text,
                                bg: colors.field,
                                border: colors.border,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        box_el = box_el.child(el);
                    }
                    _ => {}
                }
            }
            box_el
        };

        let start = render_list(&bar.start, "start");
        let center = render_list(&bar.center, "center");
        let end = render_list(&bar.end, "end");

        let inner = if vertical {
            column()
                .full_size()
                .align(Align::Center)
                .padding_xy(4.0, 10.0)
                .child(start)
                .child(spacer())
                .child(center)
                .child(spacer())
                .child(end)
        } else {
            row()
                .full_size()
                .align_center()
                .padding_xy(10.0, 4.0)
                .child(start)
                .child(spacer())
                .child(center)
                .child(spacer())
                .child(end)
        };

        let border_color = if bar.border {
            if colors.panel_border.a > 0.0 {
                colors.panel_border
            } else {
                colors.border
            }
        } else {
            Color::TRANSPARENT
        };

        let (x, y, bw, bh) = if is_dock {
            let margin = 10.0;
            if vertical {
                let len = (viewport.height * 0.48).clamp(220.0, 360.0);
                let x = if bar.edge == Edge::Left {
                    offset_same_edge + margin
                } else {
                    viewport.width - thickness - offset_same_edge - margin
                };
                (x, (viewport.height - len) * 0.5, thickness, len)
            } else {
                let len = if bar.display == DisplayMode::Icon {
                    240.0
                } else {
                    480.0
                };
                let y = if bar.edge == Edge::Top {
                    offset_same_edge + margin
                } else {
                    viewport.height - thickness - offset_same_edge - margin
                };
                ((viewport.width - len) * 0.5, y, len, thickness)
            }
        } else {
            match bar.edge {
                Edge::Top => (0.0, offset_same_edge, viewport.width, thickness),
                Edge::Bottom => (
                    0.0,
                    viewport.height - thickness - offset_same_edge,
                    viewport.width,
                    thickness,
                ),
                Edge::Left => (offset_same_edge, 0.0, thickness, viewport.height),
                Edge::Right => (
                    viewport.width - thickness - offset_same_edge,
                    0.0,
                    thickness,
                    viewport.height,
                ),
            }
        };

        let surface = div()
            .absolute(x, y)
            .size(bw, bh)
            .background(fill)
            .backdrop_blur(blur)
            .rounded(bar_radius)
            .border(if bar.border { 1.0 } else { 0.0 }, border_color)
            .child(inner);
        if bar.border {
            panel_frame(surface)
        } else {
            surface
        }
    }

    fn render_windows(
        &mut self,
        cx: &mut Cx,
        viewport: Size,
        colors: &ThemeColors,
    ) -> Vec<Element> {
        let (top, bottom, left, right) = self.insets();
        let area_x = left + 16.0;
        let area_y = top + 16.0;
        let area_w = (viewport.width - left - right - 32.0).max(200.0);
        let area_h = (viewport.height - top - bottom - 32.0).max(160.0);

        let visible: Vec<usize> = self
            .apps
            .iter()
            .enumerate()
            .filter(|(_, app)| app.open && app.workspace == self.active_workspace)
            .map(|(idx, _)| idx)
            .collect();
        let count = visible.len();
        let mut elements = Vec::new();
        let mut clicked_focus = None;

        for (slot, &idx) in visible.iter().enumerate() {
            let app = &self.apps[idx];
            let (wx, wy, ww, wh) = match self.layout {
                LayoutMode::Floating => (
                    area_x + app.pos.0.min((area_w - app.size.0).max(0.0)),
                    area_y + app.pos.1.min((area_h - app.size.1).max(0.0)),
                    app.size.0.min(area_w),
                    app.size.1.min(area_h),
                ),
                LayoutMode::Tiled => {
                    let gap = 12.0;
                    let each_w = (area_w - gap * (count.saturating_sub(1) as f32)) / count as f32;
                    (
                        area_x + (each_w + gap) * slot as f32,
                        area_y,
                        each_w,
                        area_h,
                    )
                }
                LayoutMode::Scrolling => {
                    let gap = 14.0;
                    let each_w = (area_w * 0.62).max(320.0);
                    (
                        area_x + (each_w + gap) * slot as f32,
                        area_y,
                        each_w,
                        area_h,
                    )
                }
            };

            // Hyprland gives windows the theme's card frame and dims the unfocused ones.
            let mut frame = self.look.window_frame();
            if !app.focused {
                frame.border = frame.border.with_alpha(frame.border.a * 0.55);
            }
            let mut win = frame.around(
                column()
                    .id(format!("sim-win-{}", app.id).as_str())
                    .interactive()
                    .absolute(wx, wy)
                    .size(ww, wh)
                    .background(colors.surface.with_alpha(0.96)),
            );

            let title = app.title();
            if self.layout == LayoutMode::Floating
                && let Some(titlebar) = self.look.titlebar_preview(cx, &title)
            {
                win = win.child(titlebar);
            } else {
                win = win.child(
                    row()
                        .full_width()
                        .padding_xy(10.0, 6.0)
                        .gap(6.0)
                        .align_center()
                        .background(if app.focused {
                            colors.accent.with_alpha(0.16)
                        } else {
                            colors.field
                        })
                        .child(ui_icon_styled(app.icon, 14.0, colors.text))
                        .child(label(title).text_size(12.0).text_color(colors.text)),
                );
            }

            let mut body = column().padding(14.0).gap(6.0);
            for line in app.preview_lines() {
                body = body.child(label(line).text_size(12.5).text_color(colors.muted));
            }
            win = win.child(body);

            if win.clicked() {
                clicked_focus = Some(app.id);
            }
            elements.push(win);
        }

        if let Some(id) = clicked_focus {
            self.focus_or_open_app(id);
        }
        elements
    }

    fn render_settings_body(&mut self) -> Element {
        let edge_label = |edge: Edge| match edge {
            Edge::Top => tr!("Top"),
            Edge::Bottom => tr!("Bottom"),
            Edge::Left => tr!("Left"),
            Edge::Right => tr!("Right"),
        };
        let display_mode_label = |mode: DisplayMode| match mode {
            DisplayMode::Icon => tr!("Icon"),
            DisplayMode::Both => tr!("Both"),
            DisplayMode::Text => tr!("Text"),
        };

        let mut preset_row = row().gap(6.0);
        for preset in Preset::ALL {
            let active = self.panels.matching_preset() == Some(preset);
            let preset_label = match preset {
                Preset::Mac => tr!("Top bar + bottom dock"),
                Preset::Windows => tr!("Bottom taskbar"),
                Preset::TopBar => tr!("Top bar only"),
                Preset::None => tr!("Off"),
            };
            let btn = if active {
                btn_primary(&preset_label)
            } else {
                btn_outline(&preset_label)
            };
            if btn.clicked() {
                self.panels = SetupPanels::from_preset(preset);
                self.start_menu.style = if preset == Preset::Mac {
                    StartMenuStyle::Mac
                } else {
                    StartMenuStyle::Windows
                };
            }
            preset_row = preset_row.child(btn);
        }

        // Theme presets (compact 3-column grid).
        let mut themes_col = column().gap(6.0);
        for chunk in ThemePreset::ALL.chunks(3) {
            let mut line = row().gap(6.0);
            for &preset in chunk {
                let active = self.look.preset == preset;
                let btn = if active {
                    btn_primary(preset.name())
                } else {
                    btn_outline(preset.name())
                }
                .id(format!("sim-theme-{}", preset.name()).as_str());
                if btn.clicked() {
                    self.look.preset = preset;
                }
                line = line.child(btn);
            }
            themes_col = themes_col.child(line);
        }

        let mut dark = self.look.mode == Mode::Dark;
        let dark_toggle = switch_toggle(&tr!("Dark mode"), &mut dark);
        self.look.mode = if dark { Mode::Dark } else { Mode::Light };

        let mut seed_row = row().gap(6.0);
        for seed in [
            Seed::Original,
            Seed::Blue,
            Seed::Teal,
            Seed::Violet,
            Seed::Orange,
            Seed::Green,
        ] {
            let (id_name, seed_label) = match seed {
                Seed::Original => ("Original", tr!("Original")),
                Seed::Blue => ("Blue", tr!("Blue")),
                Seed::Teal => ("Teal", tr!("Teal")),
                Seed::Violet => ("Violet", tr!("Violet")),
                Seed::Orange => ("Orange", tr!("Orange")),
                Seed::Green => ("Green", tr!("Green")),
                _ => ("Custom", tr!("Custom")),
            };
            let btn = if self.look.seed == seed {
                btn_primary(&seed_label)
            } else {
                btn_outline(&seed_label)
            }
            .id(format!("sim-seed-{id_name}").as_str());
            if btn.clicked() {
                self.look.scheme = None;
                self.look.hue = None;
                self.look.seed = seed;
            }
            seed_row = seed_row.child(btn);
        }

        let mut titlebar_row = row().gap(6.0);
        for (id_name, tb_label, tb) in [
            ("As theme", tr!("As theme"), Titlebar::Theme),
            ("Off", tr!("Off"), Titlebar::Off),
            (
                "Glass",
                ThemePreset::Glass.name().to_owned(),
                Titlebar::Preset(ThemePreset::Glass),
            ),
            (
                "Classic",
                ThemePreset::Classic.name().to_owned(),
                Titlebar::Preset(ThemePreset::Classic),
            ),
        ] {
            let btn = if self.look.titlebar == tb {
                btn_primary(&tb_label)
            } else {
                btn_outline(&tb_label)
            }
            .id(format!("sim-tb-{id_name}").as_str());
            if btn.clicked() {
                self.look.titlebar = tb;
            }
            titlebar_row = titlebar_row.child(btn);
        }

        // Bar controls
        let bar_enable = checkbox(&tr!("Enable bar"), &mut self.panels.bar_enabled);
        let mut bar_edges = row().gap(6.0);
        for edge in Edge::ALL {
            let text = edge_label(edge);
            let btn = if self.panels.bar_edge == edge {
                btn_primary(&text)
            } else {
                btn_outline(&text)
            }
            .id(format!("sim-bar-edge-{}", edge.name()).as_str())
            .disabled(!self.panels.bar_enabled);
            if btn.clicked() {
                self.panels.bar_edge = edge;
            }
            bar_edges = bar_edges.child(btn);
        }
        let mut bar_disp = row().gap(6.0);
        for mode in [DisplayMode::Icon, DisplayMode::Both, DisplayMode::Text] {
            let text = display_mode_label(mode);
            let btn = if self.bar_display == mode {
                btn_primary(&text)
            } else {
                btn_outline(&text)
            }
            .id(format!("sim-bar-disp-{}", mode.name()).as_str())
            .disabled(!self.panels.bar_enabled);
            if btn.clicked() {
                self.bar_display = mode;
            }
            bar_disp = bar_disp.child(btn);
        }
        let mut bar_rad = row().gap(6.0);
        for (id_name, rad_label, rad) in [
            ("Theme", tr!("Theme"), Radius::Theme),
            ("Pill", tr!("Pill"), Radius::Pill),
            ("Square", tr!("Square"), Radius::Px(0)),
        ] {
            let btn = if self.bar_radius == rad {
                btn_primary(&rad_label)
            } else {
                btn_outline(&rad_label)
            }
            .id(format!("sim-bar-rad-{id_name}").as_str())
            .disabled(!self.panels.bar_enabled);
            if btn.clicked() {
                self.bar_radius = rad;
            }
            bar_rad = bar_rad.child(btn);
        }
        let bar_border = checkbox(&tr!("Outline border"), &mut self.bar_border);
        let bar_wins = checkbox(&tr!("Open windows in bar"), &mut self.panels.windows_in_bar)
            .disabled(!self.panels.bar_enabled);

        // Taskbar controls
        let task_enable = checkbox(&tr!("Enable taskbar"), &mut self.panels.taskbar_enabled);
        let mut task_edges = row().gap(6.0);
        for edge in Edge::ALL {
            let text = edge_label(edge);
            let btn = if self.panels.taskbar_edge == edge {
                btn_primary(&text)
            } else {
                btn_outline(&text)
            }
            .id(format!("sim-task-edge-{}", edge.name()).as_str())
            .disabled(!self.panels.taskbar_enabled);
            if btn.clicked() {
                self.panels.taskbar_edge = edge;
            }
            task_edges = task_edges.child(btn);
        }
        let mut task_disp = row().gap(6.0);
        for mode in [DisplayMode::Icon, DisplayMode::Both, DisplayMode::Text] {
            let text = display_mode_label(mode);
            let btn = if self.taskbar_display == mode {
                btn_primary(&text)
            } else {
                btn_outline(&text)
            }
            .id(format!("sim-task-disp-{}", mode.name()).as_str())
            .disabled(!self.panels.taskbar_enabled);
            if btn.clicked() {
                self.taskbar_display = mode;
            }
            task_disp = task_disp.child(btn);
        }
        let task_dock = checkbox(&tr!("Floating dock style"), &mut self.panels.taskbar_dock)
            .disabled(!self.panels.taskbar_enabled);

        // Desktop state & widgets
        let clock_toggle = checkbox(&tr!("Wallpaper clock widget"), &mut self.show_clock_widget);
        let mut layout_row = row().gap(6.0);
        for mode in [
            LayoutMode::Floating,
            LayoutMode::Tiled,
            LayoutMode::Scrolling,
        ] {
            let mode_label = mode.label();
            let btn = if self.layout == mode {
                btn_primary(&mode_label)
            } else {
                btn_outline(&mode_label)
            }
            .id(format!("sim-layout-{}", mode.id_name()).as_str());
            if btn.clicked() {
                self.layout = mode;
            }
            layout_row = layout_row.child(btn);
        }

        let mut app_row = row().gap(6.0);
        let app_list: Vec<_> = self.apps.iter().map(|a| (a.id, a.open)).collect();
        for (id, open) in app_list {
            let text = Self::app_label(id);
            let btn = if open {
                btn_primary(&text)
            } else {
                btn_outline(&text)
            }
            .id(format!("sim-toggle-app-{id}").as_str());
            if btn.clicked() {
                if open {
                    self.close_app(id);
                } else {
                    self.focus_or_open_app(id);
                }
            }
            app_row = app_row.child(btn);
        }

        let bat_toggle = checkbox(&tr!("Show battery module"), &mut self.battery_present);

        let mut sm_style_row = row().gap(6.0);
        for style in [StartMenuStyle::Windows, StartMenuStyle::Mac] {
            let btn = if self.start_menu.style == style {
                btn_primary(style.label())
            } else {
                btn_outline(style.label())
            }
            .id(format!("sim-sm-style-{}", style.name()).as_str());
            if btn.clicked() {
                self.start_menu.style = style;
            }
            sm_style_row = sm_style_row.child(btn);
        }
        let sm_search = checkbox(&tr!("Show search bar"), &mut self.start_menu.show_search);
        let sm_power = checkbox(&tr!("Show power footer"), &mut self.start_menu.show_power);

        let generated = tess_bar::format_config(&self.effective_config());
        let lines: Vec<&str> = generated.lines().take(36).collect();

        scroll_y(ElementId::new("sim-settings-scroll"))
            .full_size()
            .child(
                column()
                    .padding(14.0)
                    .gap(14.0)
                    .child(heading(&tr!("Presets"), 3))
                    .child(preset_row)
                    .child(heading(&tr!("Theme"), 3))
                    .child(dark_toggle)
                    .child(themes_col)
                    .child(muted(&tr!("Seed color")))
                    .child(seed_row)
                    .child(muted(&tr!("Floating title bars")))
                    .child(titlebar_row)
                    .child(heading(&tr!("Bar"), 3))
                    .child(bar_enable)
                    .child(muted(&tr!("Edge")))
                    .child(bar_edges)
                    .child(muted(&tr!("Display mode")))
                    .child(bar_disp)
                    .child(muted(&tr!("Corner radius")))
                    .child(bar_rad)
                    .child(bar_border)
                    .child(bar_wins)
                    .child(heading(&tr!("Taskbar"), 3))
                    .child(task_enable)
                    .child(muted(&tr!("Edge")))
                    .child(task_edges)
                    .child(muted(&tr!("Display mode")))
                    .child(task_disp)
                    .child(task_dock)
                    .child(heading(&tr!("Start menu"), 3))
                    .child(muted(&tr!("Style")))
                    .child(sm_style_row)
                    .child(sm_search)
                    .child(sm_power)
                    .child(heading(&tr!("Desktop state"), 3))
                    .child(clock_toggle)
                    .child(muted(&tr!("Window layout")))
                    .child(layout_row)
                    .child(muted(&tr!("Open windows (click to toggle)")))
                    .child(app_row)
                    .child(bat_toggle)
                    .child(heading(&tr!("Generated bar.conf"), 3))
                    .child(code_block(&lines)),
            )
    }

    fn popover_anchor(&self, viewport: Size, width: f32, height: f32) -> (f32, f32) {
        let margin = 10.0;
        let bt = if self.panels.bar_enabled {
            self.bar_thickness as f32
        } else {
            0.0
        };
        let edge = if self.panels.bar_enabled {
            self.panels.bar_edge
        } else {
            Edge::Bottom
        };

        let align_h = match self.popover {
            ActivePopover::StartMenu => margin,
            ActivePopover::Clock => ((viewport.width - width) * 0.5).max(margin),
            _ => (viewport.width - width - margin).max(margin),
        };
        let align_v = match self.popover {
            ActivePopover::StartMenu => margin,
            ActivePopover::Clock => ((viewport.height - height) * 0.5).max(margin),
            _ => (viewport.height - height - margin).max(margin),
        };

        match edge {
            Edge::Top => (align_h, bt + margin),
            Edge::Bottom => (
                align_h,
                (viewport.height - bt - height - margin).max(margin),
            ),
            Edge::Left => (bt.max(46.0) + margin, align_v),
            Edge::Right => (
                (viewport.width - bt.max(46.0) - width - margin).max(margin),
                align_v,
            ),
        }
    }

    fn render_popover(&mut self, viewport: Size, colors: &ThemeColors) -> Option<Element> {
        if self.popover == ActivePopover::None {
            return None;
        }
        let theme = self.look.theme();
        let fill = theme.surface_fill();
        let blur = theme.surface_blur();
        let rad = theme.style.radius.min(12.0);

        let (pw, ph, content) = match self.popover {
            ActivePopover::None => return None,
            ActivePopover::StartMenu => self.render_start_menu(colors),
            ActivePopover::Audio => self.render_audio_popover(colors),
            ActivePopover::Network => self.render_network_popover(colors),
            ActivePopover::Battery => self.render_battery_popover(colors),
            ActivePopover::Strata => self.render_strata_popover(colors),
            ActivePopover::Clock => self.render_clock_popover(colors),
        };

        let (x, y) = self.popover_anchor(viewport, pw, ph);
        let backdrop = div()
            .id("sim-popover-backdrop")
            .interactive()
            .absolute(0.0, 0.0)
            .size(viewport.width, viewport.height);
        if backdrop.clicked() {
            self.popover = ActivePopover::None;
        }

        let panel = panel_frame(
            div()
                .id("sim-popover-panel")
                .interactive()
                .absolute(x, y)
                .width(pw)
                .rounded(rad)
                .background(fill)
                .backdrop_blur(blur)
                .border(1.0, colors.border)
                .padding(14.0)
                .child(content),
        );

        Some(div().full_size().child(backdrop).child(panel))
    }

    fn render_start_menu(&mut self, colors: &ThemeColors) -> (f32, f32, Element) {
        let query = self.start_search.text.trim().to_ascii_lowercase();
        let app_meta = |id: &str| -> (String, UiIcon) {
            let icon = match id {
                "terminal" | "ghostty" => UiIcon::Terminal,
                "browser" | "firefox" => UiIcon::Globe,
                "files" => UiIcon::Folder,
                "code" => UiIcon::Code,
                "music" => UiIcon::Music,
                "settings" => UiIcon::Settings,
                _ => UiIcon::AppWindow,
            };
            (Self::app_label(id), icon)
        };

        match self.start_menu.style {
            StartMenuStyle::Windows => {
                let mut body = column().gap(12.0);
                if self.start_menu.show_search {
                    self.start_search.placeholder = tr!("Search apps, files, settings…");
                    body = body.child(text_field(&mut self.start_search));
                }
                body = body.child(
                    row()
                        .align_center()
                        .child(heading(&tr!("Pinned"), 3))
                        .child(spacer())
                        .child(muted(&self.start_menu.title)),
                );

                let pinned: Vec<String> = self
                    .start_menu
                    .pinned
                    .iter()
                    .filter(|id| {
                        query.is_empty()
                            || id.to_ascii_lowercase().contains(&query)
                            || app_meta(id).0.to_ascii_lowercase().contains(&query)
                    })
                    .cloned()
                    .collect();

                let mut grid = column().gap(8.0);
                for chunk in pinned.chunks(3) {
                    let mut line = row().gap(8.0);
                    for app_id in chunk {
                        let (title, glyph) = app_meta(app_id);
                        let tile = div()
                            .id(format!("sim-sm-pin-{app_id}").as_str())
                            .interactive()
                            .width(104.0)
                            .padding_xy(8.0, 10.0)
                            .rounded(8.0)
                            .background(colors.field)
                            .border(1.0, colors.border)
                            .child(
                                column()
                                    .align(Align::Center)
                                    .gap(6.0)
                                    .child(ui_icon_styled(glyph, 20.0, colors.text))
                                    .child(label(title).text_size(11.5).text_color(colors.text)),
                            );
                        if tile.clicked() {
                            if app_id == "settings" {
                                self.popover = ActivePopover::None;
                                self.settings_open = true;
                            } else {
                                self.focus_or_open_app(app_id);
                                self.popover = ActivePopover::None;
                            }
                        }
                        line = line.child(tile);
                    }
                    grid = grid.child(line);
                }
                body = body.child(grid);

                if self.start_menu.show_power {
                    let sim_cfg = btn_outline(&tr!("Simulator settings")).id("sim-sm-settings");
                    if sim_cfg.clicked() {
                        self.popover = ActivePopover::None;
                        self.settings_open = true;
                    }
                    let power_row = row()
                        .align_center()
                        .gap(6.0)
                        .child(sim_cfg)
                        .child(spacer())
                        .child(Self::render_chip(
                            "sim-sm-power",
                            Some(UiIcon::Power),
                            None,
                            ChipLook {
                                fg: colors.danger,
                                bg: colors.field,
                                border: colors.border,
                                radius: 6.0,
                                icon_size: 14.0,
                            },
                        ));
                    body = body.child(separator()).child(power_row);
                }
                (360.0, 310.0, body)
            }
            StartMenuStyle::Mac => {
                let mut list = column().gap(4.0);
                let menu_row = |id: &str, glyph: UiIcon, text: &str, fg: Color| {
                    div()
                        .id(id)
                        .interactive()
                        .full_width()
                        .padding_xy(10.0, 7.0)
                        .rounded(6.0)
                        .background(colors.field)
                        .child(
                            row()
                                .align_center()
                                .gap(8.0)
                                .child(ui_icon_styled(glyph, 14.0, fg))
                                .child(label(text).text_size(12.5).text_color(fg)),
                        )
                };
                let about_text = tr!("About {title}", title = self.start_menu.title);
                let about = menu_row("sim-mac-about", UiIcon::Info, &about_text, colors.text);
                let settings = menu_row(
                    "sim-mac-settings",
                    UiIcon::Settings,
                    &tr!("System Settings…"),
                    colors.text,
                );
                if settings.clicked() {
                    self.popover = ActivePopover::None;
                    self.settings_open = true;
                }
                list = list.child(about).child(settings).child(separator());
                let pinned = self.start_menu.pinned.clone();
                for app_id in pinned.iter().take(4) {
                    let (title, glyph) = app_meta(app_id);
                    let item = menu_row(
                        format!("sim-mac-app-{app_id}").as_str(),
                        glyph,
                        &title,
                        colors.text,
                    );
                    if item.clicked() {
                        self.focus_or_open_app(app_id);
                        self.popover = ActivePopover::None;
                    }
                    list = list.child(item);
                }
                if self.start_menu.show_power {
                    list = list
                        .child(separator())
                        .child(menu_row(
                            "sim-mac-sleep",
                            UiIcon::Moon,
                            &tr!("Sleep"),
                            colors.text,
                        ))
                        .child(menu_row(
                            "sim-mac-restart",
                            UiIcon::Refresh,
                            &tr!("Restart…"),
                            colors.text,
                        ))
                        .child(menu_row(
                            "sim-mac-shutdown",
                            UiIcon::Power,
                            &tr!("Shut Down…"),
                            colors.danger,
                        ));
                }
                (240.0, 320.0, list)
            }
        }
    }

    fn render_audio_popover(&mut self, colors: &ThemeColors) -> (f32, f32, Element) {
        let mut vol = self.audio_percent as f32;
        let vol_slider = slider("sim-audio-vol", &mut vol, 0.0, 100.0);
        self.audio_percent = vol.round().clamp(0.0, 100.0) as u32;
        let mute_toggle = switch_toggle(&tr!("Mute output"), &mut self.audio_muted);
        let mic_toggle = switch_toggle(&tr!("Mute microphone"), &mut self.mic_muted);

        let mut devices = column().gap(5.0);
        for (i, name) in [
            tr!("Built-in Speakers"),
            tr!("Headphones"),
            tr!("HDMI Output"),
        ]
        .into_iter()
        .enumerate()
        {
            let active = self.audio_output == i;
            let item = div()
                .id(format!("sim-audio-dev-{i}").as_str())
                .interactive()
                .full_width()
                .padding_xy(10.0, 6.0)
                .rounded(6.0)
                .background(if active { colors.accent } else { colors.field })
                .child(label(name).text_size(12.0).text_color(if active {
                    colors.on_accent
                } else {
                    colors.text
                }));
            if item.clicked() {
                self.audio_output = i;
            }
            devices = devices.child(item);
        }

        let body = column()
            .gap(10.0)
            .child(
                row()
                    .align_center()
                    .child(heading(&tr!("Sound"), 3))
                    .child(spacer())
                    .child(muted(&format!("{}%", self.audio_percent))),
            )
            .child(vol_slider)
            .child(mute_toggle)
            .child(separator())
            .child(muted(&tr!("Output device")))
            .child(devices)
            .child(separator())
            .child(mic_toggle)
            .child(muted(&tr!("Sound settings (preview)")));
        (290.0, 310.0, body)
    }

    fn render_network_popover(&mut self, colors: &ThemeColors) -> (f32, f32, Element) {
        let wifi_switch = switch_toggle(&tr!("Wi-Fi"), &mut self.wifi_enabled);
        if !self.wifi_enabled && self.network == NetStatus::Wifi {
            self.network = NetStatus::Offline;
        } else if self.wifi_enabled && self.network == NetStatus::Offline {
            self.network = NetStatus::Wifi;
        }

        let status_badge = match self.network {
            NetStatus::Wifi => badge(
                &tr!("Connected · {ssid}", ssid = self.wifi_ssid),
                Tone::Success,
            ),
            NetStatus::Ethernet => badge(&tr!("Ethernet connected"), Tone::Success),
            NetStatus::Offline => badge(&tr!("Offline"), Tone::Neutral),
        };

        let mut nets = column().gap(5.0);
        for name in ["TessNet", "Office-5G", "Guest"] {
            let active = self.network == NetStatus::Wifi && self.wifi_ssid == name;
            let item = div()
                .id(format!("sim-wifi-{name}").as_str())
                .interactive()
                .full_width()
                .padding_xy(10.0, 6.0)
                .rounded(6.0)
                .background(if active { colors.accent } else { colors.field })
                .child(
                    row()
                        .align_center()
                        .gap(8.0)
                        .child(ui_icon_styled(
                            UiIcon::Wifi,
                            13.0,
                            if active {
                                colors.on_accent
                            } else {
                                colors.text
                            },
                        ))
                        .child(label(name).text_size(12.0).text_color(if active {
                            colors.on_accent
                        } else {
                            colors.text
                        })),
                );
            if item.clicked() {
                self.wifi_enabled = true;
                self.network = NetStatus::Wifi;
                self.wifi_ssid = name.into();
            }
            nets = nets.child(item);
        }

        let body = column()
            .gap(10.0)
            .child(
                row()
                    .align_center()
                    .child(heading(&tr!("Network"), 3))
                    .child(spacer())
                    .child(status_badge),
            )
            .child(wifi_switch)
            .child(separator())
            .child(muted(&tr!("Available networks")))
            .child(nets)
            .child(muted(&tr!("Network settings (preview)")));
        (290.0, 270.0, body)
    }

    fn render_battery_popover(&mut self, colors: &ThemeColors) -> (f32, f32, Element) {
        let charge_toggle = switch_toggle(&tr!("Charging (simulated)"), &mut self.battery_charging);
        let mut profiles = row().gap(6.0);
        for (i, (id_name, profile_label)) in [
            ("Saver", tr!("Saver")),
            ("Balanced", tr!("Balanced")),
            ("Perf", tr!("Perf")),
        ]
        .into_iter()
        .enumerate()
        {
            let btn = if self.power_profile == i {
                btn_primary(&profile_label)
            } else {
                btn_outline(&profile_label)
            }
            .id(format!("sim-pwr-{id_name}").as_str());
            if btn.clicked() {
                self.power_profile = i;
            }
            profiles = profiles.child(btn);
        }

        let status = if self.battery_charging {
            tr!("Charging")
        } else {
            tr!("Discharging")
        };
        let body = column()
            .gap(10.0)
            .child(
                row()
                    .align_center()
                    .child(heading(&tr!("Power & Battery"), 3))
                    .child(spacer())
                    .child(
                        label(format!("{}%", self.battery_percent))
                            .text_size(15.0)
                            .text_color(if self.battery_charging {
                                colors.success
                            } else {
                                colors.text
                            })
                            .medium(),
                    ),
            )
            .child(muted(&status))
            .child(charge_toggle)
            .child(separator())
            .child(muted(&tr!("Power profile")))
            .child(profiles)
            .child(muted(&tr!("Power settings (preview)")));
        (280.0, 220.0, body)
    }

    fn render_strata_popover(&mut self, _colors: &ThemeColors) -> (f32, f32, Element) {
        let (label_text, tone) = match self.strata {
            StrataStatus::Running => (tr!("Running"), Tone::Success),
            StrataStatus::Starting => (tr!("Starting…"), Tone::Warning),
            StrataStatus::Error => (tr!("Error"), Tone::Danger),
            StrataStatus::Off => (tr!("Off"), Tone::Neutral),
        };
        let toggle_label = if self.strata == StrataStatus::Running {
            tr!("Stop local model")
        } else {
            tr!("Start local model")
        };
        let toggle = btn_primary(&toggle_label).id("sim-strata-toggle");
        if toggle.clicked() {
            self.strata = if self.strata == StrataStatus::Running {
                StrataStatus::Off
            } else {
                StrataStatus::Running
            };
        }
        let body = column()
            .gap(10.0)
            .child(
                row()
                    .align_center()
                    .child(heading(&tr!("Local AI (Strata)"), 3))
                    .child(spacer())
                    .child(badge(&label_text, tone)),
            )
            .child(muted("tess-strata@owner.service · localhost"))
            .child(toggle)
            .child(muted(&tr!("Press Super + T to open Tess (preview)")));
        (280.0, 170.0, body)
    }

    fn render_clock_popover(&self, colors: &ThemeColors) -> (f32, f32, Element) {
        let mut grid = column().gap(4.0);
        let mut header = row().gap(6.0);
        for day in [
            tr!("Mo"),
            tr!("Tu"),
            tr!("We"),
            tr!("Th"),
            tr!("Fr"),
            tr!("Sa"),
            tr!("Su"),
        ] {
            header = header.child(
                div()
                    .width(28.0)
                    .child(label(day).text_size(10.5).text_color(colors.muted)),
            );
        }
        grid = grid.child(header);
        let mut day = 1_u32;
        for _week in 0..5 {
            let mut r = row().gap(6.0);
            for _col in 0..7 {
                if day <= 31 {
                    let today = day == 20;
                    r =
                        r.child(
                            div()
                                .width(28.0)
                                .padding_xy(4.0, 3.0)
                                .rounded(4.0)
                                .background(if today {
                                    colors.accent
                                } else {
                                    Color::TRANSPARENT
                                })
                                .child(label(day.to_string()).text_size(11.0).text_color(
                                    if today { colors.on_accent } else { colors.text },
                                )),
                        );
                    day += 1;
                } else {
                    r = r.child(div().width(28.0));
                }
            }
            grid = grid.child(r);
        }
        let body = column()
            .gap(10.0)
            .child(label(&self.clock_time).text_size(28.0).medium())
            .child(muted(&self.clock_date))
            .child(separator())
            .child(grid);
        (265.0, 260.0, body)
    }
}

impl View for DesktopSimulator {
    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        if action == TOGGLE_SETTINGS {
            self.settings_open = !self.settings_open;
        }
    }

    fn render(&mut self, cx: &mut Cx) -> Element {
        if Instant::now() >= self.next_clock {
            self.refresh_clock();
        }
        cx.request_redraw_after(self.next_clock.saturating_duration_since(Instant::now()));

        for press in cx.key_presses() {
            if press.key == Key::Meta {
                self.toggle_popover(ActivePopover::StartMenu);
            } else if press.key == Key::Escape && self.popover != ActivePopover::None {
                self.popover = ActivePopover::None;
            }
        }

        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        let colors = theme.colors();
        let fill = theme.surface_fill();
        let viewport = cx.viewport();
        let (top, _bottom, _left, right) = self.insets();

        let windows = self.render_windows(cx, viewport, &colors);
        let config = self.effective_config();

        let bar_el = config
            .bars
            .get("bar")
            .cloned()
            .map(|bar| self.render_bar(&bar, "bar", viewport, &colors, 0.0));
        let same_edge_offset = if self.panels.bar_enabled
            && self.panels.taskbar_enabled
            && self.panels.bar_edge == self.panels.taskbar_edge
        {
            if self.panels.bar_edge.is_vertical() {
                self.bar_thickness.max(46) as f32
            } else {
                self.bar_thickness as f32
            }
        } else {
            0.0
        };
        let taskbar_el = config
            .bars
            .get("taskbar")
            .cloned()
            .map(|tb| self.render_bar(&tb, "taskbar", viewport, &colors, same_edge_offset));

        let clock_widget = self.show_clock_widget.then(|| {
            let cw = 250.0;
            let ch = 104.0;
            let x = (viewport.width - right - cw - 32.0).max(20.0);
            let y = top + 28.0;
            card().absolute(x, y).size(cw, ch).child(
                column()
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .gap(2.0)
                    .child(label(&self.clock_time).text_size(42.0).medium())
                    .child(muted(&self.clock_date)),
            )
        });

        let popover = self.render_popover(viewport, &colors);

        let settings_label = tr!("Simulator settings (Ctrl+,)");
        let settings_btn = Self::render_chip(
            "sim-open-settings",
            Some(UiIcon::Sliders),
            Some(&settings_label),
            ChipLook {
                fg: colors.text,
                bg: fill,
                border: colors.border,
                radius: 8.0,
                icon_size: 14.0,
            },
        )
        .absolute(16.0, (viewport.height - 46.0).max(16.0));
        if settings_btn.clicked() {
            self.settings_open = !self.settings_open;
        }

        let settings_body = if self.settings_open {
            Some(self.render_settings_body())
        } else {
            None
        };
        let mut open = self.settings_open;
        let overlay = presence("sim-settings", open, || {
            let body = settings_body.unwrap_or_else(div);
            let close = btn_primary(&tr!("Done")).id("sim-settings-done");
            if close.clicked() {
                open = false;
            }
            let footer = row().child(spacer()).child(close);
            drawer(
                &tr!("Desktop Simulator"),
                &tr!("Live theme, bar, taskbar and widget settings"),
                true,
                body,
                footer,
                &mut open,
            )
        });
        self.settings_open = open;

        ornate(|| {
            let mut root = div()
                .full_size()
                .background(colors.canvas)
                .shortcut("Ctrl+,", TOGGLE_SETTINGS)
                .clip()
                .children(theme_backdrop(&theme));
            if let Some(clock) = clock_widget {
                root = root.child(clock);
            }
            for win in windows {
                root = root.child(win);
            }
            if let Some(bar) = bar_el {
                root = root.child(bar);
            }
            if let Some(tb) = taskbar_el {
                root = root.child(tb);
            }
            root.child(settings_btn).children(popover).children(overlay)
        })
    }
}

fn main() -> ExitCode {
    tess_ui::i18n::init();
    let mut sim = DesktopSimulator::default();
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("TessOS Desktop Simulator"),
            size: (1280, 760),
            resizable: true,
            ..WindowOptions::default()
        },
        ..AppOptions::default()
    };
    match g1::ui::run(&mut sim, options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("desktop-simulator: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulator_switches_focus_and_generates_valid_bar_conf() {
        let mut sim = DesktopSimulator::default();
        sim.focus_or_open_app("files");
        assert_eq!(sim.active_workspace, 2);
        assert!(sim.apps.iter().any(|a| a.id == "files" && a.focused));

        sim.bar_display = DisplayMode::Both;
        sim.bar_radius = Radius::Px(0);
        let text = tess_bar::format_config(&sim.effective_config());
        let (parsed, problems) = tess_bar::parse(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(parsed.bars["bar"].display, DisplayMode::Both);
        assert_eq!(parsed.bars["bar"].radius, Radius::Px(0));
    }
}
