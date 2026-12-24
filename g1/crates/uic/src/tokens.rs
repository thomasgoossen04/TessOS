//! Shared visual tokens: `Variant`, `Tone`, and `Size`.

use g1_ui::Color;

use crate::seed::contrast;
use crate::theme::UicTheme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Variant {
    Primary,
    #[default]
    Secondary,
    Outline,
    Ghost,
    Danger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Size {
    Sm,
    #[default]
    Md,
    Lg,
}

pub fn tone_color(t: &UicTheme, tone: Tone) -> Color {
    match tone {
        Tone::Neutral => t.palette.muted,
        Tone::Accent => t.palette.accent,
        Tone::Success => t.palette.success,
        Tone::Warning => t.palette.warning,
        Tone::Danger => t.palette.danger,
    }
}

/// [`tone_color`] as text or an icon (`Neutral` is the text color): where that color is too close
/// to the tone's tint over a panel or a selected row, `emphasis` stands in for the accent and the
/// color moves toward the text color until it reads.
pub fn tone_text(t: &UicTheme, tone: Tone) -> Color {
    let p = &t.palette;
    let color = match tone {
        Tone::Neutral => return p.text,
        Tone::Accent if !reads(t, tone, p.accent) => p.emphasis,
        _ => tone_color(t, tone),
    };
    (0..4)
        .map(|step| color.lerp(p.text, step as f32 * 0.25))
        .find(|&candidate| reads(t, tone, candidate))
        .unwrap_or(p.text)
}

/// Whether `color` has 4.5:1 contrast on `tone`'s tint over the surface and over the selection.
fn reads(t: &UicTheme, tone: Tone, color: Color) -> bool {
    let over = |base: Color, top: Color| base.lerp(top.with_alpha(1.0), top.a).with_alpha(1.0);
    let selected = t.palette.selection.map(|s| over(t.palette.surface, s));
    [Some(t.palette.surface), selected]
        .into_iter()
        .flatten()
        .all(|base| contrast(color, over(base, tone_surface(t, tone))) >= 4.5)
}

pub fn tone_surface(t: &UicTheme, tone: Tone) -> Color {
    match tone {
        Tone::Neutral => t.palette.field,
        Tone::Accent => t.palette.accent.with_alpha(0.14),
        Tone::Success => t.palette.success.with_alpha(0.14),
        Tone::Warning => t.palette.warning.with_alpha(0.15),
        Tone::Danger => t.palette.danger.with_alpha(0.14),
    }
}

pub fn tone_border(t: &UicTheme, tone: Tone) -> Color {
    match tone {
        Tone::Neutral => t.palette.line,
        Tone::Accent => t.palette.accent.with_alpha(0.36),
        Tone::Success => t.palette.success.with_alpha(0.36),
        Tone::Warning => t.palette.warning.with_alpha(0.38),
        Tone::Danger => t.palette.danger.with_alpha(0.36),
    }
}

pub fn size_height(size: Size) -> f32 {
    match size {
        Size::Sm => 26.0,
        Size::Md => 32.0,
        Size::Lg => 38.0,
    }
}

pub fn size_pad_x(size: Size) -> f32 {
    match size {
        Size::Sm => 10.0,
        Size::Md => 14.0,
        Size::Lg => 18.0,
    }
}

pub fn size_text(size: Size) -> f32 {
    match size {
        Size::Sm => 12.0,
        Size::Md => 13.0,
        Size::Lg => 14.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::Seed;
    use crate::theme::{Mode, ThemePreset};

    #[test]
    fn tone_text_reads_on_its_tint_in_every_theme() {
        let tones = [Tone::Accent, Tone::Success, Tone::Warning, Tone::Danger];
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                for seed in Seed::ALL {
                    let t = UicTheme::preset(preset, mode, seed);
                    for tone in tones {
                        let color = tone_text(&t, tone);
                        assert!(
                            reads(&t, tone, color),
                            "{preset:?} {mode:?} {seed:?} {tone:?}"
                        );
                    }
                }
            }
        }
    }
}
