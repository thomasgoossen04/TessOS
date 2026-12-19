//! Saved wizard state and the desktop changes reviewed before installation.

use g1::llm::{DeJson, SerJson};
use g1::uic::ThemePreset;
use tess_ui::{Appearance, Titlebar};

pub(crate) const PAGES: [&str; 7] = [
    "Appearance",
    "Wallpaper",
    "Windows",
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
pub struct Turn {
    pub question: String,
    pub answer: String,
    pub packages: Vec<String>,
}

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
    pub turns: Vec<Turn>,
    #[nserde(default)]
    pub bash: String,
    #[nserde(default)]
    pub bash_colors: bool,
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
        if !self.bash.is_empty()
            && !crate::bash::THEMES
                .iter()
                .any(|(name, _)| *name == self.bash)
        {
            return Err("Choose an Oh My Bash theme.".into());
        }
        if !self.picture_valid()
            || self.page >= PAGES.len()
            || self.browser >= BROWSERS.len()
            || self.layout >= LAYOUTS.len()
            || !ThemePreset::ALL
                .into_iter()
                .any(|preset| slug(preset) == self.wallpaper)
            || self
                .apps
                .iter()
                .chain(self.turns.iter().flat_map(|t| &t.packages))
                .any(|p| !package(p))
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
            "Desktop and disk unlock theme: {}\n{}Wallpaper: {}\nWindows: {}\nBrowser: {}\nOh My Bash: {}\nPackages: {}",
            self.title(),
            self.theme,
            if self.picture.is_empty() {
                &self.wallpaper
            } else {
                &self.picture
            },
            LAYOUTS[self.layout],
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
