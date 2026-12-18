//! The theme the owner chose, as the installer writes it and the apps read it.

use g1::uic::{Mode, Seed, ThemePreset, UicTheme};

/// Where an installed system keeps the choice.
pub const THEME_FILE: &str = "/etc/tessos/theme.conf";

/// The g1-uic theme of the desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Appearance {
    pub preset: ThemePreset,
    pub mode: Mode,
    pub seed: Seed,
}

impl Appearance {
    pub fn theme(self) -> UicTheme {
        UicTheme::preset(self.preset, self.mode, self.seed)
    }

    /// The contents of [`THEME_FILE`].
    pub fn file(self) -> String {
        let mode = match self.mode {
            Mode::Light => "light",
            Mode::Dark => "dark",
        };
        format!(
            "theme={}\nmode={mode}\nseed={}\n",
            self.preset.name(),
            self.seed.name()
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
                    look.seed = named.unwrap_or(look.seed);
                }
                _ => {}
            }
        }
        look
    }

    /// The system's choice.
    pub fn load() -> Appearance {
        Appearance::parse(&std::fs::read_to_string(THEME_FILE).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_survives_the_file() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                let look = Appearance {
                    preset,
                    mode,
                    seed: Seed::Teal,
                };
                assert_eq!(Appearance::parse(&look.file()), look);
            }
        }
    }
}
