//! Numbers on charts: round tick steps, their labels, and the palette series take colors from.

use g1_ui::Color;

use crate::seed::contrast;
use crate::theme::UicTheme;

/// A value axis: its ends and the distance between ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scale {
    pub(super) lo: f64,
    pub(super) hi: f64,
    pub(super) step: f64,
}

impl Scale {
    /// An axis with about `count` steps of 1, 2, 2.5 or 5 times a power of ten. Ends that aren't
    /// `fixed` move out to a tick.
    pub(super) fn new(lo: f64, hi: f64, count: f64, fixed: bool) -> Scale {
        let (mut lo, mut hi) = if lo.is_finite() && hi.is_finite() {
            (lo.min(hi), lo.max(hi))
        } else {
            (0.0, 1.0)
        };
        if hi - lo <= f64::EPSILON * hi.abs().max(1.0) * 8.0 {
            let pad = if hi == 0.0 { 1.0 } else { hi.abs() * 0.5 };
            (lo, hi) = (lo - pad, hi + pad);
        }
        let raw = (hi - lo) / count.max(1.0);
        let power = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 2.5, 5.0, 10.0]
            .into_iter()
            .map(|m| m * power)
            .find(|&s| s >= raw * 0.999)
            .unwrap_or(raw);
        if !fixed {
            lo = (lo / step + 1e-9).floor() * step;
            hi = (hi / step - 1e-9).ceil() * step;
        }
        Scale { lo, hi, step }
    }

    /// Where `v` lies between the ends, `0..1`.
    pub(super) fn at(&self, v: f64) -> f32 {
        ((v - self.lo) / (self.hi - self.lo)) as f32
    }

    pub(super) fn ticks(&self) -> Vec<f64> {
        let first = (self.lo / self.step - 1e-6).ceil() as i64;
        let last = (self.hi / self.step + 1e-6).floor() as i64;
        (first..=last.min(first + 100))
            .map(|i| i as f64 * self.step)
            .collect()
    }

    /// A tick's label: every tick of an axis gets the same decimals, and thousands become `K`
    /// once the axis reaches 10,000.
    pub(super) fn label(&self, v: f64) -> String {
        let largest = self.lo.abs().max(self.hi.abs());
        let (unit, suffix) = match largest {
            m if m >= 1e12 => (1e12, "T"),
            m if m >= 1e9 => (1e9, "B"),
            m if m >= 1e6 => (1e6, "M"),
            m if m >= 1e4 => (1e3, "K"),
            _ => (1.0, ""),
        };
        let step = self.step / unit;
        let decimals = (0..6)
            .find(|&d| {
                let shifted = step * 10f64.powi(d);
                (shifted - shifted.round()).abs() < 1e-6 * shifted.max(1.0)
            })
            .unwrap_or(6);
        let text = grouped(v / unit, decimals as usize);
        if v == 0.0 {
            text
        } else {
            format!("{text}{suffix}")
        }
    }
}

/// `v` with `decimals` digits after the point and commas between thousands.
fn grouped(v: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", v.abs());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    if v < 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// A value in full, with at most two decimals, or three significant digits below one.
pub(super) fn full(v: f64) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    let decimals = if v != 0.0 && v.abs() < 1.0 {
        ((-v.abs().log10()).ceil() as usize + 2).min(9)
    } else {
        2
    };
    let text = grouped(v, decimals);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Eight hues in an order whose neighbours stay apart under color blindness, stepped for light
/// surfaces and for dark ones.
const LIGHT: [u32; 8] = [
    0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647,
];
const DARK: [u32; 8] = [
    0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263,
];

pub(super) const HUES: usize = LIGHT.len();

/// The opaque color behind a chart.
pub(super) fn surface(t: &UicTheme) -> Color {
    let p = &t.palette;
    p.canvas
        .lerp(p.surface.with_alpha(1.0), p.surface.a)
        .with_alpha(1.0)
}

/// `color`, moved toward the text color until it stands out from the surface.
fn visible(t: &UicTheme, color: Color) -> Color {
    let behind = surface(t);
    (0..5)
        .map(|i| color.lerp(t.palette.text, i as f32 * 0.2).with_alpha(1.0))
        .find(|&c| contrast(c, behind) >= 2.0)
        .unwrap_or(t.palette.text)
}

/// The hue of a color in degrees, unless it is gray.
fn hue(c: Color) -> Option<f32> {
    let max = c.r.max(c.g).max(c.b);
    let span = max - c.r.min(c.g).min(c.b);
    if span < 0.12 {
        return None;
    }
    let sixth = if max == c.r {
        (c.g - c.b) / span
    } else if max == c.g {
        (c.b - c.r) / span + 2.0
    } else {
        (c.r - c.g) / span + 4.0
    };
    Some((sixth * 60.0).rem_euclid(360.0))
}

/// Colors for `count` series: the accent for a single one, else the eight hues in order, then
/// gray. `turn` starts the order at the hue nearest the accent; charts where any two colors can
/// touch, such as scatter plots, keep the first ones, which are the furthest apart.
pub(super) fn colors(t: &UicTheme, count: usize, turn: bool) -> Vec<Color> {
    if count == 1 {
        return vec![visible(t, t.palette.accent)];
    }
    let dark = contrast(surface(t), Color::WHITE) > contrast(surface(t), Color::BLACK);
    let hues = if dark { DARK } else { LIGHT }.map(Color::hex);
    let start = match hue(t.palette.accent) {
        Some(accent) if turn => {
            let away = |c: Color| {
                let d = (hue(c).unwrap_or(0.0) - accent).abs();
                d.min(360.0 - d)
            };
            (0..HUES)
                .min_by(|&a, &b| away(hues[a]).total_cmp(&away(hues[b])))
                .unwrap_or(0)
        }
        _ => 0,
    };
    (0..count)
        .map(|i| {
            if i < HUES {
                visible(t, hues[(start + i) % HUES])
            } else {
                visible(t, t.palette.muted)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, Seed, ThemePreset};

    #[test]
    fn ticks_are_round_and_hold_the_data() {
        let s = Scale::new(0.0, 47.0, 5.0, false);
        assert_eq!(s.ticks(), [0.0, 10.0, 20.0, 30.0, 40.0, 50.0]);
        let s = Scale::new(-0.13, 0.31, 5.0, false);
        assert_eq!((s.lo, s.step), (-0.2, 0.1));
        assert!(s.hi >= 0.31 && s.ticks().len() == 7);
        for (lo, hi) in [(5.0, 5.0), (0.0, 0.0), (f64::INFINITY, f64::NEG_INFINITY)] {
            let s = Scale::new(lo, hi, 5.0, false);
            assert!(s.hi > s.lo && s.ticks().len() > 1, "{s:?}");
        }
    }

    #[test]
    fn labels_agree_along_an_axis() {
        let s = Scale::new(0.0, 1.0, 4.0, false);
        assert_eq!(
            (s.label(0.0), s.label(0.75)),
            ("0.00".into(), "0.75".into())
        );
        let s = Scale::new(0.0, 20_000.0, 4.0, false);
        assert_eq!((s.label(0.0), s.label(5000.0)), ("0".into(), "5K".into()));
        let s = Scale::new(-3000.0, 3000.0, 6.0, false);
        assert_eq!(s.label(-2000.0), "-2,000");
        assert_eq!(full(1_234_567.891), "1,234,567.89");
        assert_eq!(
            (full(0.0), full(-0.05), full(40.0)),
            ("0".into(), "-0.05".into(), "40".into())
        );
    }

    #[test]
    fn series_stand_out_in_every_theme() {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                for seed in Seed::ALL {
                    let t = UicTheme::preset(preset, mode, seed);
                    for count in [1, 8, 9] {
                        for c in colors(&t, count, true) {
                            assert!(contrast(c, surface(&t)) >= 2.0, "{preset:?} {mode:?}");
                        }
                    }
                }
            }
        }
    }
}
