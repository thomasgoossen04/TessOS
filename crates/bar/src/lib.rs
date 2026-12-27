//! Configuration for `tess-bar`, shared with `tess-setup` so first-login choices write the same
//! `bar.conf` and `shell.conf` sections that the bar reads, and the Wi-Fi, wired and Bluetooth
//! controls the bar's popups share with the settings app.

pub mod audio;
pub mod backlight;
pub mod battery;
pub mod bluetooth;
mod blur;
mod gaps;
pub mod icons;
pub mod oled;
pub mod preview;
pub mod profiles;
mod props;
pub mod quiet;
pub mod theme;
pub mod wifi;
pub mod wired;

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

/// How a bar draws its modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModuleStyle {
    /// Modules sit on the bar and light up under the mouse.
    #[default]
    Flat,
    /// Each module is a bordered chip.
    Chips,
}

impl ModuleStyle {
    pub fn name(self) -> &'static str {
        match self {
            ModuleStyle::Flat => "flat",
            ModuleStyle::Chips => "chips",
        }
    }

    pub fn parse(value: &str) -> Option<ModuleStyle> {
        match value.trim().to_ascii_lowercase().as_str() {
            "flat" => Some(ModuleStyle::Flat),
            "chips" | "chip" => Some(ModuleStyle::Chips),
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
    pub style: ModuleStyle,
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
            style: ModuleStyle::Flat,
            thickness: 36,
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
                "settings".into(),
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

    /// The preset that looks like these choices. What a panel that is off would look like doesn't
    /// count.
    pub fn matching_preset(self) -> Option<Preset> {
        let visible = |panels: SetupPanels| {
            (
                panels
                    .bar_enabled
                    .then_some((panels.bar_edge, panels.windows_in_bar)),
                panels
                    .taskbar_enabled
                    .then_some((panels.taskbar_edge, panels.taskbar_dock)),
            )
        };
        Preset::ALL
            .into_iter()
            .find(|&preset| visible(SetupPanels::from_preset(preset)) == visible(self))
    }

    /// The choices that `bar.conf` and `shell.conf` hold. A panel is on when `shell.conf` shows
    /// it; `bar.conf` may keep the settings of one that is off.
    pub fn read(bar_conf: &str, shell_conf: &str) -> SetupPanels {
        let bars = parse(bar_conf).0.bars;
        let mut panels = SetupPanels {
            bar_enabled: shell_shows(shell_conf, "bar"),
            taskbar_enabled: shell_shows(shell_conf, "taskbar"),
            ..SetupPanels::default()
        };
        if let Some(bar) = bars.get("bar") {
            panels.bar_edge = bar.edge;
            panels.windows_in_bar = has_windows(bar);
        }
        if let Some(taskbar) = bars.get("taskbar") {
            panels.taskbar_edge = taskbar.edge;
            panels.taskbar_dock = taskbar.mode == BarMode::Dock;
        }
        panels
    }

    /// Generates `bar.conf` contents for these setup choices.
    pub fn to_config(self) -> Config {
        let mut config = Config::default();
        if self.bar_enabled {
            let bar = if self.windows_in_bar {
                BarConfig {
                    edge: self.bar_edge,
                    mode: BarMode::Bar,
                    thickness: 44,
                    display: DisplayMode::Icon,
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
                        "settings".into(),
                        "power".into(),
                    ],
                    ..BarConfig::default()
                }
            } else {
                // A floating island along the edge, clear of the screen's corners.
                BarConfig {
                    edge: self.bar_edge,
                    margin: if self.bar_edge.is_vertical() {
                        (6, 8)
                    } else {
                        (8, 6)
                    },
                    transparent: true,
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
                style: ModuleStyle::Flat,
                thickness: if self.taskbar_dock { 58 } else { 46 },
                length: 0,
                exclusive: Exclusive::Auto,
                margin: if self.taskbar_dock { (0, 8) } else { (0, 0) },
                padding: if self.taskbar_dock { (8, 6) } else { (10, 6) },
                gap: if self.taskbar_dock { 4 } else { 6 },
                radius: Radius::Theme,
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
                ..ModuleConfig::default()
            },
        );
        config.modules.insert(
            "windows".into(),
            ModuleConfig {
                scope: Some("monitor".into()),
                pinned: vec!["ghostty".into()],
                max_chars: Some(24),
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

/// The name of the window rule in `desktop.lua` that floats every window in the floating layout.
/// The bar's layout button turns it on and off while Hyprland runs.
pub const FLOAT_RULE: &str = "tess-float";
pub use blur::Blur;
pub use gaps::float_gaps_lua;
pub use tess_ui::TITLEBARS_PLUGIN;

/// How Hyprland arranges windows: setup's three choices, which the bar's `layout` button cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Floating,
    Tiled,
    Scrolling,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Floating, Layout::Tiled, Layout::Scrolling];

    pub fn label(self) -> &'static str {
        match self {
            Layout::Floating => "Floating",
            Layout::Tiled => "Tiling",
            Layout::Scrolling => "Scrolling",
        }
    }

    pub fn next(self) -> Layout {
        match self {
            Layout::Floating => Layout::Tiled,
            Layout::Tiled => Layout::Scrolling,
            Layout::Scrolling => Layout::Floating,
        }
    }

    /// Hyprland's `general.layout` for this choice.
    pub fn hypr_layout(self) -> &'static str {
        match self {
            Layout::Scrolling => "scrolling",
            Layout::Floating | Layout::Tiled => "dwindle",
        }
    }
}

/// The `desktop.lua` line of the float rule.
pub fn float_rule_lua(enabled: bool) -> String {
    format!(
        "hl.window_rule({{ name = \"{FLOAT_RULE}\", match = {{ class = \".*\" }}, float = true, enabled = {enabled} }})\n"
    )
}

/// The `desktop.lua` line that loads the title bar plugin.
pub fn titlebars_lua() -> String {
    format!("hl.plugin.load(\"{TITLEBARS_PLUGIN}\")\n")
}

fn is_float_rule(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("hl.window_rule(")
        && line.contains("class = \".*\"")
        && line.contains("float = true")
}

/// Where the value of `layout = "` starts in `line`, which `kb_layout` doesn't count as.
fn layout_value(line: &str) -> Option<usize> {
    let at = line.find("layout = \"")?;
    (!line[..at].ends_with('_')).then_some(at + 10)
}

/// The layout a `desktop.lua` written by setup (or by [`set_desktop_layout`]) chooses.
pub fn desktop_layout(text: &str) -> Option<Layout> {
    let mut values = text
        .lines()
        .filter_map(|line| Some(&line[layout_value(line)?..]));
    let value = values.next();
    if value.is_some_and(|v| v.starts_with("scrolling\"")) {
        return Some(Layout::Scrolling);
    }
    let floating = text
        .lines()
        .filter(|line| is_float_rule(line))
        .any(|line| !line.contains("enabled = false"));
    if floating {
        Some(Layout::Floating)
    } else if value.is_some() {
        Some(Layout::Tiled)
    } else {
        None
    }
}

/// Rewrites `desktop.lua` so the next login starts in `layout`: the `general.layout` value, the
/// float rule, and the title bar plugin, loaded only for floating windows when `titlebars` is on.
pub fn set_desktop_layout(text: &str, layout: Layout, titlebars: bool) -> String {
    let mut out = String::new();
    let mut replaced = false;
    for line in text.lines() {
        if is_float_rule(line) || line.contains(TITLEBARS_PLUGIN) {
            continue;
        }
        if !replaced
            && let Some(start) = layout_value(line)
            && let Some(len) = line[start..].find('"')
        {
            let end = start + len;
            out.push_str(&line[..start]);
            out.push_str(layout.hypr_layout());
            out.push_str(&line[end..]);
            out.push('\n');
            replaced = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !replaced {
        out.push_str(&format!(
            "hl.config({{ general = {{ layout = \"{}\" }} }})\n",
            layout.hypr_layout()
        ));
    }
    out.push_str(&float_rule_lua(layout == Layout::Floating));
    if layout == Layout::Floating && titlebars {
        out.push_str(&titlebars_lua());
    }
    out
}

/// The parts of `desktop.lua` that `tess-settings` writes, each between two marker lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Displays,
    Input,
    Keybinds,
    /// The windows on OLED monitors.
    Oled,
    /// How see-through windows and bars are blurred ([`Blur`]).
    Blur,
}

impl Block {
    pub const ALL: [Block; 5] = [
        Block::Displays,
        Block::Input,
        Block::Keybinds,
        Block::Oled,
        Block::Blur,
    ];

    fn name(self) -> &'static str {
        match self {
            Block::Displays => "displays",
            Block::Input => "input",
            Block::Keybinds => "keybinds",
            Block::Oled => "oled",
            Block::Blur => "blur",
        }
    }

    fn begin(self) -> String {
        format!("-- tess-settings: {}\n", self.name())
    }

    fn end(self) -> String {
        format!("-- tess-settings: end of {}\n", self.name())
    }

    /// Where the block starts and ends in `text`, its markers included.
    fn range(self, text: &str) -> Option<(usize, usize)> {
        let start = text.find(&self.begin())?;
        let end = self.end();
        let at = start + text[start..].find(end.trim_end())? + end.len();
        Some((start, at.min(text.len())))
    }

    /// The Lua between the markers, or `""` without a block.
    pub fn lua(self, text: &str) -> &str {
        self.range(text).map_or("", |(start, end)| {
            let inner = &text[start + self.begin().len()..end];
            inner
                .rfind(self.end().trim_end())
                .map_or(inner, |at| &inner[..at])
        })
    }

    /// `text` with this block holding `lua`, or without the block when `lua` is empty. A new block
    /// goes at the end, after everything it overrides.
    pub fn set(self, text: &str, lua: &str) -> String {
        let (before, after) = match self.range(text) {
            Some((start, end)) => (&text[..start], &text[end..]),
            None => (text, ""),
        };
        let mut out = before.to_owned();
        if !lua.trim().is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out += &self.begin();
            out += lua.trim_end();
            out.push('\n');
            out += &self.end();
        }
        out.push_str(after);
        out
    }
}

/// The blocks `tess-settings` wrote in `from`, added to `text`. Desktop setup carries them over
/// when it writes `desktop.lua` again.
pub fn keep_settings_blocks(from: &str, text: &str) -> String {
    Block::ALL.iter().fold(text.to_owned(), |text, block| {
        block.set(&text, block.lua(from))
    })
}

/// `text` with its window frame (the `hl.config` that sets `border_size`, as `tess-ui`'s
/// `WindowFrame::lua` writes it) replaced by `frame`, which is added when there is none.
pub fn set_window_frame(text: &str, frame: &str) -> String {
    let found = text.find("border_size =").and_then(|at| {
        let start = text[..at].rfind("hl.config(")?;
        let end = at + text[at..].find("\n})")? + 3;
        let end = if text[end..].starts_with('\n') {
            end + 1
        } else {
            end
        };
        Some((start, end))
    });
    match found {
        Some((start, end)) => format!("{}{frame}{}", &text[..start], &text[end..]),
        None if text.is_empty() || text.ends_with('\n') => format!("{text}{frame}"),
        None => format!("{text}\n{frame}"),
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
                    "style" => match ModuleStyle::parse(value) {
                        Some(style) => bar.style = style,
                        None => wrong(format!("`{value}` is no style (flat, chips)")),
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

/// The settings of a bar's section, in the order `bar.conf` lists them.
fn bar_lines(bar: &BarConfig) -> Vec<(&'static str, String)> {
    let mut lines = vec![
        ("edge", bar.edge.name().to_owned()),
        ("mode", bar.mode.name().to_owned()),
        ("display", bar.display.name().to_owned()),
        ("style", bar.style.name().to_owned()),
        ("thickness", bar.thickness.to_string()),
    ];
    if bar.length > 0 {
        lines.push(("length", bar.length.to_string()));
    }
    lines.extend([
        ("exclusive", bar.exclusive.format()),
        ("margin", format!("{} {}", bar.margin.0, bar.margin.1)),
        ("padding", format!("{} {}", bar.padding.0, bar.padding.1)),
        ("gap", bar.gap.to_string()),
        ("radius", bar.radius.format()),
        ("border", bar.border.to_string()),
        ("transparent", bar.transparent.to_string()),
        ("start", bar.start.join(", ")),
        ("center", bar.center.join(", ")),
        ("end", bar.end.join(", ")),
    ]);
    lines
}

fn format_bar(name: &str, bar: &BarConfig) -> String {
    let mut out = format!("[{name}]\n");
    for (key, value) in bar_lines(bar) {
        out.push_str(&format!("{key} = {value}\n"));
    }
    out
}

/// Serializes `config` into `bar.conf` INI text.
pub fn format_config(config: &Config) -> String {
    let mut out = String::from(
        "# TessOS bar and taskbar configuration.\n\
         # Each [section] matches a section in shell.conf (for example [bar] or [taskbar]).\n\
         # Built-in modules: menu, workspaces, windows, clock, tray, media, audio, network, battery,\n\
         #   layout, strata, settings, power, separator, spacer.\n\
         # Custom modules: add [module.<name>] with `exec`, `interval`, `on_click`, etc.\n",
    );

    for (name, bar) in &config.bars {
        out.push('\n');
        out.push_str(&format_bar(name, bar));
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

/// Sets `key = value` in `[module.<module>]` of a `bar.conf`, keeping every other line and
/// comment; adds the line or the section when it is missing.
pub fn set_module_key(text: &str, module: &str, key: &str, value: &str) -> String {
    set_key(text, &format!("module.{module}"), key, value)
}

/// [`set_module_key`] for any section of `bar.conf` or `shell.conf`.
pub fn set_key(text: &str, section: &str, key: &str, value: &str) -> String {
    let header = format!("[{section}]");
    let line = format!("{key} = {value}");
    let mut out: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut found_section = false;
    let mut done = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section && !done {
                // The section ended without the key: add it after the section's last setting.
                let at = out
                    .iter()
                    .rposition(|l| !l.trim().is_empty())
                    .map_or(out.len(), |i| i + 1);
                out.insert(at, line.clone());
                done = true;
            }
            in_section = trimmed == header;
            found_section |= in_section;
        } else if in_section
            && !done
            && let Some((k, _)) = trimmed.split_once('=')
            && k.trim() == key
        {
            out.push(line.clone());
            done = true;
            continue;
        }
        out.push(raw.to_owned());
    }
    if in_section && !done {
        out.push(line.clone());
        done = true;
    }
    if !found_section && !done {
        while out.last().is_some_and(|l| l.trim().is_empty()) {
            out.pop();
        }
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(header);
        out.push(line);
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

/// The regions of a bar with their modules.
fn regions(bar: &BarConfig) -> [(&'static str, &Vec<String>); 3] {
    [
        ("start", &bar.start),
        ("center", &bar.center),
        ("end", &bar.end),
    ]
}

/// `bar.conf` with the module `name` before `other`, on the first panel that has that one. Without
/// `other` it is the first of the end of the first panel, and one that is there already stays.
pub fn add_module(text: &str, name: &str, other: &str) -> String {
    let config = parse(text).0;
    let has = |module: &str| {
        config.bars.iter().find_map(|(section, bar)| {
            let mut regions = regions(bar).into_iter();
            regions.find_map(|(region, modules)| {
                let at = modules.iter().position(|m| m == module)?;
                Some((section, region, modules.clone(), at))
            })
        })
    };
    if has(name).is_some() {
        return text.to_owned();
    }
    let first = || {
        let (section, bar) = config.bars.first_key_value()?;
        Some((section, "end", bar.end.clone(), 0))
    };
    let Some((section, region, mut modules, at)) = has(other).or_else(first) else {
        return text.to_owned();
    };
    modules.insert(at, name.to_owned());
    set_key(text, section, region, &modules.join(", "))
}

/// `bar.conf` without the module `name` on any panel. Its own settings stay.
pub fn remove_module(text: &str, name: &str) -> String {
    let config = parse(text).0;
    let mut text = text.to_owned();
    for (section, bar) in &config.bars {
        for (region, modules) in regions(bar) {
            if modules.iter().any(|m| m == name) {
                let kept: Vec<&str> = modules
                    .iter()
                    .map(String::as_str)
                    .filter(|m| *m != name)
                    .collect();
                text = set_key(&text, section, region, &kept.join(", "));
            }
        }
    }
    text
}

fn has_windows(bar: &BarConfig) -> bool {
    [&bar.start, &bar.center, &bar.end]
        .into_iter()
        .any(|modules| modules.iter().any(|module| module == "windows"))
}

/// Changes `bar.conf` from the choices it holds to `panels`. Only what the choice brings along is
/// changed: comments, modules and settings the owner gave another value stay, and so does the
/// section of a panel that is turned off. `shell_conf` is the file before the change.
pub fn update_bar_conf(existing: &str, shell_conf: &str, panels: SetupPanels) -> String {
    if existing.trim().is_empty() {
        return format_config(&panels.to_config());
    }
    let before = SetupPanels::read(existing, shell_conf);
    let owner = parse(existing).0;
    // Both with every panel, since a panel that was off may have a section too.
    let all = |panels: SetupPanels| {
        SetupPanels {
            bar_enabled: true,
            taskbar_enabled: true,
            ..panels
        }
        .to_config()
        .bars
    };
    let (old, new) = (all(before), all(panels));
    let mut text = existing.to_owned();
    for (name, enabled) in [
        ("bar", panels.bar_enabled),
        ("taskbar", panels.taskbar_enabled),
    ] {
        if !enabled {
            continue;
        }
        let Some(bar) = owner.bars.get(name) else {
            text = format!("{}\n\n{}", text.trim_end(), format_bar(name, &new[name]));
            continue;
        };
        let target = follow(bar, &old[name], &new[name]);
        let current = bar_lines(bar);
        for line in bar_lines(&target) {
            if !current.contains(&line) {
                text = set_key(&text, name, line.0, &line.1);
            }
        }
    }
    let style = |panels: SetupPanels| panels.to_config().start_menu.style;
    if owner.start_menu.style == style(before) && style(before) != style(panels) {
        text = set_key(&text, "start_menu", "style", style(panels).name());
    }
    text
}

/// The owner's `bar` after a choice that turns the generated `old` into `new`.
fn follow(bar: &BarConfig, old: &BarConfig, new: &BarConfig) -> BarConfig {
    fn pick<T: PartialEq + Copy>(owner: T, old: T, new: T) -> T {
        if owner == old { new } else { owner }
    }
    let mut out = BarConfig {
        edge: new.edge,
        mode: new.mode,
        thickness: pick(bar.thickness, old.thickness, new.thickness),
        margin: pick(bar.margin, old.margin, new.margin),
        padding: pick(bar.padding, old.padding, new.padding),
        gap: pick(bar.gap, old.gap, new.gap),
        transparent: pick(bar.transparent, old.transparent, new.transparent),
        ..bar.clone()
    };
    if (&bar.start, &bar.center, &bar.end) == (&old.start, &old.center, &old.end) {
        out.start.clone_from(&new.start);
        out.center.clone_from(&new.center);
        out.end.clone_from(&new.end);
    } else if has_windows(new) && !has_windows(bar) {
        out.start.push("windows".into());
    } else if has_windows(old) && !has_windows(new) {
        for modules in [&mut out.start, &mut out.center, &mut out.end] {
            modules.retain(|module| module != "windows");
        }
    }
    out
}

/// The settings of `[section]` in `shell.conf`, or `None` without the section.
pub fn shell_section<'a>(text: &'a str, section: &str) -> Option<BTreeMap<&'a str, &'a str>> {
    let mut found = None;
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = header.trim() == section;
            if inside {
                found.get_or_insert_with(BTreeMap::new);
            }
        } else if inside
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
            && let Some(settings) = &mut found
        {
            settings.insert(key.trim(), value.trim());
        }
    }
    found
}

/// Whether `shell.conf` puts the widget of `section` on the desktop.
pub fn shell_shows(text: &str, section: &str) -> bool {
    shell_section(text, section).is_some_and(|keys| {
        keys.get("hidden") != Some(&"true") && keys.get("enabled") != Some(&"false")
    })
}

/// The section of `shell.conf` that shows the icons on the desktop.
pub const DESKTOP_ICONS: &str = "desktop";

/// Shows or hides the icons on the desktop in `shell.conf`, keeping the owner's settings of them.
pub fn set_desktop_icons(existing: &str, on: bool) -> String {
    let mut text = existing.to_owned();
    match shell_section(&text, DESKTOP_ICONS) {
        None => {
            if !on {
                return text;
            }
            text = set_key(&text, DESKTOP_ICONS, "monitor", "all");
        }
        Some(keys) if on && keys.get("monitor") == Some(&"any") => {
            text = set_key(&text, DESKTOP_ICONS, "monitor", "all");
        }
        Some(_) => {}
    }
    if shell_shows(&text, DESKTOP_ICONS) != on {
        text = set_key(&text, DESKTOP_ICONS, "hidden", &(!on).to_string());
        if on {
            text = enable(&text, DESKTOP_ICONS);
        }
    }
    text
}

/// Turns a section with `enabled = false` on again.
fn enable(text: &str, section: &str) -> String {
    let off =
        shell_section(text, section).is_some_and(|keys| keys.get("enabled") == Some(&"false"));
    if off {
        set_key(text, section, "enabled", "true")
    } else {
        text.to_owned()
    }
}

/// `shell.conf` with the icons on the desktop, unless the owner has chosen about them already.
pub fn ensure_desktop_icons(existing: &str) -> String {
    match shell_section(existing, DESKTOP_ICONS) {
        Some(_) => existing.to_owned(),
        None => set_desktop_icons(existing, true),
    }
}

/// Updates `shell.conf` so it shows the panels that are on in `panels`. Other sections, comments
/// and the owner's settings of a panel that stays, such as its monitor, are kept.
pub fn update_shell_conf(existing: &str, panels: SetupPanels) -> String {
    let mut text = existing.to_owned();
    for (name, enabled, edge) in [
        ("bar", panels.bar_enabled, panels.bar_edge),
        ("taskbar", panels.taskbar_enabled, panels.taskbar_edge),
    ] {
        let shown = shell_shows(&text, name);
        match (enabled, shell_section(&text, name)) {
            (true, Some(keys)) => {
                let mut wanted = vec![("widget", "bar"), ("anchor", edge.name())];
                if !shown {
                    wanted.push(("hidden", "false"));
                }
                wanted.retain(|(key, value)| keys.get(key) != Some(value));
                for (key, value) in wanted {
                    text = set_key(&text, name, key, value);
                }
                text = enable(&text, name);
            }
            (true, None) => {
                let kept = text.trim_end();
                let gap = if kept.is_empty() { "" } else { "\n\n" };
                text = format!(
                    "{kept}{gap}[{name}]\nwidget = bar\nmonitor = all\nlayer = top\nanchor = {}\n",
                    edge.name()
                );
            }
            // One that is hidden until it is toggled is off already.
            (false, Some(_)) if shown => text = remove_section(&text, name),
            (false, _) => {}
        }
    }
    text
}

fn remove_section(text: &str, section: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut skip = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(header) = trimmed.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            skip = header.trim() == section;
            // The blank line before the section goes with it.
            if skip && kept.last().is_some_and(|l| l.trim().is_empty()) {
                kept.pop();
            }
        }
        if !skip {
            kept.push(line);
        }
    }
    let mut out = kept.join("\n").trim_end().to_owned();
    if !out.is_empty() {
        out.push('\n');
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
    fn set_module_key_edits_one_line_and_keeps_comments() {
        let text = "# mine\n[bar]\nedge = top\n\n[module.windows]\n# pins\npinned = ghostty\nmax_chars = 9\n\n[module.clock]\nformat = %H\n";
        let edited = set_module_key(text, "windows", "pinned", "ghostty, firefox");
        assert!(edited.contains("# mine\n"));
        assert!(edited.contains("# pins\npinned = ghostty, firefox\nmax_chars = 9\n"));
        assert_eq!(
            parse(&edited).0.modules["windows"].pinned,
            ["ghostty", "firefox"]
        );

        let added = set_module_key(text, "clock", "interval", "1");
        assert!(added.contains("[module.clock]\nformat = %H\ninterval = 1\n"));

        let inserted = set_module_key(
            "[module.windows]\nscope = all\n\n[bar]\n",
            "windows",
            "pinned",
            "a",
        );
        assert_eq!(
            inserted,
            "[module.windows]\nscope = all\npinned = a\n\n[bar]\n"
        );

        let appended = set_module_key("[bar]\nedge = top\n", "windows", "pinned", "a");
        assert_eq!(
            appended,
            "[bar]\nedge = top\n\n[module.windows]\npinned = a\n"
        );
    }

    #[test]
    fn desktop_lua_layout_round_trips() {
        let setup = "hl.config({\n    general = {\n        layout = \"dwindle\",\n    },\n})\n\
                     hl.window_rule({ match = { class = \".*\" }, float = true })\n\
                     hl.plugin.load(\"/usr/lib/tessos/tess-titlebars.so\")\n";
        assert_eq!(desktop_layout(setup), Some(Layout::Floating));

        let tiled = set_desktop_layout(setup, Layout::Tiled, true);
        assert_eq!(desktop_layout(&tiled), Some(Layout::Tiled));
        assert!(!tiled.contains(TITLEBARS_PLUGIN));
        assert!(tiled.contains("enabled = false"));

        let scrolling = set_desktop_layout(&tiled, Layout::Scrolling, true);
        assert_eq!(desktop_layout(&scrolling), Some(Layout::Scrolling));
        assert_eq!(scrolling.matches("layout = \"").count(), 1);

        let floating = set_desktop_layout(&scrolling, Layout::Floating, true);
        assert_eq!(desktop_layout(&floating), Some(Layout::Floating));
        assert_eq!(floating.matches(TITLEBARS_PLUGIN).count(), 1);
        assert_eq!(floating.matches(FLOAT_RULE).count(), 1);
        assert!(floating.contains("layout = \"dwindle\","));

        assert_eq!(desktop_layout(""), None);
        assert!(set_desktop_layout("", Layout::Tiled, false).contains("layout = \"dwindle\""));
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

    #[test]
    fn choices_are_read_back_from_the_files() {
        for from in Preset::ALL {
            for to in Preset::ALL {
                let (old, new) = (SetupPanels::from_preset(from), SetupPanels::from_preset(to));
                let bar = format_config(&old.to_config());
                let shell = update_shell_conf("", old);
                assert_eq!(
                    SetupPanels::read(&bar, &shell).matching_preset(),
                    Some(from)
                );
                let bar = update_bar_conf(&bar, &shell, new);
                let shell = update_shell_conf(&shell, new);
                assert_eq!(SetupPanels::read(&bar, &shell).matching_preset(), Some(to));
                let (config, problems) = parse(&bar);
                assert!(problems.is_empty(), "{problems:?}");
                // An untouched file ends up as setup would have written it.
                for (name, wanted) in new.to_config().bars {
                    assert_eq!(config.bars[&name], wanted, "{from:?} to {to:?}");
                }
                assert_eq!(config.start_menu, new.to_config().start_menu);
            }
        }
    }

    #[test]
    fn a_new_mode_keeps_what_the_owner_changed() {
        let mac = SetupPanels::from_preset(Preset::Mac);
        let shell = update_shell_conf("", mac);
        let bar = format!(
            "# mine\n{}\n[module.vm]\nexec = vm.sh\n",
            format_config(&mac.to_config())
                .replace("thickness = 36", "thickness = 30")
                .replace("center = clock", "center = clock, vm")
                .replace("pinned = ghostty", "pinned = ghostty, firefox")
        );
        let windows = SetupPanels::from_preset(Preset::Windows);
        let changed = update_bar_conf(&bar, &shell, windows);
        assert!(changed.starts_with("# mine\n"));
        let config = parse(&changed).0;
        assert_eq!(config.bars["bar"].edge, Edge::Bottom);
        assert_eq!(config.bars["bar"].thickness, 30);
        assert_eq!(config.bars["bar"].center, ["clock", "vm"]);
        assert!(has_windows(&config.bars["bar"]));
        assert_eq!(config.modules["windows"].pinned, ["ghostty", "firefox"]);
        assert_eq!(config.modules["vm"].exec.as_deref(), Some("vm.sh"));
        assert!(config.bars.contains_key("taskbar"), "kept while it is off");

        let back = update_bar_conf(&changed, &update_shell_conf(&shell, windows), mac);
        assert_eq!(parse(&back).0, parse(&bar).0);
    }

    #[test]
    fn the_panels_keep_their_own_settings_in_shell_conf() {
        let mac = SetupPanels::from_preset(Preset::Mac);
        let text = "[bar]\nwidget = bar\nmonitor = DP-1\nanchor = bottom\n\n[taskbar]\nwidget = bar\nhidden = true\n";
        assert!(!SetupPanels::read("", text).taskbar_enabled);
        let top = update_shell_conf(text, SetupPanels::from_preset(Preset::TopBar));
        assert!(top.contains("monitor = DP-1\nanchor = top\n"));
        assert!(top.contains("hidden = true"));
        let both = update_shell_conf(&top, mac);
        assert!(SetupPanels::read("", &both).taskbar_enabled);
        assert_eq!(both.matches("[taskbar]").count(), 1);
    }

    #[test]
    fn the_settings_blocks_are_replaced_kept_and_removed() {
        let base = "hl.config({ general = { layout = \"dwindle\" } })\n";
        let one = Block::Displays.set(base, "hl.monitor({ output = \"DP-1\" })\n");
        assert!(one.starts_with(base));
        assert_eq!(
            Block::Displays.lua(&one),
            "hl.monitor({ output = \"DP-1\" })\n"
        );
        let input = "hl.config({ input = { kb_layout = \"de\" } })\n";
        let two = Block::Input.set(&one, input);
        let two = Block::Displays.set(&two, "hl.monitor({ output = \"HDMI-A-1\" })");
        assert!(!two.contains("DP-1") && two.contains("HDMI-A-1"));
        assert_eq!(Block::Input.lua(&two), input);
        assert_eq!(Block::Keybinds.lua(&two), "");
        // Desktop setup writes the file again and keeps the blocks it had.
        assert_eq!(keep_settings_blocks(&two, base), two);
        let none = Block::Input.set(&Block::Displays.set(&two, ""), "");
        assert_eq!(none, base);
    }

    #[test]
    fn the_keyboard_layout_is_not_the_window_layout() {
        let keyboard = "hl.config({ input = { kb_layout = \"de\" } })\n";
        assert_eq!(desktop_layout(keyboard), None);
        let set = set_desktop_layout(keyboard, Layout::Scrolling, false);
        assert!(set.contains("kb_layout = \"de\""));
        assert_eq!(desktop_layout(&set), Some(Layout::Scrolling));
    }

    #[test]
    fn the_desktop_icons_are_switched_and_a_choice_about_them_stays() {
        let first = ensure_desktop_icons("[clock]\nanchor = top\n");
        assert_eq!(first, "[clock]\nanchor = top\n\n[desktop]\nmonitor = all\n");
        let off = "[desktop]\nenabled = false\n";
        assert!(!shell_shows(off, DESKTOP_ICONS));
        assert!(shell_shows(&set_desktop_icons(off, true), DESKTOP_ICONS));
        let legacy = "[desktop]\nmonitor = any\nhidden = true\n";
        let upgraded = set_desktop_icons(legacy, true);
        assert!(shell_shows(&upgraded, DESKTOP_ICONS) && upgraded.contains("monitor = all"));
        let own = first.replace("all", "DP-1");
        let off = set_desktop_icons(&own, false);
        assert!(!shell_shows(&off, DESKTOP_ICONS));
        assert_eq!(ensure_desktop_icons(&off), off);
        let on = set_desktop_icons(&off, true);
        assert!(shell_shows(&on, DESKTOP_ICONS) && on.contains("DP-1"));
        assert_eq!(set_desktop_icons("", false), "");
    }

    #[test]
    fn the_window_frame_is_replaced_and_the_rest_kept() {
        let frame = |size: u32| {
            format!(
                "hl.config({{\n    general = {{\n        border_size = {size},\n    }},\n    decoration = {{\n        rounding = 8,\n    }},\n}})\n"
            )
        };
        let head = "hl.config({\n    general = {\n        layout = \"dwindle\",\n    },\n})\n";
        let tail = &float_rule_lua(true);
        let text = format!("{head}{}{tail}", frame(1));
        assert_eq!(
            set_window_frame(&text, &frame(3)),
            format!("{head}{}{tail}", frame(3))
        );
        assert_eq!(
            set_window_frame(head, &frame(2)),
            format!("{head}{}", frame(2))
        );
    }

    #[test]
    fn a_plugin_adds_its_module_once_and_takes_it_back() {
        let text = "# mine\n[bar]\nstart = menu\nend = tray, audio, power\n\n[taskbar]\ncenter = windows\n";
        let added = add_module(text, "media", "audio");
        assert!(
            added.starts_with("# mine\n") && added.contains("end = tray, media, audio, power\n")
        );
        assert_eq!(add_module(&added, "media", "audio"), added);
        assert_eq!(remove_module(&added, "media"), text);
        assert_eq!(remove_module(text, "media"), text);
        let without = add_module("[bar]\nend = power\n", "media", "audio");
        assert_eq!(without, "[bar]\nend = media, power\n");
        // A bar that lists nothing shows the default modules, which stay.
        let bare = parse(&add_module("[bar]\n", "media", "audio")).0;
        assert_eq!(bare.bars["bar"].end[..3], ["tray", "media", "audio"]);
    }
}
