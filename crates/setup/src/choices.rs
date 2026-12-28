//! Saved wizard state and the desktop changes reviewed before installation.

use g1::llm::{DeJson, SerJson};
use g1::uic::ThemePreset;
use g1::uic::tr;
use tess_bar::{Edge, SetupPanels};
use tess_plugins::Plugin;
use tess_ui::oled::{Preset, is_connector};
use tess_ui::{Appearance, Titlebar};

pub(crate) const PAGES: [&str; 9] = [
    "Appearance",
    "Wallpaper",
    "Windows",
    "Bars",
    "Browser",
    "More apps",
    "Plugins",
    "Bash",
    "Review",
];
pub(crate) const LAYOUTS: [&str; 3] = ["Floating", "Tiled", "Scrolling"];
/// The names of [`PAGES`] and [`LAYOUTS`] as the owner reads them. The constants stay English, for
/// ids and the notes of the setup.
pub(crate) fn page_title(page: usize) -> String {
    [
        tr!("Appearance"),
        tr!("Wallpaper"),
        tr!("Windows"),
        tr!("Bars"),
        tr!("Browser"),
        tr!("More apps"),
        tr!("Plugins"),
        tr!("Bash"),
        tr!("Review"),
    ][page]
        .clone()
}
pub(crate) fn layout_title(layout: usize) -> String {
    [tr!("Floating"), tr!("Tiled"), tr!("Scrolling")][layout].clone()
}
pub(crate) fn browser_title(browser: usize) -> String {
    match browser {
        0 => tr!("Decide later"),
        _ => BROWSERS[browser].0.into(),
    }
}
pub(crate) const BROWSERS: [(&str, &str, &str); 4] = [
    ("Decide later", "", ""),
    ("Firefox", "firefox", "firefox.desktop"),
    ("Chromium", "chromium", "chromium.desktop"),
    ("Falkon", "falkon", "org.kde.falkon.desktop"),
];

/// The plugin that gives Firefox the theme.
const FIREFOX_THEME: &str = "firefox";

#[derive(Default, Debug, Clone, PartialEq, DeJson, SerJson)]
#[nserde(crate = "g1::llm::nanoserde")]
#[allow(unreachable_pub)]
pub struct Choices {
    pub page: usize,
    pub theme: String,
    pub name: String,
    pub wallpaper: String,
    pub picture: String,
    pub layout: usize,
    pub browser: usize,
    pub apps: Vec<String>,
    #[nserde(default)]
    pub bash: String,
    #[nserde(default)]
    pub bash_colors: bool,
    #[nserde(default)]
    pub bar_configured: bool,
    #[nserde(default)]
    pub bar_enabled: bool,
    #[nserde(default)]
    pub bar_edge: String,
    #[nserde(default)]
    pub taskbar_enabled: bool,
    #[nserde(default)]
    pub taskbar_edge: String,
    #[nserde(default)]
    pub taskbar_dock: bool,
    #[nserde(default)]
    pub windows_in_bar: bool,
    /// The OLED presets to give monitors, as `DP-1=balanced`. Applying them empties the list, so
    /// what the owner changes in Settings stays when setup runs again.
    #[nserde(default)]
    pub oled: Vec<String>,
    /// The ids of the chosen plugins.
    #[nserde(default)]
    pub plugins: Vec<String>,
}

pub(crate) fn slug(preset: ThemePreset) -> String {
    preset.name().to_ascii_lowercase().replace(' ', "-")
}

pub(crate) fn package(name: &str) -> bool {
    name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.+@".contains(&c))
}

impl Choices {
    pub(crate) fn new(look: Appearance) -> Self {
        Self {
            theme: look.file(),
            wallpaper: slug(look.preset),
            layout: 0,
            ..Self::default()
        }
    }

    pub(crate) fn panels(&self) -> SetupPanels {
        if !self.bar_configured {
            return SetupPanels::default();
        }
        SetupPanels {
            bar_enabled: self.bar_enabled,
            bar_edge: Edge::parse(&self.bar_edge).unwrap_or(Edge::Top),
            taskbar_enabled: self.taskbar_enabled,
            taskbar_edge: Edge::parse(&self.taskbar_edge).unwrap_or(Edge::Bottom),
            taskbar_dock: self.taskbar_dock,
            windows_in_bar: self.windows_in_bar,
        }
    }

    pub(crate) fn set_panels(&mut self, panels: SetupPanels) {
        self.bar_configured = true;
        self.bar_enabled = panels.bar_enabled;
        self.bar_edge = panels.bar_edge.name().into();
        self.taskbar_enabled = panels.taskbar_enabled;
        self.taskbar_edge = panels.taskbar_edge.name().into();
        self.taskbar_dock = panels.taskbar_dock;
        self.windows_in_bar = panels.windows_in_bar;
    }

    /// The monitors and presets of `oled`; wrong entries are left out.
    pub(crate) fn protection(&self) -> impl Iterator<Item = (&str, Preset)> {
        self.oled.iter().filter_map(|entry| {
            let (monitor, preset) = entry.split_once('=')?;
            let preset = Preset::parse(preset)?;
            is_connector(monitor).then_some((monitor, preset))
        })
    }

    pub(crate) fn protect(&mut self, monitor: &str, preset: Preset) {
        let before = format!("{monitor}=");
        self.oled.retain(|entry| !entry.starts_with(&before));
        self.oled.push(format!("{before}{}", preset.name()));
    }

    pub(crate) fn panels_summary(&self) -> String {
        let panels = self.panels();
        if let Some(preset) = panels.matching_preset() {
            return preset.label().into();
        }
        let mut parts = Vec::new();
        if panels.bar_enabled {
            let extra = if panels.windows_in_bar {
                ", with open windows"
            } else {
                ""
            };
            parts.push(format!("Bar ({}{extra})", panels.bar_edge.name()));
        }
        if panels.taskbar_enabled {
            let style = if panels.taskbar_dock { "dock" } else { "bar" };
            parts.push(format!("Taskbar ({} {style})", panels.taskbar_edge.name()));
        }
        if parts.is_empty() {
            "Off".into()
        } else {
            parts.join(" + ")
        }
    }

    pub(crate) fn picture_valid(&self) -> bool {
        let path = std::path::Path::new(&self.picture);
        self.picture.is_empty()
            || (path.is_absolute()
                && !self.picture.chars().any(char::is_control)
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png")
                    }))
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if !self.bash.is_empty() && !tess_ui::prompt::themes().any(|(name, _)| name == self.bash) {
            return Err(tr!("Choose an Oh My Bash theme."));
        }
        if !self.bar_edge.is_empty() && Edge::parse(&self.bar_edge).is_none() {
            return Err(tr!("Choose a valid edge for the bar."));
        }
        if !self.taskbar_edge.is_empty() && Edge::parse(&self.taskbar_edge).is_none() {
            return Err(tr!("Choose a valid edge for the taskbar."));
        }
        if self.protection().count() != self.oled.len() {
            return Err(tr!("Choose an OLED preset for each monitor."));
        }
        if !self.picture_valid()
            || self.page >= PAGES.len()
            || self.browser >= BROWSERS.len()
            || self.layout >= LAYOUTS.len()
            || !ThemePreset::ALL
                .into_iter()
                .any(|preset| slug(preset) == self.wallpaper)
            || self.apps.iter().any(|p| !package(p))
            || self.chosen_plugins().len() != self.plugins.len()
            || self
                .name
                .chars()
                .any(|c| !(c.is_alphanumeric() || " _-".contains(c)))
            || self.name.len() > 64
            || Appearance::parse(&self.theme).file() != self.theme
        {
            return Err(tr!(
                "Check the theme name, wallpaper, layout, plugins and package names."
            ));
        }
        Ok(())
    }

    /// Firefox comes with the plugin that gives it the theme, which the Plugins page can leave out.
    pub(crate) fn choose_browser(&mut self, browser: usize) {
        if browser == self.browser {
            return;
        }
        self.browser = browser;
        self.plugins.retain(|id| id != FIREFOX_THEME);
        if BROWSERS[browser].1 == "firefox" {
            self.plugins.push(FIREFOX_THEME.into());
        }
    }

    pub(crate) fn chosen_plugins(&self) -> Vec<Plugin> {
        let mut plugins = tess_plugins::all();
        plugins.retain(|plugin| self.plugins.contains(&plugin.id));
        plugins
    }

    pub(crate) fn plugins_summary(&self) -> String {
        let names: Vec<String> = self.chosen_plugins().into_iter().map(|p| p.name).collect();
        if names.is_empty() {
            "None".into()
        } else {
            names.join(", ")
        }
    }

    pub(crate) fn packages(&self) -> Vec<String> {
        let mut packages = self.apps.clone();
        packages.extend(self.chosen_plugins().into_iter().flat_map(|p| p.packages()));
        let browser = BROWSERS[self.browser].1;
        if !browser.is_empty() {
            packages.push(browser.into());
        }
        if !self.bash.is_empty() {
            packages.push("oh-my-bash".into());
        }
        packages.sort();
        packages.dedup();
        packages
    }

    pub(crate) fn title(&self) -> String {
        if self.name.trim().is_empty() {
            Appearance::parse(&self.theme).preset.name().into()
        } else {
            self.name.trim().into()
        }
    }

    pub(crate) fn desktop(&self) -> String {
        let layout = if self.layout == 2 {
            "scrolling"
        } else {
            "dwindle"
        };
        let look = Appearance::parse(&self.theme);
        let mut lua = format!(
            r#"hl.config({{
    general = {{
        layout = "{layout}",
        resize_on_border = true,
    }},
    decoration = {{
        blur = {{
            enabled = true,
            size = 8,
            passes = 3,
            noise = 0.02,
            vibrancy = 0.2,
        }},
    }},
}})
hl.curve("snappy", {{ type = "bezier", points = {{ {{0.2, 0.9}}, {{0.2, 1.0}} }} }})
hl.animation({{ leaf = "global",        enabled = true, speed = 2.0, bezier = "snappy" }})
hl.animation({{ leaf = "windows",       enabled = true, speed = 1.6, bezier = "snappy", style = "popin 90%" }})
hl.animation({{ leaf = "windowsIn",     enabled = true, speed = 1.5, bezier = "snappy", style = "popin 90%" }})
hl.animation({{ leaf = "windowsOut",    enabled = true, speed = 1.2, bezier = "snappy", style = "popin 90%" }})
hl.animation({{ leaf = "fade",          enabled = true, speed = 1.4, bezier = "snappy" }})
hl.animation({{ leaf = "layers",        enabled = true, speed = 1.2, bezier = "snappy", style = "fade" }})
hl.animation({{ leaf = "layersIn",      enabled = true, speed = 1.2, bezier = "snappy", style = "fade" }})
hl.animation({{ leaf = "layersOut",     enabled = true, speed = 1.0, bezier = "snappy", style = "fade" }})
hl.animation({{ leaf = "fadeLayersIn",  enabled = true, speed = 1.0, bezier = "snappy" }})
hl.animation({{ leaf = "fadeLayersOut", enabled = true, speed = 1.0, bezier = "snappy" }})
hl.animation({{ leaf = "workspaces",    enabled = true, speed = 1.6, bezier = "snappy", style = "slide" }})
hl.layer_rule({{
    match = {{ namespace = "^tess-(search|chat|bar|taskbar|power|popup|clock|switch|clipboard)$" }},
    blur = true,
    ignore_alpha = 0.2,
}})
"#
        );
        // Windows take the shape of the theme's cards: radius, outline and shadow.
        lua.push_str(&look.window_frame().lua());
        lua.push_str(&tess_bar::float_rule_lua(self.layout == 0));
        if self.layout == 0 && look.titlebar != Titlebar::Off {
            lua.push_str(&tess_bar::titlebars_lua());
        }
        lua
    }

    pub(crate) fn prompt(&self) -> String {
        if self.bash.is_empty() {
            return "Off".into();
        }
        let colors = if self.bash_colors { "system" } else { "theme" };
        format!("{} ({colors} colors)", self.bash)
    }

    pub(crate) fn summary(&self) -> String {
        let packages = self.packages();
        let oled: String = self
            .protection()
            .map(|(monitor, preset)| format!("OLED protection of {monitor}: {}\n", preset.label()))
            .collect();
        format!(
            "Desktop and disk unlock theme: {}\n{}Wallpaper: {}\nWindows: {}\nBar & taskbar: {}\n{oled}Browser: {}\nPlugins: {}\nOh My Bash: {}\nPackages: {}",
            self.title(),
            self.theme,
            if self.picture.is_empty() {
                &self.wallpaper
            } else {
                &self.picture
            },
            LAYOUTS[self.layout],
            self.panels_summary(),
            BROWSERS[self.browser].0,
            self.plugins_summary(),
            self.prompt(),
            if packages.is_empty() {
                "none".into()
            } else {
                packages.join(", ")
            }
        )
    }
}
