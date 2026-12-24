//! The 18 peer house styles from `themes.json`, seed-tinted into `UicTheme` and synced with
//! `g1_ui::Theme`.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use g1_ui::{Color, Cx, Font, Motion, Point, Shadow, Shadows, Theme};
use nanoserde::DeJson;

use crate::icon_sets::IconSet;
use crate::scheme::{Hue, Scheme, apply_scheme};
use crate::seed::{Seed, apply_seed, contrast};

const THEMES_JSON: &str = include_str!("../themes.json");

/// The zoom a scale of `1.0` stands for: component sizes are written in smaller units than they
/// read comfortably at.
const BASE_ZOOM: f32 = 1.1;

/// Light or dark color scheme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    Light,
    #[default]
    Dark,
}

impl Mode {
    pub fn toggle(self) -> Mode {
        match self {
            Mode::Light => Mode::Dark,
            Mode::Dark => Mode::Light,
        }
    }

    pub fn is_dark(self) -> bool {
        self == Mode::Dark
    }
}

/// Optional material treatment carried by a theme preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Material {
    #[default]
    Default,
    Glass,
    Android,
    Fluent,
    Adwaita,
    Terminal,
    Bauhaus,
    Clay,
    Blueprint,
    Zen,
    Game,
    Pixel,
}

impl Material {
    fn parse(raw: Option<&str>) -> Material {
        match raw {
            Some("glass") => Material::Glass,
            Some("android") => Material::Android,
            Some("fluent") => Material::Fluent,
            Some("adwaita") => Material::Adwaita,
            Some("terminal") => Material::Terminal,
            Some("bauhaus") => Material::Bauhaus,
            Some("clay") => Material::Clay,
            Some("blueprint") => Material::Blueprint,
            Some("zen") => Material::Zen,
            Some("game") => Material::Game,
            Some("pixel") => Material::Pixel,
            _ => Material::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FieldStyle {
    #[default]
    Box,
    Underline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitleStyle {
    #[default]
    Plain,
    Bar,
    Center,
    Double,
    Stripe,
}

/// Control sizing preset applied on top of a theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    Compact,
    #[default]
    Default,
    Comfortable,
}

/// The 18 built-in peer themes defined in `crates/uic/themes.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemePreset {
    Dusk,
    #[default]
    Office,
    Press,
    Bonbon,
    Folio,
    Signal,
    Classic,
    Glass,
    Material3,
    Fluent,
    Adwaita,
    Terminal,
    Bauhaus,
    Clay,
    Blueprint,
    Zen,
    Game,
    Pixel,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 18] = [
        ThemePreset::Dusk,
        ThemePreset::Office,
        ThemePreset::Press,
        ThemePreset::Bonbon,
        ThemePreset::Folio,
        ThemePreset::Signal,
        ThemePreset::Classic,
        ThemePreset::Glass,
        ThemePreset::Material3,
        ThemePreset::Fluent,
        ThemePreset::Adwaita,
        ThemePreset::Terminal,
        ThemePreset::Bauhaus,
        ThemePreset::Clay,
        ThemePreset::Blueprint,
        ThemePreset::Zen,
        ThemePreset::Game,
        ThemePreset::Pixel,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ThemePreset::Dusk => "Dusk",
            ThemePreset::Office => "Office",
            ThemePreset::Press => "Press",
            ThemePreset::Bonbon => "Bonbon",
            ThemePreset::Folio => "Folio",
            ThemePreset::Signal => "Signal",
            ThemePreset::Classic => "Classic",
            ThemePreset::Glass => "Glass",
            ThemePreset::Material3 => "Material 3",
            ThemePreset::Fluent => "Fluent",
            ThemePreset::Adwaita => "Adwaita",
            ThemePreset::Terminal => "Terminal",
            ThemePreset::Bauhaus => "Bauhaus",
            ThemePreset::Clay => "Clay",
            ThemePreset::Blueprint => "Blueprint",
            ThemePreset::Zen => "Zen",
            ThemePreset::Game => "Game",
            ThemePreset::Pixel => "Pixel",
        }
    }

    pub fn from_name(name: &str) -> Option<ThemePreset> {
        ThemePreset::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// Mode-independent metrics and styling hints for a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeStyle {
    pub size: f32,
    pub height: f32,
    pub gap: f32,
    pub radius: f32,
    pub panel_radius: f32,
    pub button_radius: Option<f32>,
    pub rounding: f32,
    pub border_width: f32,
    pub weight: u16,
    pub material: Material,
    pub icon_set: IconSet,
    pub uppercase_buttons: bool,
    pub field_style: FieldStyle,
    pub title_style: TitleStyle,
    pub font: Font,
    pub heading_font: Font,
    pub heading_italic: Font,
    pub mono_font: Font,
}

impl Default for ThemeStyle {
    fn default() -> ThemeStyle {
        ThemeStyle {
            size: 14.0,
            height: 36.0,
            gap: 16.0,
            radius: 6.0,
            panel_radius: 10.0,
            button_radius: None,
            rounding: 50.0,
            border_width: 1.0,
            weight: 600,
            material: Material::Default,
            icon_set: IconSet::default(),
            uppercase_buttons: false,
            field_style: FieldStyle::Box,
            title_style: TitleStyle::Plain,
            font: Font::REGULAR,
            heading_font: Font::MEDIUM,
            heading_italic: Font::MEDIUM,
            mono_font: Font::REGULAR,
        }
    }
}

/// Semantic colors and shadows for one mode of a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub canvas: Color,
    pub surface: Color,
    pub field: Color,
    pub text: Color,
    pub muted: Color,
    pub line: Color,
    pub border: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub emphasis: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub on_danger: Color,
    pub syntax: Color,
    pub literal: Color,
    pub panel_border: Option<Color>,
    pub control_border: Option<Color>,
    pub inset: Option<Color>,
    pub selection: Option<Color>,
    pub focus_ring: Option<Color>,
    pub segment_fill: Option<Color>,
    pub segment_text: Option<Color>,
    pub danger_border: Option<Color>,
    pub panel_shadow: Shadows,
    pub button_shadow: Shadows,
    /// Shadows of inputs, tracks and other wells.
    pub field_shadow: Shadows,
}

/// Resolved component theme, combining a preset's metrics, mode palette, seed tint, and overrides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UicTheme {
    pub mode: Mode,
    pub seed: Seed,
    pub style: ThemeStyle,
    pub palette: Palette,
    /// How large everything is drawn, on top of the monitor's scale; see [`UicTheme::with_scale`].
    pub scale: f32,
    pub density: Density,
    /// How much overlays, controls and panels animate.
    pub motion: Motion,
}

impl Default for UicTheme {
    fn default() -> UicTheme {
        UicTheme::preset(ThemePreset::default(), Mode::default(), Seed::Original)
    }
}

/// How much of the accent shows in the selection of a theme without a color for it.
pub(crate) const DEFAULT_SELECTION: f32 = 0.28;

impl UicTheme {
    /// Builds a theme from one of the 18 built-in presets, a mode, and a seed color.
    pub fn preset(preset: ThemePreset, mode: Mode, seed: Seed) -> UicTheme {
        let defs = builtin_themes();
        let def = defs
            .iter()
            .find(|d| d.name == preset.name())
            .expect("built-in theme preset missing from themes.json");
        let base = match mode {
            Mode::Light => &def.light,
            Mode::Dark => &def.dark,
        };
        UicTheme {
            mode,
            seed,
            style: def.style,
            palette: apply_seed(base, seed, def.style.material),
            scale: 1.0,
            density: Density::Default,
            motion: Motion::Subtle,
        }
    }

    /// Parses a JSON array of theme definitions in the `themes.json` schema.
    pub fn parse_json(json: &str) -> Result<Vec<ThemeDef>, String> {
        let raw: Vec<RawTheme> = DeJson::deserialize_json(json).map_err(|e| e.to_string())?;
        raw.into_iter().map(ThemeDef::from_raw).collect()
    }

    /// Builds a `UicTheme` from a plain `g1_ui::Theme` when no preset was applied explicitly.
    pub fn from_ui_theme(t: &Theme) -> UicTheme {
        UicTheme {
            mode: if t.dark { Mode::Dark } else { Mode::Light },
            seed: Seed::Original,
            style: ThemeStyle {
                size: t.text_size,
                height: t.control_height,
                radius: t.corner_radius,
                panel_radius: t.corner_radius + 2.0,
                ..ThemeStyle::default()
            },
            palette: Palette {
                canvas: t.background,
                surface: t.surface,
                field: t.panel,
                text: t.text,
                muted: t.text_muted,
                line: t.border,
                border: t.border_strong,
                accent: t.accent,
                on_accent: t.accent_text,
                emphasis: t.accent_hover,
                secondary: t.control,
                on_secondary: t.text,
                success: t.success,
                warning: t.warning,
                danger: t.danger,
                on_danger: Color::WHITE,
                syntax: t.accent,
                literal: t.success,
                panel_border: Some(t.border),
                control_border: None,
                inset: None,
                selection: Some(t.selection),
                focus_ring: None,
                segment_fill: None,
                segment_text: None,
                danger_border: None,
                panel_shadow: Shadows::default(),
                button_shadow: Shadows::default(),
                field_shadow: Shadows::default(),
            },
            scale: 1.0,
            density: Density::Default,
            motion: Motion::Subtle,
        }
    }

    pub fn with_radius(mut self, radius: f32) -> UicTheme {
        self.style.radius = radius.max(0.0);
        self.style.panel_radius = (radius + 2.0).max(0.0);
        self.style.button_radius = None;
        self
    }

    pub fn with_density(mut self, density: Density) -> UicTheme {
        self.density = density;
        match density {
            Density::Compact => {
                self.style.height = (self.style.height - 6.0).max(26.0);
                self.style.size = (self.style.size - 1.0).max(12.0);
            }
            Density::Default => {}
            Density::Comfortable => {
                self.style.height += 4.0;
                self.style.size += 1.0;
            }
        }
        self
    }

    /// A row height, control height or padding adjusted for the density: 0.8 of it when compact,
    /// 1.2 when comfortable, in whole units.
    pub fn dense(&self, length: f32) -> f32 {
        let factor = match self.density {
            Density::Compact => 0.8,
            Density::Default => 1.0,
            Density::Comfortable => 1.2,
        };
        (length * factor).round()
    }

    pub fn with_motion(mut self, motion: Motion) -> UicTheme {
        self.motion = motion;
        self
    }

    pub fn with_icon_set(mut self, icon_set: IconSet) -> UicTheme {
        self.style.icon_set = icon_set;
        self
    }

    /// Draws the whole interface `scale` times as large as by default: text, controls, icons and
    /// spacing together. The monitor's HiDPI scale applies on its own.
    pub fn with_scale(mut self, scale: f32) -> UicTheme {
        self.scale = scale;
        self
    }

    pub fn with_seed(mut self, seed: Seed) -> UicTheme {
        self.seed = seed;
        self.palette = apply_seed(&self.palette, seed, self.style.material);
        self
    }

    /// Dresses the theme in a hand-picked color scheme, with one of its hues as the accent, or the
    /// scheme's own one. It takes the place of a seed color.
    pub fn with_scheme(mut self, scheme: &Scheme, accent: Option<Hue>) -> UicTheme {
        self.seed = Seed::Original;
        self.palette = apply_scheme(&self.palette, scheme, self.mode, accent);
        self
    }

    pub fn button_radius(&self) -> f32 {
        match self.style.material {
            Material::Glass => 40.0,
            Material::Android => 32.0,
            _ => self.style.button_radius.unwrap_or(self.style.radius),
        }
    }

    /// Surface fill adjusted for translucent materials (Glass, Fluent, Blueprint, Game).
    pub fn surface_fill(&self) -> Color {
        match self.style.material {
            Material::Glass => {
                let film = if self.mode.is_dark() { 0.62 } else { 0.64 };
                self.palette.surface.with_alpha(film)
            }
            Material::Fluent => self.palette.surface.with_alpha(0.85),
            Material::Blueprint => self.palette.surface.with_alpha(0.86),
            Material::Game => self.palette.surface.with_alpha(0.87),
            _ => self.palette.surface,
        }
    }

    /// Backdrop blur radius for frosted surfaces (`0.0` for non-blurred materials).
    pub fn surface_blur(&self) -> f32 {
        match self.style.material {
            Material::Glass => 28.0,
            Material::Fluent => 14.0,
            _ => 0.0,
        }
    }

    pub fn panel_border(&self) -> Color {
        match self.style.material {
            Material::Glass => {
                if self.mode.is_dark() {
                    Color::rgba(1.0, 1.0, 1.0, 0.24)
                } else {
                    Color::rgba(1.0, 1.0, 1.0, 0.65)
                }
            }
            Material::Android | Material::Adwaita | Material::Clay | Material::Zen => {
                Color::TRANSPARENT
            }
            _ => self.palette.panel_border.unwrap_or(self.palette.line),
        }
    }

    /// Whether the material offers a backdrop.
    pub fn has_backdrop(&self) -> bool {
        matches!(
            self.style.material,
            Material::Glass
                | Material::Fluent
                | Material::Terminal
                | Material::Blueprint
                | Material::Game
                | Material::Pixel
        )
    }

    /// The fill of controls and pressed or hovered rows that show text in `palette.text`:
    /// `palette.secondary` where that stays readable, a shade of `palette.field` in themes whose
    /// secondary color is meant for `palette.on_secondary`.
    pub fn control_fill(&self) -> Color {
        let p = &self.palette;
        if contrast(p.text, p.secondary) >= 4.5 {
            p.secondary
        } else {
            p.field.lerp(p.text, 0.08)
        }
    }

    pub fn focus_color(&self) -> Color {
        self.palette.focus_ring.unwrap_or(self.palette.accent)
    }

    /// Converts into the underlying `g1_ui::Theme` so core controls match this preset.
    pub fn to_ui_theme(&self) -> Theme {
        let p = &self.palette;
        let dark = self.mode.is_dark();
        let mix_target = if dark { Color::WHITE } else { Color::BLACK };
        let control = self.control_fill();
        Theme {
            dark,
            background: p.canvas,
            surface: p.surface,
            panel: p.field,
            control,
            control_hover: control.lerp(mix_target, 0.08),
            control_active: control.lerp(mix_target, 0.16),
            border: p.line,
            border_strong: p.border,
            accent: p.accent,
            accent_hover: p.accent.lerp(mix_target, if dark { 0.12 } else { 0.14 }),
            accent_text: p.on_accent,
            selection: p
                .selection
                .unwrap_or_else(|| p.accent.with_alpha(DEFAULT_SELECTION)),
            text: p.text,
            text_muted: p.muted,
            danger: p.danger,
            warning: p.warning,
            success: p.success,
            font: self.style.font,
            text_size: self.style.size,
            line_height: 1.4,
            corner_radius: self.style.radius,
            control_height: self.style.height,
            motion: self.motion,
            field_shadows: p.field_shadow,
            knob_shadows: if self.style.material == Material::Clay {
                p.button_shadow
            } else {
                Shadows::default()
            },
        }
    }
}

/// Parsed theme entry with both light and dark palettes.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeDef {
    pub name: String,
    pub style: ThemeStyle,
    pub light: Palette,
    pub dark: Palette,
}

impl ThemeDef {
    pub fn resolve(&self, mode: Mode, seed: Seed) -> UicTheme {
        let base = match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        };
        UicTheme {
            mode,
            seed,
            style: self.style,
            palette: apply_seed(base, seed, self.style.material),
            scale: 1.0,
            density: Density::Default,
            motion: Motion::Subtle,
        }
    }

    fn from_raw(raw: RawTheme) -> Result<ThemeDef, String> {
        let field_style = match raw.style.field_style.as_deref() {
            Some("underline") => FieldStyle::Underline,
            _ => FieldStyle::Box,
        };
        let title_style = match raw.style.title_style.as_deref() {
            Some("bar") => TitleStyle::Bar,
            Some("center") => TitleStyle::Center,
            Some("double") => TitleStyle::Double,
            Some("stripe") => TitleStyle::Stripe,
            _ => TitleStyle::Plain,
        };
        let font = resolve_font(raw.style.font.as_deref(), false, false, Font::REGULAR);
        let heading_bold = raw.style.weight >= 550;
        let heading_font = resolve_font(
            raw.style.heading.as_deref().or(raw.style.font.as_deref()),
            heading_bold,
            false,
            if heading_bold { Font::MEDIUM } else { font },
        );
        let heading_italic = resolve_font(
            raw.style.heading.as_deref().or(raw.style.font.as_deref()),
            false,
            true,
            heading_font,
        );
        let mono_font = resolve_font(raw.style.mono.as_deref(), false, false, Font::REGULAR);
        let material = Material::parse(raw.style.material.as_deref());
        let icon_set = IconSet::parse(raw.style.icon_set.as_deref())
            .unwrap_or(IconSet::for_material(material));
        let style = ThemeStyle {
            size: raw.style.size,
            height: raw.style.height,
            gap: raw.style.gap,
            radius: raw.style.radius,
            panel_radius: raw.style.panel_radius,
            button_radius: raw.style.button_radius,
            rounding: raw.style.rounding,
            border_width: raw.style.width,
            weight: raw.style.weight,
            material,
            icon_set,
            uppercase_buttons: raw.style.button_case.as_deref() == Some("uppercase"),
            field_style,
            title_style,
            font,
            heading_font,
            heading_italic,
            mono_font,
        };
        Ok(ThemeDef {
            name: raw.name,
            style,
            light: parse_palette(&raw.light)?,
            dark: parse_palette(&raw.dark)?,
        })
    }
}

fn resolve_font(stack: Option<&str>, bold: bool, italic: bool, fallback: Font) -> Font {
    let Some(stack) = stack else {
        return fallback;
    };
    let families: Vec<&str> = stack
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\''))
        .filter(|s| !s.is_empty())
        .collect();
    if families.is_empty() {
        return fallback;
    }
    if families[0].eq_ignore_ascii_case("inter") && !italic {
        return if bold { Font::MEDIUM } else { Font::REGULAR };
    }
    Font::load_system(&families, bold, italic).unwrap_or(fallback)
}

fn builtin_themes() -> &'static [ThemeDef] {
    static THEMES: OnceLock<Vec<ThemeDef>> = OnceLock::new();
    THEMES.get_or_init(|| {
        UicTheme::parse_json(THEMES_JSON).expect("built-in themes.json must be valid")
    })
}

thread_local! {
    static ORNATE: Cell<bool> = const { Cell::new(false) };
}

/// Builds components with their theme's flair, which they otherwise leave out: card header
/// decorations (window buttons, shapes, title bars), titles and buttons rewritten in the theme's
/// manner (`[ CAPS ]`, lowercase) and, for `app_shell`, the material's backdrop. It applies to the
/// calls made inside `build`, not to elements made before and passed in.
pub fn ornate<R>(build: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ORNATE.set(self.0);
        }
    }
    let _restore = Restore(ORNATE.replace(true));
    build()
}

pub(crate) fn is_ornate() -> bool {
    ORNATE.get()
}

thread_local! {
    static ACTIVE_THEME: RefCell<Option<UicTheme>> = const { RefCell::new(None) };
}

/// Sets the active `UicTheme` for `g1-uic` components and updates `cx`'s `g1_ui::Theme` and zoom
/// to match.
pub fn apply_theme(cx: &mut Cx, theme: UicTheme) {
    ACTIVE_THEME.with(|cell| {
        *cell.borrow_mut() = Some(theme);
    });
    cx.set_theme(theme.to_ui_theme());
    cx.set_zoom(BASE_ZOOM * theme.scale);
}

/// Returns the active `UicTheme`, falling back to the current `g1_ui::Theme` when none was set.
pub fn current_theme() -> UicTheme {
    if let Some(theme) = ACTIVE_THEME.with(|cell| *cell.borrow()) {
        return theme;
    }
    let ui_theme = g1_ui::with_cx(|cx| cx.theme()).unwrap_or_default();
    UicTheme::from_ui_theme(&ui_theme)
}

pub(crate) fn parse_hex(s: &str) -> Result<Color, String> {
    let hex = s
        .strip_prefix('#')
        .ok_or_else(|| format!("expected hex color, got `{s}`"))?;
    let parse_byte =
        |pair: &str| u8::from_str_radix(pair, 16).map_err(|_| format!("invalid hex color `{s}`"));
    let expand = |ch: &str| {
        u8::from_str_radix(ch, 16)
            .map(|v| v * 17)
            .map_err(|_| format!("invalid hex color `{s}`"))
    };
    let (r, g, b, a) = match hex.len() {
        3 => (
            expand(&hex[0..1])?,
            expand(&hex[1..2])?,
            expand(&hex[2..3])?,
            255,
        ),
        4 => (
            expand(&hex[0..1])?,
            expand(&hex[1..2])?,
            expand(&hex[2..3])?,
            expand(&hex[3..4])?,
        ),
        6 => (
            parse_byte(&hex[0..2])?,
            parse_byte(&hex[2..4])?,
            parse_byte(&hex[4..6])?,
            255,
        ),
        8 => (
            parse_byte(&hex[0..2])?,
            parse_byte(&hex[2..4])?,
            parse_byte(&hex[4..6])?,
            parse_byte(&hex[6..8])?,
        ),
        _ => return Err(format!("unsupported hex length in `{s}`")),
    };
    Ok(Color::rgba(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        f32::from(a) / 255.0,
    ))
}

/// The layers of a CSS `box-shadow` value, as far as they fit.
fn parse_shadows(raw: Option<&str>) -> Shadows {
    let mut shadows = Shadows::default();
    let layers = raw.unwrap_or_default().split(',').filter_map(parse_shadow);
    for (slot, shadow) in shadows.iter_mut().zip(layers) {
        *slot = Some(shadow);
    }
    shadows
}

fn parse_shadow(layer: &str) -> Option<Shadow> {
    let mut nums = [0.0; 4];
    let mut count = 0;
    let mut color = None;
    let mut inset = false;
    for token in layer.split_whitespace() {
        if token == "inset" {
            inset = true;
        } else if token.starts_with('#') {
            color = parse_hex(token).ok();
        } else if let Ok(value) = token.trim_end_matches("px").parse::<f32>()
            && count < nums.len()
        {
            nums[count] = value;
            count += 1;
        }
    }
    let [x, y, blur, spread] = nums;
    Some(Shadow {
        offset: Point::new(x, y),
        blur,
        spread,
        color: color?,
        inset,
    })
}

fn opt_hex(raw: &Option<String>) -> Result<Option<Color>, String> {
    match raw {
        Some(s) => parse_hex(s).map(Some),
        None => Ok(None),
    }
}

fn parse_palette(raw: &RawPalette) -> Result<Palette, String> {
    Ok(Palette {
        canvas: parse_hex(&raw.canvas)?,
        surface: parse_hex(&raw.surface)?,
        field: parse_hex(&raw.field)?,
        text: parse_hex(&raw.text)?,
        muted: parse_hex(&raw.muted)?,
        line: parse_hex(&raw.line)?,
        border: parse_hex(&raw.border)?,
        accent: parse_hex(&raw.accent)?,
        on_accent: parse_hex(&raw.on_accent)?,
        emphasis: parse_hex(&raw.emphasis)?,
        secondary: parse_hex(&raw.secondary)?,
        on_secondary: parse_hex(&raw.on_secondary)?,
        success: parse_hex(&raw.success)?,
        warning: parse_hex(&raw.warning)?,
        danger: parse_hex(&raw.danger)?,
        on_danger: parse_hex(&raw.on_danger)?,
        syntax: parse_hex(&raw.syntax)?,
        literal: parse_hex(&raw.literal)?,
        panel_border: opt_hex(&raw.panel_border)?,
        control_border: opt_hex(&raw.control_border)?,
        inset: opt_hex(&raw.inset)?,
        selection: opt_hex(&raw.selection)?,
        focus_ring: opt_hex(&raw.focus_ring)?,
        segment_fill: opt_hex(&raw.segment_fill)?,
        segment_text: opt_hex(&raw.segment_text)?,
        danger_border: opt_hex(&raw.danger_border)?,
        panel_shadow: parse_shadows(raw.panel_shadow.as_deref()),
        button_shadow: parse_shadows(raw.button_shadow.as_deref()),
        field_shadow: parse_shadows(raw.field_shadow.as_deref()),
    })
}

#[derive(DeJson)]
struct RawTheme {
    name: String,
    style: RawStyle,
    light: RawPalette,
    dark: RawPalette,
}

#[derive(DeJson)]
struct RawStyle {
    font: Option<String>,
    heading: Option<String>,
    mono: Option<String>,
    size: f32,
    height: f32,
    gap: f32,
    radius: f32,
    #[nserde(rename = "panelRadius")]
    panel_radius: f32,
    #[nserde(rename = "buttonRadius")]
    button_radius: Option<f32>,
    rounding: f32,
    width: f32,
    weight: u16,
    material: Option<String>,
    #[nserde(rename = "iconSet")]
    icon_set: Option<String>,
    #[nserde(rename = "buttonCase")]
    button_case: Option<String>,
    #[nserde(rename = "fieldStyle")]
    field_style: Option<String>,
    #[nserde(rename = "titleStyle")]
    title_style: Option<String>,
}

#[derive(DeJson)]
struct RawPalette {
    canvas: String,
    surface: String,
    field: String,
    text: String,
    muted: String,
    line: String,
    border: String,
    accent: String,
    #[nserde(rename = "onAccent")]
    on_accent: String,
    emphasis: String,
    secondary: String,
    #[nserde(rename = "onSecondary")]
    on_secondary: String,
    success: String,
    warning: String,
    danger: String,
    #[nserde(rename = "onDanger")]
    on_danger: String,
    syntax: String,
    literal: String,
    #[nserde(rename = "panelBorder")]
    panel_border: Option<String>,
    #[nserde(rename = "controlBorder")]
    control_border: Option<String>,
    inset: Option<String>,
    selection: Option<String>,
    #[nserde(rename = "focusRing")]
    focus_ring: Option<String>,
    #[nserde(rename = "segmentFill")]
    segment_fill: Option<String>,
    #[nserde(rename = "segmentText")]
    segment_text: Option<String>,
    #[nserde(rename = "dangerBorder")]
    danger_border: Option<String>,
    #[nserde(rename = "panelShadow")]
    panel_shadow: Option<String>,
    #[nserde(rename = "buttonShadow")]
    button_shadow: Option<String>,
    #[nserde(rename = "fieldShadow")]
    field_shadow: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_18_presets_load_in_both_modes() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                let theme = UicTheme::preset(preset, mode, Seed::Original);
                let ui = theme.to_ui_theme();
                assert_eq!(ui.dark, mode.is_dark());
                assert!(ui.text_size > 0.0);
                assert!(ui.control_height > 0.0);
            }
        }
    }

    #[test]
    fn text_stays_readable_on_every_control_fill() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                for seed in Seed::ALL {
                    let theme = UicTheme::preset(preset, mode, seed);
                    let ratio = contrast(theme.palette.text, theme.control_fill());
                    assert!(ratio >= 4.5, "{preset:?} {mode:?} {seed:?}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn ornate_lasts_as_long_as_its_closure() {
        assert!(!is_ornate());
        ornate(|| {
            ornate(|| assert!(is_ornate()));
            assert!(is_ornate());
        });
        assert!(!is_ornate());
    }

    #[test]
    fn preset_lookup_round_trips() {
        for preset in ThemePreset::ALL {
            assert_eq!(ThemePreset::from_name(preset.name()), Some(preset));
        }
    }

    #[test]
    fn shadow_parser_keeps_every_layer() {
        let shadows = parse_shadows(Some("0 1px 3px #0003, inset 0 1px #fff"));
        let [Some(drop), Some(edge), None, ..] = shadows else {
            panic!("two layers, got {shadows:?}");
        };
        assert_eq!(
            (drop.offset, drop.blur, drop.inset),
            (Point::new(0.0, 1.0), 3.0, false)
        );
        assert_eq!((edge.offset, edge.inset), (Point::new(0.0, 1.0), true));
        assert_eq!(parse_shadows(Some("none")), Shadows::default());
    }
}
