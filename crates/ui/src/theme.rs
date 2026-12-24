//! The theme the owner chose, as the installer writes it and the apps read it.

use g1::ui::{Color, Cx};
use g1::uic::{IconSet, Material, Mode, Seed, ThemePreset, UicTheme, apply_theme, current_theme};

/// Where an installed system keeps the choice.
pub const THEME_FILE: &str = "/etc/tessos/theme.conf";

/// The g1-uic theme of the desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Appearance {
    pub preset: ThemePreset,
    pub mode: Mode,
    pub seed: Seed,
    pub titlebar: Titlebar,
    /// The icon set of every TessOS interface; `None` is the theme's own.
    pub icons: Option<IconSet>,
    /// How opaque windows are, in percent, in a theme that lets the desktop through them;
    /// `None` is [`WINDOW_OPACITY`].
    pub opacity: Option<u8>,
}

/// How opaque the windows of a see-through theme are unless the owner chooses, in percent.
pub const WINDOW_OPACITY: u8 = 80;
/// The range the owner chooses the opacity from, in percent.
pub const OPACITY_RANGE: std::ops::RangeInclusive<u8> = 30..=100;

/// The icon sets the owner can choose, with their names in [`THEME_FILE`].
pub const ICON_SETS: [(IconSet, &str); 9] = [
    (IconSet::Lucide, "lucide"),
    (IconSet::Thin, "thin"),
    (IconSet::Bold, "bold"),
    (IconSet::Filled, "filled"),
    (IconSet::Pixel, "pixel"),
    (IconSet::Phosphor, "phosphor"),
    (IconSet::Heroicons, "heroicons"),
    (IconSet::Bootstrap, "bootstrap"),
    (IconSet::Octicons, "octicons"),
];

/// The least opaque a panel over the desktop is, so that text reads on any wallpaper.
const PANEL_OPACITY: f32 = 0.72;

/// The background of a panel that floats over the desktop, such as a popup of the bar. Hyprland
/// blurs what shows through it.
pub fn panel_fill(theme: &UicTheme) -> Color {
    let fill = theme.surface_fill();
    fill.with_alpha(fill.a.max(PANEL_OPACITY))
}

/// The title bars of floating windows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Titlebar {
    /// In the style of the desktop theme.
    #[default]
    Theme,
    /// In the style of another theme.
    Preset(ThemePreset),
    Off,
}

impl Appearance {
    pub fn theme(self) -> UicTheme {
        let theme = UicTheme::preset(self.preset, self.mode, self.seed);
        match self.icons {
            Some(set) => theme.with_icon_set(set),
            None => theme,
        }
    }

    /// Whether the theme's windows let the compositor's blur of the desktop through them.
    pub fn see_through(self) -> bool {
        self.theme().style.material == Material::Glass
    }

    /// The opacity of windows in a see-through theme, in percent, within [`OPACITY_RANGE`].
    pub fn window_opacity(self) -> u8 {
        self.opacity
            .unwrap_or(WINDOW_OPACITY)
            .clamp(*OPACITY_RANGE.start(), *OPACITY_RANGE.end())
    }

    /// The background of an app's window: the theme's canvas, see-through by
    /// [`Appearance::window_opacity`] in a see-through theme. The window must be transparent.
    pub fn window_fill(self) -> Color {
        let canvas = self.theme().palette.canvas;
        if self.see_through() {
            canvas.with_alpha(f32::from(self.window_opacity()) / 100.0)
        } else {
            canvas.with_alpha(1.0)
        }
    }

    /// The contents of [`THEME_FILE`].
    pub fn file(self) -> String {
        let mode = match self.mode {
            Mode::Light => "light",
            Mode::Dark => "dark",
        };
        let seed = match self.seed {
            Seed::Custom(color) => color.to_hex(),
            named => named.name().to_owned(),
        };
        let titlebar = match self.titlebar {
            Titlebar::Theme => String::new(),
            Titlebar::Preset(preset) => format!("titlebars={}\n", preset.name()),
            Titlebar::Off => "titlebars=off\n".to_owned(),
        };
        let icons = ICON_SETS
            .iter()
            .find(|(set, _)| Some(*set) == self.icons)
            .map_or(String::new(), |(_, name)| format!("icons={name}\n"));
        let opacity = self
            .opacity
            .map_or(String::new(), |percent| format!("opacity={percent}\n"));
        format!(
            "theme={}\nmode={mode}\nseed={}\n{titlebar}{icons}{opacity}",
            self.preset.name(),
            seed
        )
    }

    /// Reads what [`Appearance::file`] writes; anything missing or unknown is the default.
    pub fn parse(file: &str) -> Appearance {
        let mut look = Appearance::default();
        for line in file.lines() {
            match line.split_once('=') {
                Some(("theme", name)) => {
                    look.preset = ThemePreset::from_name(name).unwrap_or(look.preset);
                }
                Some(("mode", "light")) => look.mode = Mode::Light,
                Some(("seed", name)) => {
                    let named = Seed::ALL.into_iter().find(|s| s.name() == name);
                    look.seed = named.or_else(|| custom_seed(name)).unwrap_or(look.seed);
                }
                Some(("opacity", value)) => {
                    look.opacity = value
                        .trim()
                        .parse()
                        .ok()
                        .filter(|percent| OPACITY_RANGE.contains(percent));
                }
                Some(("icons", name)) => {
                    look.icons = ICON_SETS
                        .iter()
                        .find(|(_, known)| *known == name)
                        .map(|(set, _)| *set);
                }
                Some(("titlebars", "off")) => look.titlebar = Titlebar::Off,
                Some(("titlebars", name)) => {
                    if let Some(preset) = ThemePreset::from_name(name) {
                        look.titlebar = Titlebar::Preset(preset);
                    }
                }
                _ => {}
            }
        }
        look
    }

    /// The owner's choice, falling back to the installation theme.
    pub fn load() -> Appearance {
        let personal = std::env::var_os("HOME").and_then(|home| {
            std::fs::read_to_string(
                std::path::PathBuf::from(home).join(".config/tessos/theme.conf"),
            )
            .ok()
        });
        Appearance::parse(
            &personal
                .or_else(|| std::fs::read_to_string(THEME_FILE).ok())
                .unwrap_or_default(),
        )
    }
}

/// Whether the desktop has a theme of TessOS to follow. Apps can run on other systems too.
pub fn has_theme() -> bool {
    let personal = std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join(".config/tessos/theme.conf"));
    personal.is_some_and(|path| path.is_file()) || std::path::Path::new(THEME_FILE).is_file()
}

/// Makes `theme` the one the frame draws with. Setting a theme asks for another frame, so it is set
/// only when it differs, and the icon set counts, which g1-ui's own theme leaves out.
pub fn use_theme(cx: &mut Cx, theme: UicTheme) {
    if current_theme() != theme || cx.theme() != theme.to_ui_theme() {
        apply_theme(cx, theme);
    }
}

pub fn custom_seed(value: &str) -> Option<Seed> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Seed::Custom(Color::hex(
        u32::from_str_radix(digits, 16).ok()?,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_accent_survives_the_file() {
        let look = Appearance {
            seed: custom_seed("#88aDe0").expect("RGB"),
            ..Default::default()
        };
        assert_eq!(Appearance::parse(&look.file()), look);
        assert!(custom_seed("#00FFZZ").is_none());
    }

    #[test]
    fn every_choice_survives_the_file() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                let look = Appearance {
                    preset,
                    mode,
                    seed: Seed::Teal,
                    titlebar: Titlebar::Preset(preset),
                    icons: None,
                    opacity: None,
                };
                assert_eq!(Appearance::parse(&look.file()), look);
                let off = Appearance {
                    titlebar: Titlebar::Off,
                    ..look
                };
                assert_eq!(Appearance::parse(&off.file()), off);
            }
        }
        for (set, _) in ICON_SETS {
            let look = Appearance {
                icons: Some(set),
                ..Default::default()
            };
            assert_eq!(Appearance::parse(&look.file()), look);
            assert_eq!(look.theme().style.icon_set, set);
        }
        assert_eq!(Appearance::parse("icons=nonsense\n").icons, None);
    }

    #[test]
    fn only_see_through_themes_show_the_desktop_by_the_chosen_opacity() {
        let glass = Appearance {
            preset: ThemePreset::Glass,
            opacity: Some(65),
            ..Default::default()
        };
        assert_eq!(Appearance::parse(&glass.file()), glass);
        assert!((glass.window_fill().a - 0.65).abs() < 0.001);
        let default = Appearance {
            opacity: None,
            ..glass
        };
        assert!((default.window_fill().a - 0.8).abs() < 0.001);
        for preset in ThemePreset::ALL {
            let look = Appearance { preset, ..glass };
            assert_eq!(look.see_through(), preset == ThemePreset::Glass);
            if preset != ThemePreset::Glass {
                assert_eq!(look.window_fill().a, 1.0, "{preset:?}");
            }
        }
        assert_eq!(Appearance::parse("opacity=5\n").opacity, None);
        assert_eq!(Appearance::parse("opacity=abc\n").opacity, None);
    }
}
