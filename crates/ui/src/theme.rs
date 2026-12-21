//! The theme the owner chose, as the installer writes it and the apps read it.

use g1::ui::Color;
use g1::uic::{IconSet, Mode, Seed, ThemePreset, UicTheme};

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
}

/// The icon sets the owner can choose, with their names in [`THEME_FILE`].
pub const ICON_SETS: [(IconSet, &str); 5] = [
    (IconSet::Lucide, "lucide"),
    (IconSet::Thin, "thin"),
    (IconSet::Bold, "bold"),
    (IconSet::Filled, "filled"),
    (IconSet::Pixel, "pixel"),
];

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
        format!(
            "theme={}\nmode={mode}\nseed={}\n{titlebar}{icons}",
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
}
