//! Saved wizard state and the desktop changes reviewed before installation.

use g1::llm::{DeJson, SerJson};
use g1::uic::ThemePreset;
use tess_bar::{Edge, SetupPanels};
use tess_ui::{Appearance, Titlebar};

pub(crate) const PAGES: [&str; 8] = [
    "Appearance",
    "Wallpaper",
    "Windows",
    "Bars",
    "Browser",
    "More apps",
    "Bash",
    "Review",
];
pub(crate) const LAYOUTS: [&str; 3] = ["Floating", "Tiled", "Scrolling"];
pub(crate) const BROWSERS: [(&str, &str, &str); 4] = [
    ("Decide later", "", ""),
    ("Firefox", "firefox", "firefox.desktop"),
    ("Chromium", "chromium", "chromium.desktop"),
    ("Falkon", "falkon", "org.kde.falkon.desktop"),
];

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
        if !self.bash.is_empty() && !crate::bash::themes().any(|(name, _)| name == self.bash) {
            return Err("Choose an Oh My Bash theme.".into());
        }
        if !self.bar_edge.is_empty() && Edge::parse(&self.bar_edge).is_none() {
            return Err("Choose a valid edge for the bar.".into());
        }
        if !self.taskbar_edge.is_empty() && Edge::parse(&self.taskbar_edge).is_none() {
            return Err("Choose a valid edge for the taskbar.".into());
        }
        if !self.picture_valid()
            || self.page >= PAGES.len()
            || self.browser >= BROWSERS.len()
            || self.layout >= LAYOUTS.len()
            || !ThemePreset::ALL
                .into_iter()
                .any(|preset| slug(preset) == self.wallpaper)
            || self.apps.iter().any(|p| !package(p))
            || self
                .name
                .chars()
                .any(|c| !(c.is_alphanumeric() || " _-".contains(c)))
            || self.name.len() > 64
            || Appearance::parse(&self.theme).file() != self.theme
        {
            return Err("Check the theme name, wallpaper, layout and package names.".into());
        }
        Ok(())
    }

    pub(crate) fn packages(&self) -> Vec<String> {
        let mut packages = self.apps.clone();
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
        let colors = Appearance::parse(&self.theme).theme().colors();
        let accent = colors.accent.with_alpha(1.).to_hex();
        let border = colors.border.with_alpha(1.).to_hex();
        let mut lua = format!(
            r#"hl.config({{
    general = {{
        layout = "{layout}",
        resize_on_border = true,
        col = {{ active_border = "rgba({}ff)", inactive_border = "rgba({}ff)" }},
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
    match = {{ namespace = "^tess-(search|chat|bar|taskbar|power)$" }},
    blur = true,
    ignore_alpha = 0.2,
}})
"#,
            &accent[1..],
            &border[1..]
        );
        if self.layout == 0 {
            lua.push_str("hl.window_rule({ match = { class = \".*\" }, float = true })\n");
            if Appearance::parse(&self.theme).titlebar != Titlebar::Off {
                lua.push_str("hl.plugin.load(\"/usr/lib/tessos/tess-titlebars.so\")\n");
            }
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
        format!(
            "Desktop and disk unlock theme: {}\n{}Wallpaper: {}\nWindows: {}\nBar & taskbar: {}\nBrowser: {}\nOh My Bash: {}\nPackages: {}",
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
            self.prompt(),
            if packages.is_empty() {
                "none".into()
            } else {
                packages.join(", ")
            }
        )
    }
}
