//! `desktop-simulator`, a normal desktop window that simulates a TessOS session (wallpaper/theme
//! backdrop, interactive windows, `tess-bar` bar and taskbar/dock, wallpaper clock) with a live
//! settings drawer so desktop UI changes can be tested on a development host without a VM.

#![allow(clippy::print_stderr)]

use g1::gpu::WindowOptions;
use g1::ui::{
    Action, Align, AppOptions, Color, Cx, Element, ElementId, Justify, Size, View, column, div,
    label, row, scroll_y, spacer,
};
use g1::uic::{
    LucideIcon, Mode, Seed, ThemeColors, ThemePreset, apply_theme, btn_outline, btn_primary, card,
    checkbox, code_block, drawer, heading, icon_styled, muted, ornate, panel_frame, presence,
    switch_toggle, theme_backdrop,
};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use tess_bar::{BarConfig, BarMode, Config, DisplayMode, Edge, Preset, Radius, SetupPanels};
use tess_ui::{Appearance, Titlebar};

const TOGGLE_SETTINGS: Action = Action::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutMode {
    Floating,
    Tiled,
    Scrolling,
}

impl LayoutMode {
    fn label(self) -> &'static str {
        match self {
            LayoutMode::Floating => "Floating",
            LayoutMode::Tiled => "Tiled",
            LayoutMode::Scrolling => "Scrolling",
        }
    }

    fn next(self) -> LayoutMode {
        match self {
            LayoutMode::Floating => LayoutMode::Tiled,
            LayoutMode::Tiled => LayoutMode::Scrolling,
            LayoutMode::Scrolling => LayoutMode::Floating,
        }
    }

    fn icon(self) -> LucideIcon {
        match self {
            LayoutMode::Floating => LucideIcon::AppWindow,
            LayoutMode::Tiled => LucideIcon::LayoutGrid,
            LayoutMode::Scrolling => LucideIcon::Columns3,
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
    fn label(self) -> &'static str {
        match self {
            NetStatus::Wifi => "Wi-Fi",
            NetStatus::Ethernet => "Ethernet",
            NetStatus::Offline => "Offline",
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
    title: &'static str,
    icon: LucideIcon,
    workspace: i32,
    open: bool,
    focused: bool,
    pos: (f32, f32),
    size: (f32, f32),
    preview_lines: [&'static str; 3],
}

struct DesktopSimulator {
    look: Appearance,
    panels: SetupPanels,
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
    network: NetStatus,
    battery_present: bool,
    battery_charging: bool,
    battery_percent: u32,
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
            network: NetStatus::Wifi,
            battery_present: true,
            battery_charging: false,
            battery_percent: 84,
            apps: vec![
                SimApp {
                    id: "terminal",
                    title: "Ghostty — ~/Dev/TessOS",
                    icon: LucideIcon::Terminal,
                    workspace: 1,
                    open: true,
                    focused: true,
                    pos: (56.0, 48.0),
                    size: (460.0, 290.0),
                    preview_lines: [
                        "thomas@tessos ~/Dev/TessOS $ cargo xtask check",
                        "== cargo fmt --check / clippy / test",
                        "xtask check: all passed",
                    ],
                },
                SimApp {
                    id: "browser",
                    title: "Firefox — TessOS Docs",
                    icon: LucideIcon::Globe,
                    workspace: 1,
                    open: true,
                    focused: false,
                    pos: (430.0, 128.0),
                    size: (490.0, 310.0),
                    preview_lines: [
                        "https://tessos.local/docs/bar",
                        "Modular bar and taskbar supervised by tess-shell.",
                        "Edit ~/.config/tessos/bar.conf for live reload.",
                    ],
                },
                SimApp {
                    id: "files",
                    title: "Files — ~/.config/tessos",
                    icon: LucideIcon::Folder,
                    workspace: 2,
                    open: true,
                    focused: false,
                    pos: (110.0, 80.0),
                    size: (440.0, 270.0),
                    preview_lines: [
                        "bar.conf      desktop.lua",
                        "shell.conf    theme.conf",
                        "themes/       prompt.bash",
                    ],
                },
                SimApp {
                    id: "code",
                    title: "Editor — crates/bar/src/view.rs",
                    icon: LucideIcon::Code,
                    workspace: 1,
                    open: false,
                    focused: false,
                    pos: (220.0, 96.0),
                    size: (470.0, 290.0),
                    preview_lines: [
                        "pub fn render(&mut self, cx: &mut Cx) -> Element {",
                        "    let theme = self.look.theme();",
                        "    ornate(|| panel_frame(surface))",
                    ],
                },
                SimApp {
                    id: "music",
                    title: "Music — Now Playing",
                    icon: LucideIcon::Music,
                    workspace: 2,
                    open: false,
                    focused: false,
                    pos: (280.0, 140.0),
                    size: (380.0, 220.0),
                    preview_lines: [
                        "Playing: Ambient Synthwave Mix",
                        "02:14 ━━━━━━━━━●───── 04:08",
                        "Output: PipeWire Default Sink",
                    ],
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
        config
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

    fn render_chip(
        id: &str,
        glyph: Option<LucideIcon>,
        text: Option<&str>,
        look: ChipLook,
    ) -> Element {
        let icon_only = text.is_none_or(str::is_empty);
        let mut inner = row().align_center().justify(Justify::Center).gap(5.0);
        if let Some(g) = glyph {
            inner = inner.child(icon_styled(g, look.icon_size, look.fg, 1.8));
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
        glyph: LucideIcon,
        text: &str,
        vertical: bool,
    ) -> (Option<LucideIcon>, Option<&str>) {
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
                        let (g, t) = Self::apply_display(
                            bar.display,
                            LucideIcon::LayoutGrid,
                            "Tess",
                            vertical,
                        );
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
                            self.settings_open = !self.settings_open;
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
                            .map(|a| (a.id, a.title, a.icon, a.open, a.focused))
                            .collect();
                        for (app_id, title, glyph, open, focused) in snapshot {
                            if !open && !is_dock {
                                continue;
                            }
                            let short = title.split(" — ").next().unwrap_or(title);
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
                        let (g, t) = Self::apply_display(
                            bar.display,
                            self.layout.icon(),
                            self.layout.label(),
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
                        let (g, t) =
                            Self::apply_display(bar.display, LucideIcon::Sparkles, "AI", vertical);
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
                            self.strata = self.strata.next();
                        }
                        box_el = box_el.child(el);
                    }
                    "clock" => {
                        let text = format!("{}  {}", self.clock_date, self.clock_time);
                        let el = Self::render_chip(
                            &id,
                            if vertical {
                                Some(LucideIcon::Clock)
                            } else {
                                None
                            },
                            if vertical { None } else { Some(&text) },
                            ChipLook {
                                fg: colors.text,
                                bg: Color::TRANSPARENT,
                                border: Color::TRANSPARENT,
                                radius: pill_radius,
                                icon_size,
                            },
                        );
                        box_el = box_el.child(el);
                    }
                    "audio" => {
                        let glyph = if self.audio_muted {
                            LucideIcon::VolumeX
                        } else {
                            LucideIcon::Volume2
                        };
                        let text = if self.audio_muted {
                            "Mute".to_owned()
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
                            self.audio_muted = !self.audio_muted;
                        }
                        box_el = box_el.child(el);
                    }
                    "network" => {
                        let glyph = match self.network {
                            NetStatus::Wifi => LucideIcon::Wifi,
                            NetStatus::Ethernet => LucideIcon::EthernetPort,
                            NetStatus::Offline => LucideIcon::WifiOff,
                        };
                        let fg = if self.network == NetStatus::Offline {
                            colors.muted
                        } else {
                            colors.text
                        };
                        let (g, t) =
                            Self::apply_display(bar.display, glyph, self.network.label(), vertical);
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
                            self.network = self.network.next();
                        }
                        box_el = box_el.child(el);
                    }
                    "battery" => {
                        if self.battery_present {
                            let glyph = if self.battery_charging {
                                LucideIcon::BatteryCharging
                            } else {
                                LucideIcon::BatteryFull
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
                                self.battery_charging = !self.battery_charging;
                            }
                            box_el = box_el.child(el);
                        }
                    }
                    "tray" => {
                        let (g, t) =
                            Self::apply_display(bar.display, LucideIcon::Bell, "Tray", vertical);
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

            let mut win = column()
                .id(format!("sim-win-{}", app.id).as_str())
                .interactive()
                .absolute(wx, wy)
                .size(ww, wh)
                .rounded(self.look.theme().style.radius.min(10.0))
                .background(colors.surface.with_alpha(0.96))
                .border(
                    if app.focused { 2.0 } else { 1.0 },
                    if app.focused {
                        colors.accent
                    } else {
                        colors.border
                    },
                )
                .clip();

            if self.layout == LayoutMode::Floating
                && let Some(titlebar) = self.look.titlebar_preview(cx, app.title)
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
                        .child(icon_styled(app.icon, 14.0, colors.text, 1.8))
                        .child(label(app.title).text_size(12.0).text_color(colors.text)),
                );
            }

            let mut body = column().padding(14.0).gap(6.0);
            for line in app.preview_lines {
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
        let mut preset_row = row().gap(6.0);
        for preset in Preset::ALL {
            let active = self.panels.matching_preset() == Some(preset);
            let btn = if active {
                btn_primary(preset.label())
            } else {
                btn_outline(preset.label())
            };
            if btn.clicked() {
                self.panels = SetupPanels::from_preset(preset);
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
        let dark_toggle = switch_toggle("Dark mode", &mut dark);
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
            let name = match seed {
                Seed::Original => "Original",
                Seed::Blue => "Blue",
                Seed::Teal => "Teal",
                Seed::Violet => "Violet",
                Seed::Orange => "Orange",
                Seed::Green => "Green",
                _ => "Custom",
            };
            let btn = if self.look.seed == seed {
                btn_primary(name)
            } else {
                btn_outline(name)
            }
            .id(format!("sim-seed-{name}").as_str());
            if btn.clicked() {
                self.look.seed = seed;
            }
            seed_row = seed_row.child(btn);
        }

        let mut titlebar_row = row().gap(6.0);
        for (name, tb) in [
            ("As theme", Titlebar::Theme),
            ("Off", Titlebar::Off),
            ("Glass", Titlebar::Preset(ThemePreset::Glass)),
            ("Classic", Titlebar::Preset(ThemePreset::Classic)),
        ] {
            let btn = if self.look.titlebar == tb {
                btn_primary(name)
            } else {
                btn_outline(name)
            }
            .id(format!("sim-tb-{name}").as_str());
            if btn.clicked() {
                self.look.titlebar = tb;
            }
            titlebar_row = titlebar_row.child(btn);
        }

        // Bar controls
        let bar_enable = checkbox("Enable bar", &mut self.panels.bar_enabled);
        let mut bar_edges = row().gap(6.0);
        for edge in Edge::ALL {
            let btn = if self.panels.bar_edge == edge {
                btn_primary(edge.label())
            } else {
                btn_outline(edge.label())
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
            let btn = if self.bar_display == mode {
                btn_primary(mode.name())
            } else {
                btn_outline(mode.name())
            }
            .id(format!("sim-bar-disp-{}", mode.name()).as_str())
            .disabled(!self.panels.bar_enabled);
            if btn.clicked() {
                self.bar_display = mode;
            }
            bar_disp = bar_disp.child(btn);
        }
        let mut bar_rad = row().gap(6.0);
        for (name, rad) in [
            ("Theme", Radius::Theme),
            ("Pill", Radius::Pill),
            ("Square", Radius::Px(0)),
        ] {
            let btn = if self.bar_radius == rad {
                btn_primary(name)
            } else {
                btn_outline(name)
            }
            .id(format!("sim-bar-rad-{name}").as_str())
            .disabled(!self.panels.bar_enabled);
            if btn.clicked() {
                self.bar_radius = rad;
            }
            bar_rad = bar_rad.child(btn);
        }
        let bar_border = checkbox("Outline border", &mut self.bar_border);
        let bar_wins = checkbox("Open windows in bar", &mut self.panels.windows_in_bar)
            .disabled(!self.panels.bar_enabled);

        // Taskbar controls
        let task_enable = checkbox("Enable taskbar", &mut self.panels.taskbar_enabled);
        let mut task_edges = row().gap(6.0);
        for edge in Edge::ALL {
            let btn = if self.panels.taskbar_edge == edge {
                btn_primary(edge.label())
            } else {
                btn_outline(edge.label())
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
            let btn = if self.taskbar_display == mode {
                btn_primary(mode.name())
            } else {
                btn_outline(mode.name())
            }
            .id(format!("sim-task-disp-{}", mode.name()).as_str())
            .disabled(!self.panels.taskbar_enabled);
            if btn.clicked() {
                self.taskbar_display = mode;
            }
            task_disp = task_disp.child(btn);
        }
        let task_dock = checkbox("Floating dock style", &mut self.panels.taskbar_dock)
            .disabled(!self.panels.taskbar_enabled);

        // Desktop state & widgets
        let clock_toggle = checkbox("Wallpaper clock widget", &mut self.show_clock_widget);
        let mut layout_row = row().gap(6.0);
        for mode in [
            LayoutMode::Floating,
            LayoutMode::Tiled,
            LayoutMode::Scrolling,
        ] {
            let btn = if self.layout == mode {
                btn_primary(mode.label())
            } else {
                btn_outline(mode.label())
            }
            .id(format!("sim-layout-{}", mode.label()).as_str());
            if btn.clicked() {
                self.layout = mode;
            }
            layout_row = layout_row.child(btn);
        }

        let mut app_row = row().gap(6.0);
        let app_list: Vec<_> = self.apps.iter().map(|a| (a.id, a.open)).collect();
        for (id, open) in app_list {
            let btn = if open {
                btn_primary(id)
            } else {
                btn_outline(id)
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

        let bat_toggle = checkbox("Show battery module", &mut self.battery_present);

        let generated = tess_bar::format_config(&self.effective_config());
        let lines: Vec<&str> = generated.lines().take(28).collect();

        scroll_y(ElementId::new("sim-settings-scroll"))
            .full_size()
            .child(
                column()
                    .padding(14.0)
                    .gap(14.0)
                    .child(heading("Presets", 3))
                    .child(preset_row)
                    .child(heading("Theme", 3))
                    .child(dark_toggle)
                    .child(themes_col)
                    .child(muted("Seed color"))
                    .child(seed_row)
                    .child(muted("Floating title bars"))
                    .child(titlebar_row)
                    .child(heading("Bar", 3))
                    .child(bar_enable)
                    .child(muted("Edge"))
                    .child(bar_edges)
                    .child(muted("Display mode"))
                    .child(bar_disp)
                    .child(muted("Corner radius"))
                    .child(bar_rad)
                    .child(bar_border)
                    .child(bar_wins)
                    .child(heading("Taskbar", 3))
                    .child(task_enable)
                    .child(muted("Edge"))
                    .child(task_edges)
                    .child(muted("Display mode"))
                    .child(task_disp)
                    .child(task_dock)
                    .child(heading("Desktop state", 3))
                    .child(clock_toggle)
                    .child(muted("Window layout"))
                    .child(layout_row)
                    .child(muted("Open windows (click to toggle)"))
                    .child(app_row)
                    .child(bat_toggle)
                    .child(heading("Generated bar.conf", 3))
                    .child(code_block(&lines)),
            )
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

        let theme = self.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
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

        let settings_btn = Self::render_chip(
            "sim-open-settings",
            Some(LucideIcon::Sliders),
            Some("Simulator settings (Ctrl+,)"),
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
            let close = btn_primary("Done").id("sim-settings-done");
            if close.clicked() {
                open = false;
            }
            let footer = row().child(spacer()).child(close);
            drawer(
                "Desktop Simulator",
                "Live theme, bar, taskbar and widget settings",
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
            root.child(settings_btn).children(overlay)
        })
    }
}

fn main() -> ExitCode {
    if let Err(e) = tess_ui::avoid_broken_vulkan() {
        eprintln!("desktop-simulator: {e}");
        return ExitCode::FAILURE;
    }
    let mut sim = DesktopSimulator::default();
    let options = AppOptions {
        window: WindowOptions {
            title: "TessOS Desktop Simulator".into(),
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
