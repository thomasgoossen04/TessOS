//! OKLCH seed-color re-tinting for `g1-uic` palettes.
//!
//! Matches the gallery's algorithm: shifts hues toward the chosen seed while keeping source
//! luminance, reduces chroma to stay inside sRGB, preserves hue offsets on secondary/syntax roles
//! (and keeps status colors fixed outside `Material::Terminal`), and enforces >= 4.5:1 contrast on
//! foreground/background pairs.

use g1_ui::{Color, Shadows};

use crate::theme::{Material, Palette};

/// Seed color applied across a theme palette.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Seed {
    #[default]
    Original,
    Red,
    Orange,
    Amber,
    Yellow,
    Lime,
    Green,
    Mint,
    Teal,
    Cyan,
    Blue,
    Indigo,
    Violet,
    Magenta,
    Pink,
    Brown,
    Gray,
    Custom(Color),
}

impl Seed {
    pub const ALL: [Seed; 17] = [
        Seed::Original,
        Seed::Red,
        Seed::Orange,
        Seed::Amber,
        Seed::Yellow,
        Seed::Lime,
        Seed::Green,
        Seed::Mint,
        Seed::Teal,
        Seed::Cyan,
        Seed::Blue,
        Seed::Indigo,
        Seed::Violet,
        Seed::Magenta,
        Seed::Pink,
        Seed::Brown,
        Seed::Gray,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Seed::Original => "Original",
            Seed::Red => "Red",
            Seed::Orange => "Orange",
            Seed::Amber => "Amber",
            Seed::Yellow => "Yellow",
            Seed::Lime => "Lime",
            Seed::Green => "Green",
            Seed::Mint => "Mint",
            Seed::Teal => "Teal",
            Seed::Cyan => "Cyan",
            Seed::Blue => "Blue",
            Seed::Indigo => "Indigo",
            Seed::Violet => "Violet",
            Seed::Magenta => "Magenta",
            Seed::Pink => "Pink",
            Seed::Brown => "Brown",
            Seed::Gray => "Gray",
            Seed::Custom(_) => "Custom",
        }
    }

    pub fn color(self) -> Option<Color> {
        Some(match self {
            Seed::Original => return None,
            Seed::Red => Color::hex(0xe73535),
            Seed::Orange => Color::hex(0xef711b),
            Seed::Amber => Color::hex(0xee9c09),
            Seed::Yellow => Color::hex(0xf5d01a),
            Seed::Lime => Color::hex(0x99c623),
            Seed::Green => Color::hex(0x2caa51),
            Seed::Mint => Color::hex(0x32cc93),
            Seed::Teal => Color::hex(0x00958c),
            Seed::Cyan => Color::hex(0x06bed9),
            Seed::Blue => Color::hex(0x2478ef),
            Seed::Indigo => Color::hex(0x4c4ddb),
            Seed::Violet => Color::hex(0x893de4),
            Seed::Magenta => Color::hex(0xd129c1),
            Seed::Pink => Color::hex(0xf04888),
            Seed::Brown => Color::hex(0x8c5734),
            Seed::Gray => Color::hex(0x868686),
            Seed::Custom(c) => c,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Lch {
    pub(crate) c: f64,
    pub(crate) h: f64,
    pub(crate) lum: f64,
}

fn srgb_to_linear(v: f32) -> f64 {
    let v = f64::from(v.clamp(0.0, 1.0));
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> f32 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as f32 / 255.0
}

fn luminance(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The WCAG contrast ratio of two opaque colors, from `1.0` to `21.0`.
pub(crate) fn contrast(a: Color, b: Color) -> f64 {
    let of = |c: Color| {
        luminance(
            srgb_to_linear(c.r),
            srgb_to_linear(c.g),
            srgb_to_linear(c.b),
        )
    };
    let (la, lb) = (of(a), of(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub(crate) fn to_lch(color: Color) -> Lch {
    let r = srgb_to_linear(color.r);
    let g = srgb_to_linear(color.g);
    let b = srgb_to_linear(color.b);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let y = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    Lch {
        c: a.hypot(y),
        h: y.atan2(a),
        lum: luminance(r, g, b),
    }
}

fn oklch_to_linear(l_in: f64, c: f64, cos_h: f64, sin_h: f64) -> [f64; 3] {
    let a = c * cos_h;
    let b = c * sin_h;
    let l = (l_in + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (l_in - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (l_in - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
}

pub(crate) fn tone(h: f64, c: f64, lum: f64, alpha: f32) -> Color {
    let cos_h = h.cos();
    let sin_h = h.sin();
    let mut low = 0.0;
    let mut high = c;
    let mut colour = [lum, lum, lum];
    for i in 0..12 {
        let cand_c = if i == 0 { c } else { (low + high) * 0.5 };
        let mut a = 0.0;
        let mut b = 1.0;
        for _ in 0..15 {
            let mid = (a + b) * 0.5;
            let [r, g, bl] = oklch_to_linear(mid, cand_c, cos_h, sin_h);
            if luminance(r, g, bl) < lum {
                a = mid;
            } else {
                b = mid;
            }
        }
        let test = oklch_to_linear((a + b) * 0.5, cand_c, cos_h, sin_h);
        if test.iter().all(|&v| (0.0..=1.0).contains(&v)) {
            colour = test;
            low = cand_c;
            if i == 0 {
                break;
            }
        } else {
            high = cand_c;
        }
    }
    Color::rgba(
        linear_to_srgb(colour[0]),
        linear_to_srgb(colour[1]),
        linear_to_srgb(colour[2]),
        alpha,
    )
}

#[derive(Clone, Copy)]
enum Role {
    Neutral,
    Canvas,
    Accent,
    Rotated,
}

pub(crate) fn ensure_contrast(fg: Color, bg: Color) -> Color {
    let a = to_lch(fg);
    let b = to_lch(bg);
    let ratio = (a.lum.max(b.lum) + 0.05) / (a.lum.min(b.lum) + 0.05);
    if ratio >= 4.5 {
        return fg;
    }
    let target = if b.lum < 0.18 {
        (b.lum + 0.05) * 4.56 - 0.05
    } else {
        (b.lum + 0.05) / 4.56 - 0.05
    };
    tone(a.h, a.c, target.clamp(0.0, 1.0), fg.a)
}

/// Returns `base` tinted with `seed` using `material`'s rules.
pub fn apply_seed(base: &Palette, seed: Seed, material: Material) -> Palette {
    let Some(seed_color) = seed.color() else {
        return *base;
    };
    let seed_lch = to_lch(seed_color);
    let primary = to_lch(base.accent);
    let monochrome = material == Material::Terminal;
    let rotation = seed_lch.h - primary.h;
    let rotate_canvas = material == Material::Pixel;

    let paint = |color: Color, role: Role| -> Color {
        let orig = to_lch(color);
        if orig.lum < 0.0001 || orig.lum > 0.9999 {
            return color;
        }
        let mut hue = seed_lch.h;
        let mut chroma = orig.c;
        match role {
            Role::Accent => {
                chroma = (orig.c * 0.64 + seed_lch.c * 0.48).min(0.25);
            }
            Role::Rotated if orig.c > 0.025 && !monochrome => {
                hue = orig.h + rotation;
            }
            Role::Canvas if rotate_canvas => {
                hue = orig.h + rotation;
            }
            Role::Neutral | Role::Canvas | Role::Rotated => {
                if orig.c < 0.004 && !monochrome {
                    chroma = 0.003;
                }
            }
        }
        if monochrome {
            chroma = orig.c.max(0.028);
        }
        if seed == Seed::Brown {
            chroma *= 0.69;
        }
        if seed == Seed::Gray {
            chroma = 0.0;
        }
        tone(hue, chroma, orig.lum, color.a)
    };

    let tint = |shadows: Shadows| {
        shadows.map(|layer| {
            layer.map(|mut shadow| {
                shadow.color = paint(shadow.color, Role::Neutral);
                shadow
            })
        })
    };

    let mut out = Palette {
        canvas: paint(base.canvas, Role::Canvas),
        surface: paint(base.surface, Role::Neutral),
        field: paint(base.field, Role::Neutral),
        text: paint(base.text, Role::Neutral),
        muted: paint(base.muted, Role::Neutral),
        line: paint(base.line, Role::Neutral),
        border: paint(base.border, Role::Neutral),
        accent: paint(base.accent, Role::Accent),
        on_accent: paint(base.on_accent, Role::Neutral),
        emphasis: paint(base.emphasis, Role::Rotated),
        secondary: paint(base.secondary, Role::Rotated),
        on_secondary: paint(base.on_secondary, Role::Rotated),
        success: if monochrome {
            paint(base.success, Role::Neutral)
        } else {
            base.success
        },
        warning: if monochrome {
            paint(base.warning, Role::Neutral)
        } else {
            base.warning
        },
        danger: if monochrome {
            paint(base.danger, Role::Neutral)
        } else {
            base.danger
        },
        on_danger: if monochrome {
            paint(base.on_danger, Role::Neutral)
        } else {
            base.on_danger
        },
        syntax: paint(base.syntax, Role::Rotated),
        literal: paint(base.literal, Role::Rotated),
        panel_border: base.panel_border.map(|c| paint(c, Role::Neutral)),
        control_border: base.control_border.map(|c| paint(c, Role::Accent)),
        inset: base.inset.map(|c| paint(c, Role::Neutral)),
        selection: base.selection.map(|c| paint(c, Role::Neutral)),
        focus_ring: base.focus_ring.map(|c| paint(c, Role::Accent)),
        segment_fill: base.segment_fill.map(|c| paint(c, Role::Neutral)),
        segment_text: base.segment_text.map(|c| paint(c, Role::Neutral)),
        danger_border: base.danger_border.map(|c| {
            if monochrome {
                paint(c, Role::Neutral)
            } else {
                c
            }
        }),
        panel_shadow: tint(base.panel_shadow),
        button_shadow: tint(base.button_shadow),
        field_shadow: tint(base.field_shadow),
    };

    out.on_accent = ensure_contrast(out.on_accent, out.accent);
    out.on_secondary = ensure_contrast(out.on_secondary, out.secondary);
    out.text = ensure_contrast(out.text, out.surface);
    out.muted = ensure_contrast(out.muted, out.field);
    out.emphasis = ensure_contrast(out.emphasis, out.surface);
    out.on_danger = ensure_contrast(out.on_danger, out.danger);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Mode, ThemePreset, UicTheme};

    #[test]
    fn original_seed_returns_base_unchanged() {
        let t = UicTheme::preset(ThemePreset::Office, Mode::Light, Seed::Original);
        let t2 = apply_seed(&t.palette, Seed::Original, t.style.material);
        assert_eq!(t.palette, t2);
    }

    #[test]
    fn gray_seed_desaturates_accent_and_keeps_status_colors() {
        let orig = UicTheme::preset(ThemePreset::Office, Mode::Light, Seed::Original);
        let gray = UicTheme::preset(ThemePreset::Office, Mode::Light, Seed::Gray);
        assert!((gray.palette.accent.r - gray.palette.accent.g).abs() <= 0.01);
        assert!((gray.palette.accent.g - gray.palette.accent.b).abs() <= 0.01);
        assert_eq!(orig.palette.success, gray.palette.success);
        assert_eq!(orig.palette.danger, gray.palette.danger);
    }

    #[test]
    fn terminal_tints_status_colors_too() {
        let orig = UicTheme::preset(ThemePreset::Terminal, Mode::Dark, Seed::Original);
        let red = UicTheme::preset(ThemePreset::Terminal, Mode::Dark, Seed::Red);
        assert_ne!(orig.palette.success, red.palette.success);
    }

    #[test]
    fn a_terminal_accent_keeps_its_own_chroma_as_in_the_gallery() {
        let t = UicTheme::preset(ThemePreset::Terminal, Mode::Light, Seed::Red);
        assert_eq!(t.palette.accent.to_hex(), "#66302c");
    }

    #[test]
    fn seeded_foregrounds_meet_contrast() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                for seed in [
                    Seed::Red,
                    Seed::Yellow,
                    Seed::Blue,
                    Seed::Violet,
                    Seed::Gray,
                ] {
                    let t = UicTheme::preset(preset, mode, seed);
                    let p = &t.palette;
                    assert!(
                        contrast(p.on_accent, p.accent) >= 4.4,
                        "{preset:?} {mode:?} {seed:?} on_accent contrast"
                    );
                    assert!(
                        contrast(p.text, p.surface) >= 4.4,
                        "{preset:?} {mode:?} {seed:?} text contrast"
                    );
                }
            }
        }
    }
}
