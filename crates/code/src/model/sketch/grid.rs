//! A value for each pixel, and what the drawing styles do to all of them at once.

use std::ops::Range;

#[derive(Debug, Clone, Default)]
pub(crate) struct Grid<T = f32> {
    pub width: usize,
    pub height: usize,
    pub at: Vec<T>,
}

impl<T: Copy + Default + Send + Sync> Grid<T> {
    pub(crate) fn new(width: usize, height: usize) -> Grid<T> {
        Grid {
            width,
            height,
            at: vec![T::default(); width * height],
        }
    }

    pub(crate) fn from(width: usize, height: usize, make: impl Fn(usize) -> T + Sync) -> Grid<T> {
        let mut grid = Self::new(width, height);
        g1::parallel_for!(y, row in &mut grid.at.chunks_mut(width.max(1)).collect::<Vec<_>>() {
            for (x, value) in row.iter_mut().enumerate() {
                *value = make(y * width + x);
            }
        });
        grid
    }

    pub(crate) fn change(&mut self, change: impl Fn(usize, T) -> T + Sync) {
        let width = self.width.max(1);
        g1::parallel_for!(y, row in &mut self.at.chunks_mut(width).collect::<Vec<_>>() {
            for (x, value) in row.iter_mut().enumerate() {
                *value = change(y * width + x, *value);
            }
        });
    }
}

impl Grid {
    /// A Gaussian blur; the picture is mirrored beyond its edge.
    pub(crate) fn blurred(&self, sigma: f32) -> Grid {
        self.stretched(sigma, sigma)
    }

    /// A blur that reaches `across` and `down` by different amounts.
    pub(crate) fn stretched(&self, across: f32, down: f32) -> Grid {
        let (width, height) = (self.width, self.height);
        if width == 0 || height == 0 {
            return self.clone();
        }
        let (kernel, reach) = kernel(across);
        let mut flat = Grid::new(width, height);
        g1::parallel_for!(y, row in &mut flat.at.chunks_mut(width).collect::<Vec<_>>() {
            let from = &self.at[y * width..(y + 1) * width];
            let long: Vec<f32> = (0..width + 2 * reach)
                .map(|at| from[mirrored(at, reach, width)])
                .collect();
            for (x, value) in row.iter_mut().enumerate() {
                *value = long[x..].iter().zip(&kernel).map(|(a, b)| a * b).sum();
            }
        });
        let (kernel, reach) = self::kernel(down);
        let mut out = Grid::new(width, height);
        g1::parallel_for!(y, row in &mut out.at.chunks_mut(width).collect::<Vec<_>>() {
            for (at, share) in kernel.iter().enumerate() {
                let from = mirrored(y + at, reach, height);
                for (value, other) in row.iter_mut().zip(&flat.at[from * width..]) {
                    *value += other * share;
                }
            }
        });
        out
    }

    /// The value between the pixels around a point.
    pub(crate) fn near(&self, x: f32, y: f32) -> f32 {
        let x = (x.max(0.0) + 0.5) as usize;
        let y = (y.max(0.0) + 0.5) as usize;
        self.at[y.min(self.height - 1) * self.width + x.min(self.width - 1)]
    }
}

/// Where place `at - before` is among `count` that are mirrored at both ends.
fn mirrored(at: usize, before: usize, count: usize) -> usize {
    let at = at.abs_diff(before) - usize::from(at < before);
    let at = at % (2 * count);
    at.min(2 * count - 1 - at)
}

fn kernel(sigma: f32) -> (Vec<f32>, usize) {
    let reach = (sigma * 3.5).ceil() as usize;
    let share = |at: usize| {
        let away = at as f32 - reach as f32;
        (-away * away / (2.0 * sigma * sigma).max(1e-9)).exp()
    };
    let all: Vec<f32> = (0..=2 * reach).map(share).collect();
    let sum: f32 = all.iter().sum();
    (all.iter().map(|v| v / sum).collect(), reach)
}

impl Grid<bool> {
    /// Grows what is true by `steps` pixels up, down and sideways.
    pub(crate) fn grown(&self, steps: usize) -> Grid<bool> {
        let (width, height) = (self.width, self.height);
        let mut now = self.clone();
        for _ in 0..steps {
            let was = &now;
            now = Grid::from(width, height, |i| {
                let (x, y) = (i % width, i / width);
                was.at[i]
                    || x > 0 && was.at[i - 1]
                    || x + 1 < width && was.at[i + 1]
                    || y > 0 && was.at[i - width]
                    || y + 1 < height && was.at[i + width]
            });
        }
        now
    }

    pub(crate) fn soft(&self) -> Grid {
        Grid::from(self.width, self.height, |i| f32::from(u8::from(self.at[i])))
    }

    /// The box around what is true.
    pub(crate) fn bounds(&self) -> Option<(Range<usize>, Range<usize>)> {
        let mut found: Option<(Range<usize>, Range<usize>)> = None;
        for (y, row) in self.at.chunks(self.width.max(1)).enumerate() {
            let Some(first) = row.iter().position(|v| *v) else {
                continue;
            };
            let last = row.iter().rposition(|v| *v).unwrap_or(first) + 1;
            found = Some(match found {
                Some((x, ys)) => (x.start.min(first)..x.end.max(last), ys.start..y + 1),
                None => (first..last, y..y + 1),
            });
        }
        found
    }
}

/// Chance that depends on a place and the seed alone, whatever thread asks.
pub(crate) fn chance(seed: u64, at: usize) -> u64 {
    let mut v = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((at as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
    v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    v ^ (v >> 31)
}

/// Noise around 0 with a spread of 1, blurred `across` and `down`.
pub(crate) fn noise(width: usize, height: usize, seed: u64, across: f32, down: f32) -> Grid {
    let raw = Grid::from(width, height, |i| {
        let bits = chance(seed, i);
        let sum: u32 = (0..4).map(|n| (bits >> (16 * n)) as u32 & 0xFFFF).sum();
        sum as f32 / 65535.0 - 2.0
    });
    let mut soft = raw.stretched(across, down);
    let square: f64 = soft.at.iter().map(|v| f64::from(v * v)).sum();
    let spread = (square / soft.at.len().max(1) as f64).sqrt().max(1e-9) as f32;
    soft.change(|_, v| v / spread);
    soft
}
