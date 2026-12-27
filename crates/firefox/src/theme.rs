//! The theme in Firefox's terms: the colors as its extension API takes them, and stylesheets for what
//! that API has no say in.
//!
//! The extension names the theme in `additional_backgrounds_size`, the one value of a theme that
//! Firefox passes on as it is. It ends up in the `style` of the window's root element as
//! `--lwt-background-size`, so the stylesheet holds the shapes of every theme and selects on that
//! name, and a change of theme shows at once although Firefox reads the file only when it starts.

use std::fmt::Write;

use g1::ui::{Color, Shadows};
use g1::uic::{FieldStyle, Mode, Seed, ThemeColors, ThemePreset, UicTheme};
use tess_ui::{Appearance, flat_colors};

/// The background image that Firefox wants before it takes a size for it.
const NO_IMAGE: &str = r#"{"linear-gradient":"transparent, transparent"}"#;

/// The widest shadow of a panel, in pixels. Its window grows by as much on every side.
const PANEL_SHADOW: f32 = 12.0;

/// The largest radius of menus and popups, whose rows start at the edge.
const POPUP_RADIUS: f32 = 16.0;

/// The largest radius of the address bar, which grows into a list when it is used.
const FIELD_RADIUS: f32 = 24.0;

/// The window while no other theme is chosen in Firefox and the extension hasn't started.
const STARTING: &str = r#":root[theme-effective-id="default-theme@mozilla.org"]"#;

/// The pages of Firefox that `userContent.css` colors. The new tab page gets its colors from the
/// extension.
const PAGES: [&str; 12] = [
    "about:addons",
    "about:certificate",
    "about:config",
    "about:logins",
    "about:policies",
    "about:preferences",
    "about:processes",
    "about:profiles",
    "about:protections",
    "about:settings",
    "about:support",
    "about:unloads",
];

/// The contrast that text needs, of WCAG's level AA.
const READABLE: f32 = 4.5;

/// The contrast of two opaque colors, from 1 to 21, as WCAG defines it.
fn contrast(a: Color, b: Color) -> f32 {
    let light = |c: Color| {
        let [r, g, b] = [c.r, c.g, c.b].map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// The name of a theme in its mode, as the stylesheet selects on it.
fn name(preset: ThemePreset, mode: Mode) -> String {
    let preset = preset.name().to_ascii_lowercase().replace(' ', "-");
    let mode = match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    };
    format!("tessos-{preset}-{mode}")
}

/// Each color of a Firefox theme: its name in the extension API, the CSS variable that Firefox puts it
/// in, and its value.
fn colors(look: Appearance) -> Vec<(&'static str, &'static str, Color)> {
    let c = flat_colors(look);
    let shade = |amount| c.surface.lerp(c.text, amount);
    // The canvas of Classic is a desktop, on which its text doesn't read.
    let canvas = if contrast(c.canvas, c.text) < READABLE {
        shade(0.12)
    } else {
        c.canvas
    };
    // The only color of the window that Firefox leaves translucent is that of inactive ones, which
    // the stylesheet uses for all in a see-through theme.
    let (window, toolbar) = if look.see_through() {
        let opacity = f32::from(look.window_opacity()) / 100.0;
        (canvas.with_alpha(opacity), c.surface.with_alpha(0.5))
    } else {
        (canvas, c.surface)
    };
    vec![
        ("frame", "--lwt-accent-color", canvas),
        ("frame_inactive", "--lwt-accent-color-inactive", window),
        ("tab_background_text", "--lwt-text-color", c.text),
        ("tab_selected", "--tab-background-color-selected", toolbar),
        ("tab_text", "--tab-text-color-selected", c.text),
        ("tab_line", "--lwt-tab-line-color", c.accent),
        ("tab_loading", "--tab-icon-fill-loading", c.accent),
        ("toolbar", "--toolbar-background-color", toolbar),
        ("toolbar_text", "--toolbar-text-color", c.text),
        (
            "toolbar_top_separator",
            "--tabs-navbar-separator-color",
            c.line,
        ),
        (
            "toolbar_bottom_separator",
            "--chrome-content-separator-color",
            c.line,
        ),
        (
            "toolbar_vertical_separator",
            "--toolbarseparator-color",
            c.border,
        ),
        ("icons", "--toolbarbutton-icon-fill", c.text),
        (
            "icons_attention",
            "--toolbarbutton-icon-fill-attention",
            c.emphasis,
        ),
        (
            "button_background_hover",
            "--toolbarbutton-background-color-hover",
            shade(0.12),
        ),
        (
            "button_background_active",
            "--toolbarbutton-background-color-active",
            shade(0.2),
        ),
        ("toolbar_field", "--toolbar-field-background-color", c.field),
        ("toolbar_field_text", "--toolbar-field-text-color", c.text),
        (
            "toolbar_field_border",
            "--toolbar-field-border-color",
            c.border,
        ),
        (
            "toolbar_field_focus",
            "--toolbar-field-background-color-focus",
            c.field,
        ),
        (
            "toolbar_field_text_focus",
            "--toolbar-field-text-color-focus",
            c.text,
        ),
        (
            "toolbar_field_border_focus",
            "--toolbar-field-border-color-focus",
            c.accent,
        ),
        (
            "toolbar_field_highlight",
            "--lwt-toolbar-field-highlight",
            c.accent,
        ),
        (
            "toolbar_field_highlight_text",
            "--lwt-toolbar-field-highlight-text",
            c.on_accent,
        ),
        ("popup", "--panel-background-color", c.surface),
        ("popup_text", "--panel-text-color", c.text),
        ("popup_border", "--panel-border-color", c.border),
        (
            "popup_highlight",
            "--urlbarview-background-color-selected",
            c.selection,
        ),
        (
            "popup_highlight_text",
            "--urlbarview-text-color-selected",
            c.text,
        ),
        ("sidebar", "--sidebar-background-color", c.surface),
        ("sidebar_text", "--sidebar-text-color", c.text),
        ("sidebar_border", "--sidebar-border-color", c.line),
        ("ntp_background", "--newtab-background-color", canvas),
        (
            "ntp_card_background",
            "--newtab-background-color-secondary",
            c.surface,
        ),
        ("ntp_text", "--newtab-text-primary-color", c.text),
    ]
}

fn scheme(mode: Mode) -> &'static str {
    match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    }
}

/// The message for the extension: the argument of `theme.update`, or `null` while the plugin is off.
/// Everything in it is a name or a color of ours, so nothing needs escaping.
pub(crate) fn message(look: Option<Appearance>) -> String {
    let Some(look) = look else {
        return r#"{"theme":null}"#.into();
    };
    let colors: Vec<String> = colors(look)
        .iter()
        .map(|(key, _, color)| format!(r#""{key}":"{}""#, color.to_hex()))
        .collect();
    format!(
        r#"{{"theme":{{"colors":{{{}}},"images":{{"additional_backgrounds":[{NO_IMAGE}]}},"properties":{{"additional_backgrounds_size":["{}"],"color_scheme":"{}"}}}}}}"#,
        colors.join(","),
        name(look.preset, look.mode),
        scheme(look.mode),
    )
}

/// A rule whose variables win over Firefox's own.
fn rule(selector: &str, variables: &[(&str, String)]) -> String {
    let mut css = format!("{selector} {{\n");
    for (name, value) in variables {
        let _ = writeln!(css, "  {name}: {value} !important;");
    }
    css + "}\n"
}

fn px(length: f32) -> String {
    format!("{length}px")
}

fn shadow(shadows: &Shadows) -> String {
    let layers: Vec<String> = shadows
        .iter()
        .flatten()
        .map(|s| {
            let inset = if s.inset { "inset " } else { "" };
            let (x, y) = (s.offset.x, s.offset.y);
            format!(
                "{inset}{x}px {y}px {}px {}px {}",
                s.blur,
                s.spread,
                s.color.to_hex()
            )
        })
        .collect();
    if layers.is_empty() {
        "none".into()
    } else {
        layers.join(", ")
    }
}

/// How far the shadows reach out of what casts them.
fn reach(shadows: &Shadows) -> f32 {
    shadows
        .iter()
        .flatten()
        .filter(|s| !s.inset)
        .map(|s| s.offset.x.abs().max(s.offset.y.abs()) + s.blur + s.spread)
        .fold(0.0, f32::max)
}

/// A font of the theme's kind among the ones every TessOS has. The interface of the apps has its fonts
/// built in, where Firefox can't get at them.
fn font(preset: ThemePreset) -> Option<&'static str> {
    use ThemePreset::{Blueprint, Dusk, Folio, Pixel, Terminal};
    match preset {
        Dusk | Terminal | Blueprint | Pixel => Some("\"Adwaita Mono\", monospace"),
        Folio => Some("Crimson, Georgia, serif"),
        _ => None,
    }
}

/// The radii that Firefox's windows and pages share.
fn radii(theme: &UicTheme) -> Vec<(&'static str, String)> {
    let style = &theme.style;
    let popup = px(style.panel_radius.min(POPUP_RADIUS));
    vec![
        ("--border-radius-xsmall", px(style.radius.min(2.0))),
        ("--border-radius-small", px(style.radius.min(4.0))),
        ("--border-radius-medium", px(style.radius)),
        ("--border-radius-large", popup.clone()),
        ("--border-radius-xlarge", popup),
        ("--button-border-radius", px(theme.button_radius())),
        ("--input-border-radius", px(style.radius)),
        ("--border-width", px(style.border_width)),
    ]
}

/// The shape of a theme in the windows of Firefox.
fn shape(selector: &str, preset: ThemePreset, mode: Mode) -> String {
    // The seed and the palette only color.
    let theme = UicTheme::preset(preset, mode, Seed::default());
    let style = &theme.style;
    let popup = px(style.panel_radius.min(POPUP_RADIUS));
    let field = px(theme.button_radius().min(FIELD_RADIUS));
    let mut variables = radii(&theme);
    variables.extend([
        ("--tab-border-radius", px(style.radius)),
        ("--urlbar-border-radius", field.clone()),
        ("--urlbarview-border-radius", field),
        ("--popup-border-radius", popup.clone()),
        ("--panel-border-radius", popup),
        (
            "--panel-menuitem-border-radius",
            px(style.radius.min(style.panel_radius / 2.0)),
        ),
        (
            "--urlbar-input-container-border-width",
            px(style.border_width),
        ),
        (
            "--tab-box-shadow-selected",
            shadow(&theme.palette.button_shadow),
        ),
    ]);
    let panel = &theme.palette.panel_shadow;
    let room = reach(panel);
    if room <= PANEL_SHADOW {
        variables.extend([
            ("--panel-box-shadow", shadow(panel)),
            ("--panel-box-shadow-margin", px(room)),
        ]);
    }
    if let Some(font) = font(preset) {
        variables.push(("font-family", font.into()));
    }
    let mut css = rule(selector, &variables);
    if style.field_style == FieldStyle::Underline {
        let line = [("border-style", "none none solid".to_owned())];
        css += &rule(&format!("{selector} .urlbar-background"), &line);
    }
    css
}

/// The accent, which Firefox's themes can only give to a few places. It is in variables that the
/// extension sets, so it changes with them.
fn accent() -> Vec<(&'static str, String)> {
    let accent = "var(--lwt-tab-line-color)";
    let shade = |percent| {
        format!("color-mix(in srgb, {accent}, var(--lwt-toolbar-field-highlight-text) {percent}%)")
    };
    vec![
        ("--color-accent-primary", accent.into()),
        ("--color-accent-primary-hover", shade(12)),
        ("--color-accent-primary-active", shade(22)),
        (
            "--button-text-color-primary",
            "var(--lwt-toolbar-field-highlight-text)".into(),
        ),
        ("--focus-outline-color", accent.into()),
        (
            "--link-color",
            "var(--toolbarbutton-icon-fill-attention)".into(),
        ),
        ("--tab-border-color-selected", accent.into()),
        ("--tab-border-color-selected-leading", accent.into()),
        ("--tab-border-color-selected-trailing", accent.into()),
    ]
}

/// The contents of the stylesheet for Firefox's windows.
pub(crate) fn chrome(look: Appearance) -> String {
    let mut css = String::from("/* Written by tess-firefox at each change of theme. */\n\n");
    let mut start: Vec<(&str, String)> = colors(look)
        .iter()
        .map(|(_, variable, color)| (*variable, color.to_hex()))
        .collect();
    start.extend([
        ("color-scheme", scheme(look.mode).to_owned()),
        ("--toolbar-color-scheme", scheme(look.mode).to_owned()),
        ("--toolbox-background-image", "none".into()),
        (
            "--toolbox-background-color",
            "var(--lwt-accent-color)".into(),
        ),
        (
            "--toolbox-background-color-inactive",
            "var(--lwt-accent-color-inactive)".into(),
        ),
        ("--toolbox-text-color", "var(--lwt-text-color)".into()),
        (
            "--toolbox-text-color-inactive",
            "var(--lwt-text-color)".into(),
        ),
    ]);
    css += &rule(STARTING, &start);
    css += &rule(
        &format!(":root:is([style*=\"tessos-\"], {})", &STARTING[5..]),
        &accent(),
    );
    css += &shape(STARTING, look.preset, look.mode);
    for preset in ThemePreset::ALL {
        for mode in [Mode::Light, Mode::Dark] {
            let selector = format!(":root[style*=\"{};\"]", name(preset, mode));
            css += &shape(&selector, preset, mode);
        }
    }

    let glass = [(
        "background-color",
        "var(--lwt-accent-color-inactive)".to_owned(),
    )];
    // Any theme can be see-through, and in the others this color is as opaque as the frame's.
    let selector = format!(
        ":root[customtitlebar][style*=\"tessos-\"] body,\n{} body",
        STARTING.replacen("[", "[customtitlebar][", 1)
    );
    let _ = write!(
        css,
        "@media (-moz-gtk-csd-transparency-available) {{\n{}}}\n",
        rule(&selector, &glass)
    );
    css
}

/// The contents of the stylesheet for Firefox's own pages, such as its settings.
pub(crate) fn content(look: Appearance) -> String {
    let theme = look.theme();
    let c: ThemeColors = flat_colors(look);
    let control = c.surface.lerp(c.text, 0.08);
    let canvas = if contrast(c.canvas, c.text) < READABLE {
        control
    } else {
        c.canvas
    };
    let mut variables: Vec<(&str, String)> = [
        ("--background-color-canvas", canvas),
        ("--background-color-box", c.surface),
        ("--text-color", c.text),
        ("--text-color-deemphasized", c.muted),
        ("--border-color", c.border),
        ("--border-color-deemphasized", c.line),
        ("--border-color-interactive", c.border),
        ("--card-border-color", c.line),
        ("--color-accent-primary", c.accent),
        (
            "--color-accent-primary-hover",
            c.accent.lerp(c.on_accent, 0.12),
        ),
        (
            "--color-accent-primary-active",
            c.accent.lerp(c.on_accent, 0.22),
        ),
        ("--focus-outline-color", c.accent),
        ("--link-color", c.emphasis),
        ("--link-color-hover", c.emphasis),
        ("--link-color-active", c.emphasis),
        ("--link-color-visited", c.emphasis),
        ("--button-text-color-primary", c.on_accent),
        ("--button-background-color", control),
        (
            "--button-background-color-hover",
            control.lerp(c.text, 0.08),
        ),
        (
            "--button-background-color-active",
            control.lerp(c.text, 0.16),
        ),
        ("--button-text-color", c.text),
        ("--input-background-color", c.field),
        ("--input-text-color", c.text),
        ("--panel-background-color", c.surface),
        ("--panel-text-color", c.text),
    ]
    .into_iter()
    .map(|(variable, color)| (variable, color.to_hex()))
    .collect();
    variables.push(("color-scheme", scheme(look.mode).into()));
    variables.extend(radii(&theme));
    if let Some(font) = font(look.preset) {
        variables.push(("font-family", font.into()));
    }
    let pages: Vec<String> = PAGES
        .iter()
        .map(|page| format!("url-prefix(\"{page}\")"))
        .collect();
    format!(
        "/* Written by tess-firefox at each change of theme. */\n\n@-moz-document {} {{\n{}}}\n",
        pages.join(",\n  "),
        rule(":root", &variables)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks() -> impl Iterator<Item = Appearance> {
        ThemePreset::ALL.into_iter().flat_map(|preset| {
            [Mode::Light, Mode::Dark].map(|mode| Appearance {
                preset,
                mode,
                ..Default::default()
            })
        })
    }

    #[test]
    fn every_theme_has_a_shape_the_extension_can_name() {
        let css = chrome(Appearance::default());
        for look in looks() {
            let name = name(look.preset, look.mode);
            assert!(message(Some(look)).contains(&format!("_size\":[\"{name}\"]")));
            // The shape itself, and the line under the address bar of some themes.
            let shapes = css.matches(&format!("[style*=\"{name};\"]")).count();
            let style = look.theme().style.field_style;
            assert_eq!(shapes, 1 + usize::from(style == FieldStyle::Underline));
        }
    }

    #[test]
    fn stylesheets_are_complete() {
        for look in looks() {
            for css in [chrome(look), content(look)] {
                assert_eq!(css.matches('{').count(), css.matches('}').count());
                assert!(!css.contains("NaN") && !css.contains("inf"));
            }
        }
    }

    #[test]
    fn text_reads_on_what_it_is_on() {
        for look in looks()
            .flat_map(Appearance::palettes)
            .flat_map(Appearance::accents)
        {
            let colors = colors(look);
            let color = |key: &str| {
                let found = colors.iter().find(|(name, _, _)| *name == key);
                found.expect(key).2
            };
            for (text, back) in [
                ("tab_background_text", "frame"),
                ("toolbar_text", "popup"),
                ("toolbar_field_text", "toolbar_field"),
                ("popup_highlight_text", "popup_highlight"),
                ("ntp_text", "ntp_background"),
            ] {
                let found = contrast(color(text), color(back));
                let name = format!(
                    "{} {} {}",
                    name(look.preset, look.mode),
                    look.palette_name(),
                    look.accent_name()
                );
                assert!(found >= READABLE, "{name}: {text} on {back}: {found}");
            }
        }
    }

    #[test]
    fn only_see_through_windows_are_translucent() {
        for look in looks().flat_map(|look| {
            [
                look,
                look.with_see_through(true),
                look.with_see_through(false),
            ]
        }) {
            let message = message(Some(look));
            let window = message.split("frame_inactive\":\"").nth(1).expect("window");
            let color = window.split('"').next().expect("color");
            let expected = if look.see_through() { 9 } else { 7 };
            assert_eq!(color.len(), expected, "{color}");
        }
    }

    #[test]
    fn the_extension_and_the_host_name_each_other() {
        let host = include_str!("../files/tessos_theme.json");
        let extension = include_str!("../files/extension/manifest.json");
        let script = include_str!("../files/extension/background.js");
        assert!(host.contains(&format!("[\"{}\"]", crate::EXTENSION)));
        assert!(extension.contains(&format!("\"id\": \"{}\"", crate::EXTENSION)));
        assert!(host.contains("\"name\": \"tessos_theme\""));
        assert!(script.contains("connectNative(\"tessos_theme\")"));
    }
}
