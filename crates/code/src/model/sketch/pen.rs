//! Strokes, and how they catch on the paper.

use g1::Rng;

use super::grid::Grid;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Dot {
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    /// How hard the pen is pressed, up to 1.
    pub press: f32,
}

/// Strokes that are drawn together.
#[derive(Debug, Default)]
pub(crate) struct Pen {
    dots: Vec<Dot>,
    ends: Vec<usize>,
}

impl Pen {
    pub(crate) fn stroke(&mut self, dots: impl IntoIterator<Item = Dot>) {
        let before = self.dots.len();
        self.dots.extend(dots);
        if self.dots.len() < before + 2 {
            self.dots.truncate(before);
            return;
        }
        self.ends.push(self.dots.len());
    }

    /// Draws the strokes over `onto`. Where the paper's `tooth` is high a light stroke leaves it
    /// bare, the more so the larger `dry` is.
    pub(crate) fn ink(&self, onto: &mut Grid, tooth: &Grid, dry: f32) {
        const BAND: usize = 48;
        let (width, height) = (onto.width, onto.height);
        let mut from = 0;
        let strokes: Vec<(&[Dot], [f32; 4])> = self
            .ends
            .iter()
            .map(|end| {
                let dots = &self.dots[std::mem::replace(&mut from, *end)..*end];
                let mut sides = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
                for dot in dots {
                    let out = dot.wide / 2.0 + 1.5;
                    sides[0] = sides[0].min(dot.x - out);
                    sides[1] = sides[1].max(dot.x + out);
                    sides[2] = sides[2].min(dot.y - out);
                    sides[3] = sides[3].max(dot.y + out);
                }
                (dots, sides)
            })
            .collect();
        let mut bands: Vec<Vec<u32>> = vec![Vec::new(); height.div_ceil(BAND)];
        for (at, (_, sides)) in strokes.iter().enumerate() {
            if sides[3] < 0.0 || sides[2] >= height as f32 {
                continue;
            }
            let first = sides[2].max(0.0) as usize / BAND;
            let last = (sides[3] as usize).min(height - 1) / BAND;
            for band in &mut bands[first..=last] {
                band.push(at as u32);
            }
        }
        g1::parallel_for!(at, rows in &mut onto.at.chunks_mut(BAND * width).collect::<Vec<_>>() {
            let top = at * BAND;
            let bottom = top + rows.len() / width;
            // One stroke doesn't darken itself where it overlaps, so it is made here first.
            let mut one = vec![0.0f32; rows.len()];
            for stroke in &bands[at] {
                let (dots, sides) = &strokes[*stroke as usize];
                for pair in dots.windows(2) {
                    segment(&mut one, width, top, bottom, pair[0], pair[1]);
                }
                let across = sides[0].max(0.0) as usize..(sides[1].max(0.0) as usize + 1).min(width);
                let down = (sides[2].max(0.0) as usize).max(top)..(sides[3].max(0.0) as usize + 1).min(bottom);
                for y in down {
                    for x in across.clone() {
                        let i = (y - top) * width + x;
                        let ink = std::mem::take(&mut one[i]);
                        if ink > 0.0 {
                            let catches = (ink * 1.5 - tooth.at[y * width + x] * dry) / 0.35 + 0.25;
                            rows[i] = 1.0 - (1.0 - rows[i]) * (1.0 - ink * catches.clamp(0.0, 1.0));
                        }
                    }
                }
            }
        });
    }
}

fn segment(one: &mut [f32], width: usize, top: usize, bottom: usize, a: Dot, b: Dot) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let long = dx * dx + dy * dy + 1e-9;
    let out = a.wide.max(b.wide) / 2.0 + 1.0;
    let range = |low: f32, high: f32, from: usize, to: usize| {
        ((low - out).max(0.0) as usize).max(from)..((high + out).max(0.0) as usize + 1).min(to)
    };
    for y in range(a.y.min(b.y), a.y.max(b.y), top, bottom) {
        for x in range(a.x.min(b.x), a.x.max(b.x), 0, width) {
            let (px, py) = (x as f32 - a.x, y as f32 - a.y);
            let t = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
            let away = (px - t * dx).hypot(py - t * dy);
            let mix = |a: f32, b: f32| a * (1.0 - t) + b * t;
            let ink =
                (mix(a.wide, b.wide) / 2.0 + 0.5 - away).clamp(0.0, 1.0) * mix(a.press, b.press);
            let here = &mut one[(y - top) * width + x];
            *here = here.max(ink);
        }
    }
}

/// How a hand wanders along a stroke: smooth chance, with a new value every `every` dots.
pub(crate) fn wander(dice: &mut Rng, count: usize, every: f32) -> Vec<f32> {
    let knots = (count as f32 / every) as usize + 2;
    let knots: Vec<f32> = (0..knots).map(|_| bell(dice)).collect();
    (0..count)
        .map(|at| {
            let at = at as f32 / every;
            let (low, share) = (at as usize, at.fract());
            knots[low] * (1.0 - share) + knots[low + 1] * share
        })
        .collect()
}

/// Chance around 0 with a spread of 1.
pub(crate) fn bell(dice: &mut Rng) -> f32 {
    let (a, b) = (1.0 - dice.f32(), dice.f32());
    (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
}

pub(crate) fn between(dice: &mut Rng, low: f32, high: f32) -> f32 {
    low + (high - low) * dice.f32()
}
