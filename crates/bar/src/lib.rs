//! Configuration for `tess-bar`, shared with `tess-setup` so first-login choices write the same
//! `bar.conf` and `shell.conf` sections that the bar reads.

use std::collections::BTreeMap;

/// Screen edge a bar or taskbar sits against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];

    pub fn name(self) -> &'static str {
        match self {
            Edge::Top => "top",
            Edge::Bottom => "bottom",
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Edge::Top => "Top",
            Edge::Bottom => "Bottom",
            Edge::Left => "Left",
            Edge::Right => "Right",
        }
    }

    pub fn parse(value: &str) -> Option<Edge> {
        match value.trim().to_ascii_lowercase().as_str() {
            "top" => Some(Edge::Top),
            "bottom" => Some(Edge::Bottom),
            "left" => Some(Edge::Left),
            "right" => Some(Edge::Right),
            _ => None,
        }
    }

    pub fn is_vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

/// Whether a bar stretches across the whole edge or floats as a centered dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarMode {
    #[default]
    Bar,
    Dock,
}

impl BarMode {
    pub fn name(self) -> &'static str {
        match self {
            BarMode::Bar => "bar",
            BarMode::Dock => "dock",
        }
    }

    pub fn parse(value: &str) -> Option<BarMode> {
        match value.trim().to_ascii_lowercase().as_str() {
            "bar" => Some(BarMode::Bar),
            "dock" => Some(BarMode::Dock),
            _ => None,
        }
    }
}

/// Corner radius of a bar surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Radius {
    #[default]
    Theme,
    Pill,
    Px(u32),
}

impl Radius {
    pub fn format(self) -> String {
        match self {
            Radius::Theme => "theme".into(),
            Radius::Pill => "pill".into(),
            Radius::Px(px) => px.to_string(),
        }
    }

    pub fn parse(value: &str) -> Option<Radius> {
        match value.trim().to_ascii_lowercase().as_str() {
            "theme" => Some(Radius::Theme),
            "pill" => Some(Radius::Pill),
            other => other.parse::<u32>().ok().map(Radius::Px),
        }
    }
}

/// Exclusive zone behaviour along the anchored edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Exclusive {
    /// Reserves the bar's thickness plus its edge margin.
    #[default]
    Auto,
    /// Reserves nothing; windows may overlap.
    Off,
    /// Explicit pixel reservation (including `-1` to overlap other exclusive surfaces).
    Px(i32),
}

impl Exclusive {
    pub fn format(self) -> String {
        match self {
            Exclusive::Auto => "true".into(),
            Exclusive::Off => "false".into(),
            Exclusive::Px(px) => px.to_string(),
        }
    }

    pub fn parse(value: &str) -> Option<Exclusive> {
        match value.trim().to_ascii_lowercase().as_str() {
            "true" | "auto" | "yes" => Some(Exclusive::Auto),
            "false" | "off" | "no" => Some(Exclusive::Off),
            other => other.parse::<i32>().ok().map(Exclusive::Px),
        }
    }

    pub fn pixels(self, thickness: u32, margin: (i32, i32), edge: Edge) -> i32 {
        match self {
            Exclusive::Auto => {
                let edge_margin = if edge.is_vertical() {
                    margin.0.max(0)
                } else {
                    margin.1.max(0)
                };
                thickness as i32 + edge_margin
            }
            Exclusive::Off => 0,
            Exclusive::Px(px) => px,
        }
    }
}

/// Whether a bar or module shows icons only, both icons and text, or text only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    #[default]
    Icon,
    Both,
    Text,
}

impl DisplayMode {
    pub fn name(self) -> &'static str {
        match self {
            DisplayMode::Icon => "icon",
            DisplayMode::Both => "both",
            DisplayMode::Text => "text",
        }
    }

    pub fn parse(value: &str) -> Option<DisplayMode> {
        match value.trim().to_ascii_lowercase().as_str() {
            "icon" | "icons" => Some(DisplayMode::Icon),
            "both" | "icon-text" => Some(DisplayMode::Both),
            "text" | "label" => Some(DisplayMode::Text),
            _ => None,
        }
    }
}

/// Settings for one bar or taskbar section (for example `[bar]` or `[taskbar]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarConfig {
    pub edge: Edge,
    pub mode: BarMode,
    pub display: DisplayMode,
    /// Height for a horizontal bar, or width for a vertical bar, in logical pixels.
    pub thickness: u32,
    /// Optional fixed length along the edge; `0` spans the edge in bar mode or uses a default dock
    /// width in dock mode.
    pub length: u32,
    pub exclusive: Exclusive,
    /// Outer margin `(x, y)` in logical pixels.
    pub margin: (i32, i32),
    /// Inner padding `(x, y)` in logical pixels.
    pub padding: (u32, u32),
    pub gap: u32,
    pub radius: Radius,
    pub border: bool,
    pub transparent: bool,
    pub start: Vec<String>,
    pub center: Vec<String>,
    pub end: Vec<String>,
}

impl Default for BarConfig {
    fn default() -> BarConfig {
        BarConfig {
            edge: Edge::Top,
            mode: BarMode::Bar,
            display: DisplayMode::Icon,
            thickness: 34,
            length: 0,
            exclusive: Exclusive::Auto,
            margin: (0, 0),
            padding: (10, 4),
            gap: 6,
            radius: Radius::Theme,
            border: true,
            transparent: false,
            start: vec![
                "menu".into(),
                "workspaces".into(),
                "layout".into(),
                "strata".into(),
            ],
            center: vec!["clock".into()],
            end: vec![
                "tray".into(),
                "audio".into(),
                "network".into(),
                "battery".into(),
                "power".into(),
            ],
        }
    }
}

/// Settings for a built-in module or a user-defined external script module (`[module.<name>]`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleConfig {
    pub display: Option<DisplayMode>,
    pub label: Option<String>,
    pub icon: Option<String>,
    pub format: Option<String>,
    pub exec: Option<String>,
    pub interval: Option<u64>,
    pub on_click: Option<String>,
    pub on_right_click: Option<String>,
    pub on_middle_click: Option<String>,
    pub on_scroll_up: Option<String>,
    pub on_scroll_down: Option<String>,
    pub scope: Option<String>,
    pub pinned: Vec<String>,
    pub max_chars: Option<usize>,
    pub step: Option<u32>,
    pub show_name: Option<bool>,
    pub show_empty: Option<bool>,
    pub always_show: Option<bool>,
    pub extra: BTreeMap<String, String>,
}

/// Layout style of the start menu opened from the bar's `menu` button or Super key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartMenuStyle {
    /// Search bar, pinned app grid and power footer (Windows-like).
    #[default]
    Windows,
    /// Compact system menu list (macOS-like).
    Mac,
}

impl StartMenuStyle {
    pub fn name(self) -> &'static str {
        match self {
            StartMenuStyle::Windows => "windows",
            StartMenuStyle::Mac => "mac",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StartMenuStyle::Windows => "Windows",
            StartMenuStyle::Mac => "macOS",
        }
    }

    pub fn parse(value: &str) -> Option<StartMenuStyle> {
        match value.trim().to_ascii_lowercase().as_str() {
            "windows" | "grid" => Some(StartMenuStyle::Windows),
            "mac" | "macos" | "list" => Some(StartMenuStyle::Mac),
            _ => None,
        }
    }
}

/// Settings for `[start_menu]` in `bar.conf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartMenuConfig {
    pub style: StartMenuStyle,
    pub title: String,
    pub pinned: Vec<String>,
    pub show_search: bool,
    pub show_power: bool,
}

impl Default for StartMenuConfig {
    fn default() -> StartMenuConfig {
        StartMenuConfig {
            style: StartMenuStyle::Windows,
            title: "TessOS".into(),
            pinned: vec![
                "terminal".into(),
                "browser".into(),
                "files".into(),
                "code".into(),
                "music".into(),
                "settings".into(),
            ],
            show_search: true,
            show_power: true,
        }
    }
}

/// Parsed `~/.config/tessos/bar.conf`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub bars: BTreeMap<String, BarConfig>,
    pub modules: BTreeMap<String, ModuleConfig>,
    pub start_menu: StartMenuConfig,
}

/// Setup presets for the bar and taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    /// Top menu bar plus a floating bottom dock for open windows and pinned apps.
    #[default]
    Mac,
    /// Single bottom bar with menu, open windows, workspaces, tray and status.
    Windows,
    /// Single full-width top bar with all status modules and no separate taskbar.
    TopBar,
    /// Neither bar nor taskbar enabled.
    None,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Mac, Preset::Windows, Preset::TopBar, Preset::None];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Mac => "Top bar + bottom dock",
            Preset::Windows => "Bottom taskbar",
            Preset::TopBar => "Top bar only",
            Preset::None => "Off",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Preset::Mac => "macOS-style top bar with a centered bottom dock for open windows",
            Preset::Windows => {
                "Windows-style single bottom bar with menu, open windows, tray and clock"
            }
            Preset::TopBar => "Minimal edge-to-edge top bar with workspaces, status and clock",
            Preset::None => "Clean desktop with no bar or taskbar",
        }
    }
}

/// Choices made in desktop setup for enabling and positioning the bar and taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupPanels {
    pub bar_enabled: bool,
    pub bar_edge: Edge,
    pub taskbar_enabled: bool,
    pub taskbar_edge: Edge,
    pub taskbar_dock: bool,
    pub windows_in_bar: bool,
}

impl Default for SetupPanels {
    fn default() -> SetupPanels {
        SetupPanels::from_preset(Preset::Mac)
    }
}

impl SetupPanels {
    pub fn from_preset(preset: Preset) -> SetupPanels {
        match preset {
            Preset::Mac => SetupPanels {
                bar_enabled: true,
                bar_edge: Edge::Top,
                taskbar_enabled: true,
                taskbar_edge: Edge::Bottom,
                taskbar_dock: true,
                windows_in_bar: false,
            },
            Preset::Windows => SetupPanels {
                bar_enabled: true,
                bar_edge: Edge::Bottom,
                taskbar_enabled: false,
                taskbar_edge: Edge::Bottom,
                taskbar_dock: false,
                windows_in_bar: true,
            },
            Preset::TopBar => SetupPanels {
                bar_enabled: true,
                bar_edge: Edge::Top,
                taskbar_enabled: false,
                taskbar_edge: Edge::Bottom,
                taskbar_dock: true,
                windows_in_bar: false,
            },
            Preset::None => SetupPanels {
                bar_enabled: false,
                bar_edge: Edge::Top,
                taskbar_enabled: false,
                taskbar_edge: Edge::Bottom,
                taskbar_dock: true,
                windows_in_bar: false,
            },
        }
    }

    pub fn matching_preset(self) -> Option<Preset> {
        Preset::ALL
            .into_iter()
            .find(|&preset| SetupPanels::from_preset(preset) == self)
    }

    /// Generates `bar.conf` contents for these setup choices.
    pub fn to_config(self) -> Config {
        let mut config = Config::default();
        if self.bar_enabled {
            let bar = if self.windows_in_bar {
                BarConfig {
                    edge: self.bar_edge,
                    mode: BarMode::Bar,
                    thickness: 40,
                    start: vec!["menu".into(), "workspaces".into(), "windows".into()],
                    center: Vec::new(),
                    end: vec![
                        "layout".into(),
                        "strata".into(),
                        "tray".into(),
                        "audio".into(),
                        "network".into(),
                        "battery".into(),
                        "clock".into(),
                        "power".into(),
                    ],
                    ..BarConfig::default()
                }
            } else {
                BarConfig {
                    edge: self.bar_edge,
                    ..BarConfig::default()
                }
            };
            config.bars.insert("bar".into(), bar);
        }
        if self.taskbar_enabled {
            let taskbar = BarConfig {
                edge: self.taskbar_edge,
                mode: if self.taskbar_dock {
                    BarMode::Dock
                } else {
                    BarMode::Bar
                },
                display: DisplayMode::Icon,
                thickness: 46,
                length: 0,
                exclusive: Exclusive::Auto,
                margin: if self.taskbar_dock { (0, 8) } else { (0, 0) },
                padding: (10, 6),
                gap: 6,
                radius: if self.taskbar_dock {
                    Radius::Pill
                } else {
                    Radius::Theme
                },
                border: true,
                transparent: self.taskbar_dock,
                start: Vec::new(),
                center: vec!["windows".into()],
                end: Vec::new(),
            };
            config.bars.insert("taskbar".into(), taskbar);
        }
        config.modules.insert(
            "menu".into(),
            ModuleConfig {
                label: Some("Tess".into()),
                icon: Some("layout-grid".into()),
                on_click: Some("tess-shell toggle search".into()),
                on_right_click: Some("ghostty".into()),
                ..ModuleConfig::default()
            },
        );
        config.modules.insert(
            "windows".into(),
            ModuleConfig {
                scope: Some("monitor".into()),
                pinned: vec!["ghostty".into()],
                max_chars: Some(22),
                ..ModuleConfig::default()
            },
        );
        config.start_menu = StartMenuConfig {
            style: if self.matching_preset() == Some(Preset::Mac) {
                StartMenuStyle::Mac
            } else {
                StartMenuStyle::Windows
            },
            ..StartMenuConfig::default()
        };
        config
    }
}

fn parse_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_pair_i32(value: &str) -> Option<(i32, i32)> {
    let mut parts = value.split_whitespace().map(str::parse::<i32>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) => Some((x, y)),
        _ => None,
    }
}

fn parse_pair_u32(value: &str) -> Option<(u32, u32)> {
    let mut parts = value.split_whitespace().map(str::parse::<u32>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) => Some((x, y)),
        _ => None,
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Some(true),
        "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// Parses `bar.conf`, returning the config and any invalid lines that were skipped.
pub fn parse(text: &str) -> (Config, Vec<String>) {
    enum Section {
        None,
        Bar(String),
        Module(String),
        StartMenu,
    }

    let mut config = Config::default();
    let mut problems = Vec::new();
    let mut current = Section::None;

    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut wrong = |msg: String| problems.push(format!("line {}: {msg}", index + 1));
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = header.trim();
            if name == "start_menu" {
                current = Section::StartMenu;
            } else if let Some(module) = name.strip_prefix("module.") {
                let module = module.trim();
                if module.is_empty() {
                    wrong("empty module name".into());
                    current = Section::None;
                } else {
                    config.modules.entry(module.into()).or_default();
                    current = Section::Module(module.into());
                }
            } else if name.is_empty() {
                wrong("empty section name".into());
                current = Section::None;
            } else {
                config.bars.entry(name.into()).or_default();
                current = Section::Bar(name.into());
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            wrong("expected `key = value`".into());
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match &current {
            Section::None => wrong(format!("`{key}` is outside any section")),
            Section::Bar(name) => {
                let bar = config.bars.entry(name.clone()).or_default();
                match key {
                    "edge" => match Edge::parse(value) {
                        Some(edge) => bar.edge = edge,
                        None => wrong(format!("`{value}` is no edge")),
                    },
                    "mode" => match BarMode::parse(value) {
                        Some(mode) => bar.mode = mode,
                        None => wrong(format!("`{value}` is no mode")),
                    },
                    "display" => match DisplayMode::parse(value) {
                        Some(display) => bar.display = display,
                        None => wrong(format!("`{value}` is no display mode (icon, both, text)")),
                    },
                    "thickness" => match value.parse::<u32>() {
                        Ok(px) if (16..=200).contains(&px) => bar.thickness = px,
                        _ => wrong(format!("`{value}` is no thickness (16..200)")),
                    },
                    "length" => match value.parse::<u32>() {
                        Ok(px) => bar.length = px,
                        Err(_) => wrong(format!("`{value}` is no length")),
                    },
                    "exclusive" => match Exclusive::parse(value) {
                        Some(ex) => bar.exclusive = ex,
                        None => wrong(format!("`{value}` is no exclusive value")),
                    },
                    "margin" => match parse_pair_i32(value) {
                        Some(pair) => bar.margin = pair,
                        None => wrong(format!("`{value}` is no margin")),
                    },
                    "padding" => match parse_pair_u32(value) {
                        Some(pair) => bar.padding = pair,
                        None => wrong(format!("`{value}` is no padding")),
                    },
                    "gap" => match value.parse::<u32>() {
                        Ok(px) => bar.gap = px,
                        Err(_) => wrong(format!("`{value}` is no gap")),
                    },
                    "radius" => match Radius::parse(value) {
                        Some(radius) => bar.radius = radius,
                        None => wrong(format!("`{value}` is no radius")),
                    },
                    "border" => match parse_bool(value) {
                        Some(flag) => bar.border = flag,
                        None => wrong(format!("`{value}` is no boolean")),
                    },
                    "transparent" => match parse_bool(value) {
                        Some(flag) => bar.transparent = flag,
                        None => wrong(format!("`{value}` is no boolean")),
                    },
                    "start" => bar.start = parse_list(value),
                    "center" => bar.center = parse_list(value),
                    "end" => bar.end = parse_list(value),
                    _ => wrong(format!("unknown bar setting `{key}`")),
                }
            }
            Section::Module(name) => {
                let module = config.modules.entry(name.clone()).or_default();
                match key {
                    "display" => match DisplayMode::parse(value) {
                        Some(display) => module.display = Some(display),
                        None => wrong(format!("`{value}` is no display mode (icon, both, text)")),
                    },
                    "label" => module.label = Some(value.into()),
                    "icon" => module.icon = Some(value.into()),
                    "format" => module.format = Some(value.into()),
                    "exec" => module.exec = Some(value.into()),
                    "interval" => match value.parse::<u64>() {
                        Ok(secs) if secs > 0 => module.interval = Some(secs),
                        _ => wrong(format!("`{value}` is no positive interval")),
                    },
                    "on_click" => module.on_click = Some(value.into()),
                    "on_right_click" => module.on_right_click = Some(value.into()),
                    "on_middle_click" => module.on_middle_click = Some(value.into()),
                    "on_scroll_up" => module.on_scroll_up = Some(value.into()),
                    "on_scroll_down" => module.on_scroll_down = Some(value.into()),
                    "scope" => module.scope = Some(value.into()),
                    "pinned" => module.pinned = parse_list(value),
                    "max_chars" => match value.parse::<usize>() {
                        Ok(n) if n > 0 => module.max_chars = Some(n),
                        _ => wrong(format!("`{value}` is no max_chars")),
                    },
                    "step" => match value.parse::<u32>() {
                        Ok(n) if (1..=50).contains(&n) => module.step = Some(n),
                        _ => wrong(format!("`{value}` is no step (1..50)")),
                    },
                    "show_name" => match parse_bool(value) {
                        Some(flag) => module.show_name = Some(flag),
                        None => wrong(format!("`{value}` is no boolean")),
                    },
                    "show_empty" => match parse_bool(value) {
                        Some(flag) => module.show_empty = Some(flag),
                        None => wrong(format!("`{value}` is no boolean")),
                    },
                    "always_show" => match parse_bool(value) {
                        Some(flag) => module.always_show = Some(flag),
                        None => wrong(format!("`{value}` is no boolean")),
                    },
                    _ => {
                        module.extra.insert(key.into(), value.into());
                    }
                }
            }
            Section::StartMenu => match key {
                "style" => match StartMenuStyle::parse(value) {
                    Some(style) => config.start_menu.style = style,
                    None => wrong(format!("`{value}` is no start_menu style (windows, mac)")),
                },
                "title" => config.start_menu.title = value.into(),
                "pinned" => config.start_menu.pinned = parse_list(value),
                "show_search" => match parse_bool(value) {
                    Some(flag) => config.start_menu.show_search = flag,
                    None => wrong(format!("`{value}` is no boolean")),
                },
                "show_power" => match parse_bool(value) {
                    Some(flag) => config.start_menu.show_power = flag,
                    None => wrong(format!("`{value}` is no boolean")),
                },
                _ => wrong(format!("unknown start_menu setting `{key}`")),
            },
        }
    }

    (config, problems)
}

/// Serializes `config` into `bar.conf` INI text.
pub fn format_config(config: &Config) -> String {
    let mut out = String::from(
        "# TessOS bar and taskbar configuration.\n\
         # Each [section] matches a section in shell.conf (for example [bar] or [taskbar]).\n\
         # Built-in modules: menu, workspaces, windows, clock, tray, audio, network, battery,\n\
         #   layout, strata, power, separator, spacer.\n\
         # Custom modules: add [module.<name>] with `exec`, `interval`, `on_click`, etc.\n",
    );

    for (name, bar) in &config.bars {
        out.push('\n');
        out.push_str(&format!("[{name}]\n"));
        out.push_str(&format!("edge = {}\n", bar.edge.name()));
        out.push_str(&format!("mode = {}\n", bar.mode.name()));
        out.push_str(&format!("display = {}\n", bar.display.name()));
        out.push_str(&format!("thickness = {}\n", bar.thickness));
        if bar.length > 0 {
            out.push_str(&format!("length = {}\n", bar.length));
        }
        out.push_str(&format!("exclusive = {}\n", bar.exclusive.format()));
        out.push_str(&format!("margin = {} {}\n", bar.margin.0, bar.margin.1));
        out.push_str(&format!("padding = {} {}\n", bar.padding.0, bar.padding.1));
        out.push_str(&format!("gap = {}\n", bar.gap));
        out.push_str(&format!("radius = {}\n", bar.radius.format()));
        out.push_str(&format!("border = {}\n", bar.border));
        out.push_str(&format!("transparent = {}\n", bar.transparent));
        out.push_str(&format!("start = {}\n", bar.start.join(", ")));
        out.push_str(&format!("center = {}\n", bar.center.join(", ")));
        out.push_str(&format!("end = {}\n", bar.end.join(", ")));
    }

    for (name, module) in &config.modules {
        out.push('\n');
        out.push_str(&format!("[module.{name}]\n"));
        if let Some(v) = module.display {
            out.push_str(&format!("display = {}\n", v.name()));
        }
        if let Some(v) = &module.label {
            out.push_str(&format!("label = {v}\n"));
        }
        if let Some(v) = &module.icon {
            out.push_str(&format!("icon = {v}\n"));
        }
        if let Some(v) = &module.format {
            out.push_str(&format!("format = {v}\n"));
        }
        if let Some(v) = &module.exec {
            out.push_str(&format!("exec = {v}\n"));
        }
        if let Some(v) = module.interval {
            out.push_str(&format!("interval = {v}\n"));
        }
        if let Some(v) = &module.on_click {
            out.push_str(&format!("on_click = {v}\n"));
        }
        if let Some(v) = &module.on_right_click {
            out.push_str(&format!("on_right_click = {v}\n"));
        }
        if let Some(v) = &module.on_middle_click {
            out.push_str(&format!("on_middle_click = {v}\n"));
        }
        if let Some(v) = &module.on_scroll_up {
            out.push_str(&format!("on_scroll_up = {v}\n"));
        }
        if let Some(v) = &module.on_scroll_down {
            out.push_str(&format!("on_scroll_down = {v}\n"));
        }
        if let Some(v) = &module.scope {
            out.push_str(&format!("scope = {v}\n"));
        }
        if !module.pinned.is_empty() {
            out.push_str(&format!("pinned = {}\n", module.pinned.join(", ")));
        }
        if let Some(v) = module.max_chars {
            out.push_str(&format!("max_chars = {v}\n"));
        }
        if let Some(v) = module.step {
            out.push_str(&format!("step = {v}\n"));
        }
        if let Some(v) = module.show_name {
            out.push_str(&format!("show_name = {v}\n"));
        }
        if let Some(v) = module.show_empty {
            out.push_str(&format!("show_empty = {v}\n"));
        }
        if let Some(v) = module.always_show {
            out.push_str(&format!("always_show = {v}\n"));
        }
        for (k, v) in &module.extra {
            out.push_str(&format!("{k} = {v}\n"));
        }
    }

    out.push('\n');
    out.push_str("[start_menu]\n");
    out.push_str(&format!("style = {}\n", config.start_menu.style.name()));
    out.push_str(&format!("title = {}\n", config.start_menu.title));
    out.push_str(&format!(
        "pinned = {}\n",
        config.start_menu.pinned.join(", ")
    ));
    out.push_str(&format!(
        "show_search = {}\n",
        config.start_menu.show_search
    ));
    out.push_str(&format!("show_power = {}\n", config.start_menu.show_power));

    out
}

/// Updates `shell.conf` so `[bar]` and `[taskbar]` match `panels`, keeping all other sections and
/// comments intact.
pub fn update_shell_conf(existing: &str, panels: SetupPanels) -> String {
    let mut kept = Vec::new();
    let mut skip = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if let Some(header) = trimmed.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = header.trim();
            skip = name == "bar" || name == "taskbar";
            if skip {
                // Drop a single blank line that immediately preceded the replaced section.
                if kept.last().is_some_and(|l: &String| l.trim().is_empty()) {
                    kept.pop();
                }
                continue;
            }
        }
        if !skip {
            kept.push(line.to_owned());
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }

    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }

    if panels.bar_enabled {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!(
            "[bar]\nwidget = bar\nmonitor = all\nlayer = top\nanchor = {}\n",
            panels.bar_edge.name()
        ));
    }

    if panels.taskbar_enabled {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!(
            "[taskbar]\nwidget = bar\nmonitor = all\nlayer = top\nanchor = {}\n",
            panels.taskbar_edge.name()
        ));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_round_trip_through_bar_conf() {
        for preset in Preset::ALL {
            let panels = SetupPanels::from_preset(preset);
            assert_eq!(panels.matching_preset(), Some(preset));
            let config = panels.to_config();
            let text = format_config(&config);
            let (parsed, problems) = parse(&text);
            assert!(problems.is_empty(), "{preset:?}: {problems:?}");
            assert_eq!(parsed, config);
        }
    }

    #[test]
    fn custom_module_parses_all_fields() {
        let text = "\
[bar]
edge = top
mode = bar
thickness = 32
radius = 0
start = layout, workspaces, win11-vm
center =
end = clock

[module.win11-vm]
label = Win11
icon = monitor
exec = ~/.config/umbriel/win11-vm.sh status
interval = 3
on_click = ~/.config/umbriel/win11-vm.sh toggle
";
        let (config, problems) = parse(text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.bars["bar"].radius, Radius::Px(0));
        assert_eq!(
            config.bars["bar"].start,
            vec!["layout", "workspaces", "win11-vm"]
        );
        assert!(config.bars["bar"].center.is_empty());
        let vm = &config.modules["win11-vm"];
        assert_eq!(vm.label.as_deref(), Some("Win11"));
        assert_eq!(vm.icon.as_deref(), Some("monitor"));
        assert_eq!(vm.interval, Some(3));
        assert_eq!(
            vm.on_click.as_deref(),
            Some("~/.config/umbriel/win11-vm.sh toggle")
        );
    }

    #[test]
    fn update_shell_conf_preserves_other_widgets() {
        let existing = "\
# comment
[clock]
monitor = all
anchor = top-right

[bar]
widget = bar
anchor = top
";
        let updated = update_shell_conf(existing, SetupPanels::from_preset(Preset::Mac));
        assert!(updated.contains("[clock]"));
        assert!(updated.contains("[bar]"));
        assert!(updated.contains("[taskbar]"));

        let removed = update_shell_conf(&updated, SetupPanels::from_preset(Preset::None));
        assert!(removed.contains("[clock]"));
        assert!(!removed.contains("[bar]"));
        assert!(!removed.contains("[taskbar]"));
    }
}
