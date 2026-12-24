//! Carries the theme to the programs that aren't TessOS apps: GTK, Qt, KDE's apps and the Ghostty
//! terminal.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use g1::ui::Color;
use g1::uic::{Mode, ThemeColors};

use crate::Appearance;

/// The GTK theme comes in two directories with the same kind of content. GTK reads a theme again
/// only when its name changes, so each switch writes the one that isn't selected.
const GTK_THEMES: [&str; 2] = ["tessos-a", "tessos-b"];

/// Square window corners for programs that draw their own header bar, because Hyprland rounds every
/// window. A corner such a program rounds itself is a hole under the title bar. The selectors
/// outweigh adw-gtk3's; menus and tooltips keep their corners. Firefox takes the radius of its tabs
/// bar from the header bar.
const GTK3_CORNERS: &str = "\
.background.background.background .titlebar,
.background.background.background headerbar,
.background.csd:not(.popup):not(tooltip) > decoration,
messagedialog.background.csd.csd,
window.csd.unified.unified:not(.solid-csd):not(.fullscreen):not(.tiled):not(.tiled-top):not(.tiled-bottom):not(.tiled-left):not(.tiled-right):not(.maximized),
window.csd.unified.unified:not(.solid-csd):not(.fullscreen):not(.tiled):not(.tiled-top):not(.tiled-bottom):not(.tiled-left):not(.tiled-right):not(.maximized) > decoration {
  border-radius: 0;
}
";

/// The same for GTK 4 and libadwaita.
const GTK4_CORNERS: &str = "window.csd { --window-radius: 0px; border-radius: 0; }\n";

/// The name of the KDE color scheme.
const KDE_SCHEME: &str = "TessOS";

/// The name of the theme's colors in the owner's `.config/tessos`, for programs that read them
/// themselves, such as plugins.
const PALETTE: &str = "palette.conf";

/// The colors for programs that can't draw translucent ones: those are laid over the window
/// background, and a selection over a panel.
pub fn flat_colors(look: Appearance) -> ThemeColors {
    let mut c = look.theme().colors();
    let canvas = c.canvas.with_alpha(1.);
    let flat = |color: Color| canvas.lerp(color.with_alpha(1.), color.a);
    for color in [
        &mut c.surface,
        &mut c.field,
        &mut c.text,
        &mut c.muted,
        &mut c.border,
    ] {
        *color = flat(*color);
    }
    // Lists and menus are on a panel.
    c.selection = c.surface.lerp(c.selection.with_alpha(1.), c.selection.a);
    c.canvas = canvas;
    c
}

/// The colors as `name=#rrggbb` lines, after the theme's name and its mode.
fn palette(c: &ThemeColors, look: Appearance) -> String {
    let mode = match look.mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    };
    let named = [
        ("canvas", c.canvas),
        ("surface", c.surface),
        ("field", c.field),
        ("text", c.text),
        ("muted", c.muted),
        ("border", c.border),
        ("selection", c.selection),
        ("accent", c.accent),
        ("on_accent", c.on_accent),
        ("emphasis", c.emphasis),
        ("danger", c.danger),
        ("success", c.success),
        ("warning", c.warning),
        ("syntax", c.syntax),
        ("literal", c.literal),
    ];
    let mut file = format!("theme={}\nmode={mode}\n", look.preset.name());
    for (name, color) in named {
        file += &format!("{name}={}\n", color.with_alpha(1.).to_hex());
    }
    file
}

fn gtk_colors(c: &ThemeColors) -> String {
    let named = [
        ("accent_color", c.emphasis),
        ("accent_bg_color", c.accent),
        ("accent_fg_color", c.on_accent),
        ("destructive_color", c.danger),
        ("destructive_bg_color", c.danger),
        ("destructive_fg_color", c.on_danger),
        ("error_color", c.danger),
        ("error_bg_color", c.danger),
        ("error_fg_color", c.on_danger),
        ("success_color", c.success),
        ("success_bg_color", c.success),
        ("success_fg_color", c.canvas),
        ("warning_color", c.warning),
        ("warning_bg_color", c.warning),
        ("warning_fg_color", c.canvas),
        ("window_bg_color", c.canvas),
        ("window_fg_color", c.text),
        ("view_bg_color", c.field),
        ("view_fg_color", c.text),
        ("headerbar_bg_color", c.surface),
        ("headerbar_fg_color", c.text),
        ("sidebar_bg_color", c.surface),
        ("sidebar_fg_color", c.text),
        ("card_bg_color", c.surface),
        ("card_fg_color", c.text),
        ("dialog_bg_color", c.surface),
        ("dialog_fg_color", c.text),
        ("popover_bg_color", c.surface),
        ("popover_fg_color", c.text),
        ("borders", c.border),
    ];
    named
        .iter()
        .map(|(name, color)| format!("@define-color {name} {};\n", color.to_hex()))
        .collect()
}

/// A Ghostty theme file: the window colors and the 16 terminal colors.
fn ghostty(c: &ThemeColors, mode: Mode) -> String {
    let (black, white, bright_white) = match mode {
        Mode::Dark => (c.field, c.text, c.text),
        Mode::Light => (c.text, c.muted, c.muted),
    };
    let hues = [
        c.danger, c.success, c.warning, c.emphasis, c.syntax, c.literal,
    ];
    let palette = std::iter::once(black)
        .chain(hues)
        .chain([white, c.muted])
        .chain(hues)
        .chain([bright_white]);
    let mut file = format!(
        "background = {}\nforeground = {}\ncursor-color = {}\nselection-background = {}\nselection-foreground = {}\n",
        c.canvas.to_hex(),
        c.text.to_hex(),
        c.accent.with_alpha(1.).to_hex(),
        c.selection.to_hex(),
        c.text.to_hex(),
    );
    for (index, color) in palette.enumerate() {
        file += &format!("palette = {index}={}\n", color.with_alpha(1.).to_hex());
    }
    file
}

/// A qt5ct or qt6ct color scheme. The values follow the order of `QPalette::ColorRole`, whose last
/// role, `Accent`, Qt 5 doesn't have.
fn qt_colors(c: &ThemeColors, version: u8) -> String {
    let roles = if version == 5 { 21 } else { 22 };
    let group = |text: Color| {
        [
            text,         // WindowText
            c.surface,    // Button
            c.surface,    // Light
            c.field,      // Midlight
            c.line,       // Dark
            c.border,     // Mid
            text,         // Text
            c.on_accent,  // BrightText
            text,         // ButtonText
            c.field,      // Base
            c.canvas,     // Window
            Color::BLACK, // Shadow
            c.accent,     // Highlight
            c.on_accent,  // HighlightedText
            c.emphasis,   // Link
            c.syntax,     // LinkVisited
            c.surface,    // AlternateBase
            c.canvas,     // NoRole
            c.surface,    // ToolTipBase
            text,         // ToolTipText
            c.muted,      // PlaceholderText
            c.accent,     // Accent
        ]
        .map(|color| format!("#ff{}", &color.with_alpha(1.).to_hex()[1..]))[..roles]
            .join(", ")
    };
    format!(
        "[ColorScheme]\nactive_colors={}\ndisabled_colors={}\ninactive_colors={}\n",
        group(c.text),
        group(c.muted),
        group(c.text),
    )
}

/// The color sections of a KDE color scheme, which `kdeglobals` and scheme files share.
fn kde_colors(c: &ThemeColors) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let rgb = |color: Color| {
        [color.r, color.g, color.b]
            .map(|v| ((v.clamp(0., 1.) * 255.).round() as u8).to_string())
            .join(",")
    };
    let section = |name, normal: Color, alternate: Color| {
        let selected = name == "Colors:Selection";
        let on = |color: Color| if selected { c.on_accent } else { color };
        let colors = [
            ("BackgroundNormal", normal),
            ("BackgroundAlternate", alternate),
            ("DecorationFocus", c.accent),
            ("DecorationHover", c.accent),
            ("ForegroundNormal", on(c.text)),
            ("ForegroundInactive", on(c.muted)),
            ("ForegroundActive", on(c.emphasis)),
            ("ForegroundLink", on(c.emphasis)),
            ("ForegroundVisited", on(c.syntax)),
            ("ForegroundNegative", on(c.danger)),
            ("ForegroundNeutral", on(c.warning)),
            ("ForegroundPositive", on(c.success)),
        ];
        (name, colors.map(|(key, color)| (key, rgb(color))).to_vec())
    };
    vec![
        section("Colors:Window", c.canvas, c.surface),
        section("Colors:View", c.field, c.surface),
        section("Colors:Button", c.surface, c.field),
        section("Colors:Header", c.surface, c.canvas),
        section("Colors:Header][Inactive", c.canvas, c.surface),
        section("Colors:Tooltip", c.surface, c.canvas),
        section("Colors:Complementary", c.surface, c.canvas),
        section("Colors:Selection", c.accent, c.accent),
    ]
}

/// The value of `key` in `[section]`, without an empty one.
fn get_key<'a>(ini: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let header = format!("[{section}]");
    ini.lines()
        .skip_while(|line| line.trim() != header)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// `ini` with the Breeze icons for `mode`, unless the owner chose other ones.
fn use_icons(ini: &str, section: &str, key: &str, mode: Mode) -> String {
    match get_key(ini, section, key) {
        Some(icons) if !matches!(icons, "breeze" | "breeze-dark") => ini.to_string(),
        _ => {
            let icons = match mode {
                Mode::Light => "breeze",
                Mode::Dark => "breeze-dark",
            };
            set_key(ini, section, key, icons)
        }
    }
}

/// `ini` with `key` in `[section]` set to `value`, keeping everything else.
fn set_key(ini: &str, section: &str, key: &str, value: &str) -> String {
    let header = format!("[{section}]");
    let entry = format!("{key}={value}");
    let mut lines: Vec<&str> = ini.lines().collect();
    let Some(start) = lines.iter().position(|line| line.trim() == header) else {
        lines.extend([header.as_str(), entry.as_str()]);
        return lines.join("\n") + "\n";
    };
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.starts_with('['))
        .map_or(lines.len(), |i| start + 1 + i);
    let found = lines[start + 1..end]
        .iter()
        .position(|line| line.split_once('=').is_some_and(|(k, _)| k.trim() == key));
    match found {
        Some(i) => lines[start + 1 + i] = &entry,
        None => lines.insert(start + 1, &entry),
    }
    lines.join("\n") + "\n"
}

fn read(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    g1::fs::write_atomic(path, text.as_bytes()).map_err(io::Error::other)
}

/// Point Ghostty at the theme, unless the owner's config already names one.
fn use_ghostty_theme(dir: &Path) -> io::Result<()> {
    let old = dir.join("config");
    let new = dir.join("config.ghostty");
    let (old_text, new_text) = (read(&old)?, read(&new)?);
    let themed = |text: &str| {
        text.lines().any(|line| {
            line.split_once('=')
                .is_some_and(|(k, _)| k.trim() == "theme")
        })
    };
    if themed(&old_text) || themed(&new_text) {
        return Ok(());
    }
    let (path, mut text) = if old.is_file() && !new.is_file() {
        (old, old_text)
    } else {
        (new, new_text)
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("theme = tessos\n");
    write(&path, &text)
}

impl Appearance {
    /// Writes the theme of GTK, Qt, KDE's apps and Ghostty and the palette for plugins into the
    /// owner's home. Returns the name of the GTK theme to select; `selected` is the one selected now.
    pub fn write_desktop(self, home: &Path, selected: &str) -> io::Result<&'static str> {
        let c = flat_colors(self);
        let config = home.join(".config");
        let name = GTK_THEMES[usize::from(selected == GTK_THEMES[0])];

        let base = match self.mode {
            Mode::Light => "adw-gtk3",
            Mode::Dark => "adw-gtk3-dark",
        };
        let overrides = gtk_colors(&c);
        let theme = home.join(".local/share/themes").join(name);
        for (version, corners) in [("gtk-3.0", GTK3_CORNERS), ("gtk-4.0", GTK4_CORNERS)] {
            let import =
                format!("@import url(\"file:///usr/share/themes/{base}/{version}/gtk.css\");");
            write(
                &theme.join(version).join("gtk.css"),
                &format!("{import}\n{overrides}{corners}"),
            )?;
        }

        // libadwaita ignores the GTK theme and reads only the owner's stylesheet.
        let gtk4 = config.join("gtk-4.0");
        write(
            &gtk4.join("tessos.css"),
            &format!("{overrides}{GTK4_CORNERS}"),
        )?;
        let user = gtk4.join("gtk.css");
        let css = read(&user)?;
        let import = "@import url(\"tessos.css\");";
        if !css.contains(import) {
            write(&user, &format!("{import}\n{css}"))?;
        }

        let ghostty_dir = config.join("ghostty");
        write(&ghostty_dir.join("themes/tessos"), &ghostty(&c, self.mode))?;
        use_ghostty_theme(&ghostty_dir)?;

        for version in [5, 6] {
            self.write_qt(&config, &c, version)?;
        }
        self.write_kde(home, &c)?;
        write(&config.join("tessos").join(PALETTE), &palette(&c, self))?;
        Ok(name)
    }

    fn write_qt(self, config: &Path, c: &ThemeColors, version: u8) -> io::Result<()> {
        let dir = config.join(format!("qt{version}ct"));
        let scheme = dir.join("colors/tessos.conf");
        write(&scheme, &qt_colors(c, version))?;
        let conf = dir.join(format!("qt{version}ct.conf"));
        let mut ini = read(&conf)?;
        for (section, key, value) in [
            ("Appearance", "style", "Fusion"),
            ("Fonts", "general", "\"Adwaita Sans,11\""),
            ("Fonts", "fixed", "\"Adwaita Mono,11\""),
        ] {
            if get_key(&ini, section, key).is_none() {
                ini = set_key(&ini, section, key, value);
            }
        }
        ini = use_icons(&ini, "Appearance", "icon_theme", self.mode);
        ini = set_key(&ini, "Appearance", "custom_palette", "true");
        let path = scheme.to_string_lossy();
        write(
            &conf,
            &set_key(&ini, "Appearance", "color_scheme_path", &path),
        )
    }

    /// KDE's apps read their colors from `kdeglobals`, whatever Qt's palette is. A color scheme the
    /// owner chose there stays.
    fn write_kde(self, home: &Path, c: &ThemeColors) -> io::Result<()> {
        let sections = kde_colors(c);
        let mut scheme = format!("[General]\nColorScheme={KDE_SCHEME}\nName={KDE_SCHEME}\n");
        for (section, colors) in &sections {
            scheme += &format!("\n[{section}]\n");
            for (key, value) in colors {
                scheme += &format!("{key}={value}\n");
            }
        }
        write(
            &home.join(".local/share/color-schemes/TessOS.colors"),
            &scheme,
        )?;

        let path = home.join(".config/kdeglobals");
        let old = read(&path)?;
        let mut ini = use_icons(&old, "Icons", "Theme", self.mode);
        if get_key(&ini, "General", "ColorScheme").is_none_or(|name| name == KDE_SCHEME) {
            ini = set_key(&ini, "General", "ColorScheme", KDE_SCHEME);
            // Apps that let their owner pick a scheme, such as Kate, otherwise start in Breeze.
            if get_key(&ini, "UiSettings", "ColorScheme").is_none() {
                ini = set_key(&ini, "UiSettings", "ColorScheme", KDE_SCHEME);
            }
            for (section, colors) in &sections {
                for (key, value) in colors {
                    ini = set_key(&ini, section, key, value);
                }
            }
        }
        write(&path, &ini)
    }

    /// Writes the desktop theme and has the running programs pick it up. Qt watches its settings
    /// itself. Needs the owner's session bus for GTK.
    pub fn apply_desktop(self, home: &Path) -> io::Result<()> {
        // The rest of the desktop changes even where the title bars can't be rendered.
        let titlebar = self.write_titlebar(home);
        const INTERFACE: &str = "org.gnome.desktop.interface";
        let selected = Command::new("/usr/bin/gsettings")
            .args(["get", INTERFACE, "gtk-theme"])
            .output()?;
        let selected = String::from_utf8_lossy(&selected.stdout);
        let name = self.write_desktop(home, selected.trim().trim_matches('\''))?;
        let scheme = match self.mode {
            Mode::Light => "prefer-light",
            Mode::Dark => "prefer-dark",
        };
        for (key, value) in [("color-scheme", scheme), ("gtk-theme", name)] {
            let status = Command::new("/usr/bin/gsettings")
                .args(["set", INTERFACE, key, value])
                .status()?;
            if !status.success() {
                return Err(io::Error::other(format!("gsettings could not set {key}")));
            }
        }
        crate::follow_titlebars(home)?;
        // pkill fails when no terminal is open.
        Command::new("/usr/bin/pkill")
            .args(["-USR2", "-u"])
            .arg(std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self")?).to_string())
            .args(["-x", "ghostty"])
            .stdout(Stdio::null())
            .status()?;
        // A plugin that can't follow the theme says so itself and doesn't hold up the desktop.
        drop(
            Command::new("/usr/bin/tess-plugins")
                .arg("theme")
                .env("HOME", home)
                .status(),
        );
        titlebar
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::uic::ThemePreset;

    #[test]
    fn every_theme_gives_complete_files() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                let own = Appearance {
                    preset,
                    mode,
                    ..Default::default()
                };
                for look in own.palettes() {
                    let c = flat_colors(look);
                    let terminal = ghostty(&c, mode);
                    assert_eq!(terminal.matches("palette = ").count(), 16);
                    // Every color is opaque `#rrggbb`.
                    for line in terminal.lines() {
                        let hex = line.rsplit_once('#').expect("color").1;
                        assert_eq!(hex.len(), 6, "{line}");
                    }
                    for line in palette(&c, look).lines().skip(2) {
                        let hex = line.split_once("=#").expect("color").1;
                        assert_eq!(hex.len(), 6, "{line}");
                    }
                    for (version, roles) in [(5, 21), (6, 22)] {
                        for line in qt_colors(&c, version).lines().skip(1) {
                            assert_eq!(line.split(", ").count(), roles);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn set_key_keeps_the_rest() {
        let ini = "[Appearance]\nstyle=kvantum\ncustom_palette=false\n[Fonts]\ngeneral=x\n";
        let ini = set_key(ini, "Appearance", "custom_palette", "true");
        let ini = set_key(&ini, "Appearance", "color_scheme_path", "/a");
        assert_eq!(
            ini,
            "[Appearance]\ncolor_scheme_path=/a\nstyle=kvantum\ncustom_palette=true\n[Fonts]\ngeneral=x\n"
        );
        assert_eq!(set_key("", "A", "k", "v"), "[A]\nk=v\n");
    }

    #[test]
    fn switching_keeps_the_owners_settings() {
        let home = std::env::temp_dir().join(format!("tess-ui-desktop-{}", std::process::id()));
        let file = |path: &str| std::fs::read_to_string(home.join(path)).expect("theme file");
        write(&home.join(".config/gtk-4.0/gtk.css"), "window {}\n").expect("user css");
        write(&home.join(".config/ghostty/config"), "font-size = 12").expect("user config");

        let dark = Appearance::default();
        let light = Appearance {
            mode: Mode::Light,
            ..dark
        };
        let first = dark.write_desktop(&home, "Adwaita").expect("write");
        let second = light.write_desktop(&home, first).expect("write again");
        assert_ne!(first, second);
        assert_eq!(
            file(".config/gtk-4.0/gtk.css"),
            "@import url(\"tessos.css\");\nwindow {}\n"
        );
        assert_eq!(
            file(".config/ghostty/config"),
            "font-size = 12\ntheme = tessos\n"
        );
        assert!(!home.join(".config/ghostty/config.ghostty").exists());
        assert!(file(".config/tessos/palette.conf").contains("mode=light\ncanvas=#"));
        let gtk3 = file(&format!(".local/share/themes/{second}/gtk-3.0/gtk.css"));
        assert!(gtk3.contains("themes/adw-gtk3/gtk-3.0"));
        let gtk4 = file(&format!(".local/share/themes/{second}/gtk-4.0/gtk.css"));
        assert!(gtk4.contains("themes/adw-gtk3/gtk-4.0"));
        assert!(gtk3.ends_with(GTK3_CORNERS));
        assert!(file(".config/gtk-4.0/tessos.css").ends_with(GTK4_CORNERS));

        for version in [5, 6] {
            let conf = file(&format!(".config/qt{version}ct/qt{version}ct.conf"));
            assert_eq!(get_key(&conf, "Appearance", "icon_theme"), Some("breeze"));
            assert!(conf.contains(&format!("qt{version}ct/colors/tessos.conf")));
        }
        let kde = file(".config/kdeglobals");
        assert_eq!(get_key(&kde, "General", "ColorScheme"), Some("TessOS"));
        assert_eq!(get_key(&kde, "UiSettings", "ColorScheme"), Some("TessOS"));
        assert_eq!(kde.matches("[Colors:").count(), 8);

        // Icons, fonts and KDE colors the owner chose stay.
        let own_qt = "[Appearance]\nicon_theme=Papirus\n[Fonts]\ngeneral=\"Inter,10\"\n";
        write(&home.join(".config/qt6ct/qt6ct.conf"), own_qt).expect("own qt");
        let own_kde = "[General]\nColorScheme=Nord\n[Icons]\nTheme=Papirus\n";
        write(&home.join(".config/kdeglobals"), own_kde).expect("own kde");
        dark.write_desktop(&home, second).expect("own choices");
        let qt = file(".config/qt6ct/qt6ct.conf");
        assert_eq!(get_key(&qt, "Appearance", "icon_theme"), Some("Papirus"));
        assert_eq!(get_key(&qt, "Fonts", "general"), Some("\"Inter,10\""));
        assert_eq!(file(".config/kdeglobals"), own_kde);

        // A theme the owner named themselves stays.
        write(&home.join(".config/ghostty/config"), "theme = Nord\n").expect("own theme");
        dark.write_desktop(&home, second).expect("third");
        assert_eq!(file(".config/ghostty/config"), "theme = Nord\n");
        std::fs::remove_dir_all(home).expect("remove scratch home");
    }
}
