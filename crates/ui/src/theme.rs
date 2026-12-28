//! The theme the owner chose, as the installer writes it and the apps read it.

use g1::ui::{Color, Cx};
use g1::uic::{
    Hue, IconSet, Material, Mode, SCHEMES, Scheme, Seed, ThemePreset, UicTheme, apply_theme,
    current_theme,
};

/// Where an installed system keeps the choice.
pub const THEME_FILE: &str = "/etc/tessos/theme.conf";

/// The g1-uic theme of the desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Appearance {
    pub preset: ThemePreset,
    pub mode: Mode,
    /// The accent in the theme's own colors.
    pub seed: Seed,
    /// The palette the theme wears; `None` is its own colors.
    pub scheme: Option<&'static Scheme>,
    /// The accent among the palette's colors; `None` is the palette's own choice, which is never
    /// named here.
    pub hue: Option<Hue>,
    pub titlebar: Titlebar,
    /// The side of the title bars' buttons; `None` is the side of the title bars' theme.
    pub buttons: Option<ButtonSide>,
    /// The icon set of every TessOS interface; `None` is the theme's own.
    pub icons: Option<IconSet>,
    /// Whether windows and panels let the desktop through; `None` is as the theme has it, which
    /// only Glass does for windows.
    pub translucent: Option<bool>,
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
pub(crate) const PANEL_OPACITY: f32 = 0.72;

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

/// The side of a title bar its buttons are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSide {
    Left,
    Right,
}

impl ButtonSide {
    pub const ALL: [ButtonSide; 2] = [ButtonSide::Left, ButtonSide::Right];

    /// The name in [`THEME_FILE`] and in the title bar plugin's `style`.
    pub fn name(self) -> &'static str {
        match self {
            ButtonSide::Left => "left",
            ButtonSide::Right => "right",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ButtonSide::Left => "Left",
            ButtonSide::Right => "Right",
        }
    }

    pub fn translated_label(self) -> String {
        match self {
            ButtonSide::Left => g1::uic::tr!("Left"),
            ButtonSide::Right => g1::uic::tr!("Right"),
        }
    }
}

impl Appearance {
    pub fn theme(self) -> UicTheme {
        let theme = match self.scheme {
            Some(scheme) => UicTheme::preset(self.preset, self.mode, Seed::Original)
                .with_scheme(scheme, self.hue),
            None => UicTheme::preset(self.preset, self.mode, self.seed),
        };
        match self.icons {
            Some(set) => theme.with_icon_set(set),
            None => theme,
        }
    }

    /// The palettes to choose from, each as this look in it, after the theme's own colors.
    pub fn palettes(self) -> impl Iterator<Item = Appearance> {
        let schemes = SCHEMES.iter().map(Some);
        std::iter::once(None)
            .chain(schemes)
            .map(move |scheme| Appearance {
                scheme,
                hue: if scheme == self.scheme {
                    self.hue
                } else {
                    None
                },
                ..self
            })
    }

    pub fn palette_name(self) -> &'static str {
        self.scheme.map_or("Theme's own", |scheme| scheme.name)
    }

    pub fn translated_palette_name(self) -> String {
        match self.scheme {
            Some(scheme) => scheme.name.to_owned(),
            None => g1::uic::tr!("Theme's own"),
        }
    }

    /// The accents to choose from, each as this look with it: the palette's colors, or the seeds
    /// in the theme's own colors.
    pub fn accents(self) -> Vec<Appearance> {
        match self.scheme {
            Some(scheme) => scheme
                .hues()
                .into_iter()
                .map(|hue| Appearance {
                    hue: (hue != scheme.accent).then_some(hue),
                    ..self
                })
                .collect(),
            None => Seed::ALL
                .into_iter()
                .map(|seed| Appearance { seed, ..self })
                .collect(),
        }
    }

    pub fn accent_name(self) -> &'static str {
        match self.scheme {
            Some(scheme) => self.hue.unwrap_or(scheme.accent).name(),
            None => self.seed.name(),
        }
    }

    /// Whether both have the same theme in the same colors, whatever their icons and windows.
    pub fn same_theme(self, other: Appearance) -> bool {
        self.preset == other.preset
            && self.mode == other.mode
            && self.scheme == other.scheme
            && if self.scheme.is_some() {
                self.hue == other.hue
            } else {
                self.seed == other.seed
            }
    }

    /// Whether windows let the desktop, which Hyprland blurs, through them.
    pub fn see_through(self) -> bool {
        self.translucent
            .unwrap_or_else(|| self.theme().style.material == Material::Glass)
    }

    /// This look with see-through windows or without.
    pub fn with_see_through(self, on: bool) -> Appearance {
        let own = Appearance {
            translucent: None,
            ..self
        };
        Appearance {
            translucent: (own.see_through() != on).then_some(on),
            ..self
        }
    }

    /// The background of a card that lies on the desktop, such as a bar or a widget.
    pub fn surface_fill(self) -> Color {
        let fill = self.theme().surface_fill();
        match self.translucent {
            Some(true) => fill.with_alpha(fill.a.min(PANEL_OPACITY)),
            Some(false) => fill.with_alpha(1.0),
            None => fill,
        }
    }

    /// The background of a panel that floats over windows, such as a popup of the bar: as
    /// [`Appearance::surface_fill`], but never too clear to read on.
    pub fn panel_fill(self) -> Color {
        let fill = self.surface_fill();
        fill.with_alpha(fill.a.max(PANEL_OPACITY))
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
        let scheme = self
            .scheme
            .map_or(String::new(), |scheme| format!("palette={}\n", scheme.name));
        let hue = self
            .hue
            .map_or(String::new(), |hue| format!("accent={}\n", hue.name()));
        let titlebar = match self.titlebar {
            Titlebar::Theme => String::new(),
            Titlebar::Preset(preset) => format!("titlebars={}\n", preset.name()),
            Titlebar::Off => "titlebars=off\n".to_owned(),
        };
        let buttons = self
            .buttons
            .map_or(String::new(), |side| format!("buttons={}\n", side.name()));
        let icons = ICON_SETS
            .iter()
            .find(|(set, _)| Some(*set) == self.icons)
            .map_or(String::new(), |(_, name)| format!("icons={name}\n"));
        let translucent = self.translucent.map_or(String::new(), |on| {
            format!("see-through={}\n", if on { "on" } else { "off" })
        });
        let opacity = self
            .opacity
            .map_or(String::new(), |percent| format!("opacity={percent}\n"));
        format!(
            "theme={}\nmode={mode}\nseed={}\n{scheme}{hue}{titlebar}{buttons}{icons}{translucent}{opacity}",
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
                Some(("palette", name)) => look.scheme = Scheme::from_name(name),
                Some(("accent", name)) => look.hue = Hue::from_name(name),
                Some(("see-through", "on")) => look.translucent = Some(true),
                Some(("see-through", "off")) => look.translucent = Some(false),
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
                Some(("buttons", name)) => {
                    look.buttons = ButtonSide::ALL.into_iter().find(|side| side.name() == name);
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
        look.hue = look.scheme.and_then(|scheme| {
            look.hue
                .filter(|hue| *hue != scheme.accent && scheme.hues().contains(hue))
        });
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

/// Makes `theme` the one the frame draws with and keeps the active translation catalog in sync.
/// Setting a theme asks for another frame, so it is set only when it differs, and the icon set
/// counts, which g1-ui's own theme leaves out.
pub fn use_theme(cx: &mut Cx, theme: UicTheme) {
    crate::i18n::sync(cx);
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
                    ..Default::default()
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
        for side in ButtonSide::ALL {
            let look = Appearance {
                buttons: Some(side),
                ..Default::default()
            };
            assert_eq!(Appearance::parse(&look.file()), look);
        }
        assert_eq!(Appearance::parse("buttons=nonsense\n").buttons, None);
    }

    #[test]
    fn every_palette_and_accent_survives_the_file() {
        let plain = Appearance::default();
        assert_eq!(plain.palettes().count(), 1 + SCHEMES.len());
        assert_eq!(plain.palettes().next(), Some(plain));
        assert!(!plain.file().contains("palette="));
        for palette in plain.palettes() {
            let mut names = Vec::new();
            for look in palette.accents() {
                assert_eq!(Appearance::parse(&look.file()), look);
                assert!(!names.contains(&look.accent_name()));
                names.push(look.accent_name());
            }
            // The palette's own accent is one of the choices.
            assert!(palette.accents().contains(&palette));
        }
        let nord = Appearance::parse("palette=Nord\naccent=Orange\n");
        let colors = Scheme::from_name("Nord").expect("Nord").dark;
        assert_eq!(nord.theme().palette.accent, colors.orange);
        // Another palette starts with its own accent, and the chosen one keeps its own.
        assert!(nord.palettes().any(|look| look == nord));
        assert_eq!(nord.palettes().filter(|look| look.hue.is_some()).count(), 1);
    }

    #[test]
    fn an_unknown_palette_or_accent_is_the_default() {
        assert_eq!(
            Appearance::parse("palette=nonsense\naccent=Red\n"),
            Appearance::default()
        );
        // Nord has no pink of its own, and cyan is its accent anyway.
        for accent in ["Pink", "Cyan", "nonsense"] {
            let look = Appearance::parse(&format!("palette=Nord\naccent={accent}\n"));
            assert_eq!((look.palette_name(), look.hue), ("Nord", None));
        }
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
        for preset in ThemePreset::ALL {
            let own = Appearance { preset, ..glass };
            for on in [true, false] {
                let look = own.with_see_through(on);
                assert_eq!(look.see_through(), on, "{preset:?}");
                assert_eq!(Appearance::parse(&look.file()), look);
                assert_eq!(look.window_fill().a < 1.0, on, "{preset:?}");
                if look != own {
                    assert_eq!(look.surface_fill().a < 1.0, on, "{preset:?}");
                    assert_eq!(look.panel_fill().a < 1.0, on, "{preset:?}");
                }
                assert_eq!(look.with_see_through(own.see_through()), own);
            }
        }
        assert_eq!(Appearance::parse("opacity=5\n").opacity, None);
        assert_eq!(Appearance::parse("opacity=abc\n").opacity, None);
    }
}
