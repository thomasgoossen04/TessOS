//! Hatching: rows of strokes that follow a surface, closer together where it is darker.

use g1::Rng;

use super::grid::{Grid, chance};
use super::pen::{Dot, Pen, between, wander};
use super::{Shape, cross, dot};

/// One pass of hatching. Lengths are in pixels of a picture of the usual size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layer {
    /// Strokes go around this direction: along, across and up the model.
    pub around: [f32; 3],
    /// How far apart strokes are in the darkest and the lightest place.
    pub apart: (f32, f32),
    /// Lighter places get none.
    pub from: f32,
    pub wide: f32,
    pub press: f32,
    pub long: f32,
}

/// Where each stroke goes on, or 0.5, -0.87 where the surface doesn't say.
fn field(shape: &Shape, around: [f32; 3]) -> Grid<[f32; 2]> {
    let [along, across] = shape.axes;
    let axis = [0, 1, 2].map(|i| {
        along[i] * around[0] + across[i] * around[1] + if i == 2 { around[2] } else { 0.0 }
    });
    Grid::from(shape.width, shape.height, |i| {
        let flow = cross(shape.normal[i], axis);
        let (u, v) = (dot(flow, shape.right), -dot(flow, shape.up));
        let long = u.hypot(v);
        let (u, v) = if long < 0.12 {
            (0.5, -0.87)
        } else {
            (u / long, v / long)
        };
        if u + 0.3 * v < 0.0 { [-u, -v] } else { [u, v] }
    })
}

/// Hatches where `tone` is darker than the layer starts at. Strokes end at `stops` and where
/// another part begins.
pub(crate) fn hatch(
    shape: &Shape,
    tone: &Grid,
    stops: &Grid<bool>,
    layer: &Layer,
    dice: &mut Rng,
) -> Pen {
    let (width, height) = (shape.width, shape.height);
    let scale = shape.scale;
    let flow = field(shape, layer.around);
    let step = (2.5 * scale).max(1.2);
    let apart = |tone: f32| {
        let dark = ((tone - layer.from) / (1.0 - layer.from)).clamp(0.0, 1.0);
        ((layer.apart.1 + (layer.apart.0 - layer.apart.1) * dark) * scale).max(1.3)
    };
    let mut seeds: Vec<u32> = (0..tone.at.len() as u32)
        .filter(|i| tone.at[*i as usize] > layer.from && !stops.at[*i as usize])
        .collect();
    // Chance goes with the place, so that a hair of difference in the light changes the strokes there
    // and no others.
    let seed = dice.u64();
    seeds.sort_unstable_by_key(|i| chance(seed, *i as usize));

    let mut taken: Grid<u32> = Grid::new(width, height);
    let mut pen = Pen::default();
    for (number, start) in seeds.iter().enumerate() {
        let number = number as u32 + 1;
        let start = *start as usize;
        let dice = &mut Rng::new(chance(seed, start));
        let (start_x, start_y) = ((start % width) as i32, (start / width) as i32);
        let (rate, turn) = (dice.f32(), (dice.f32() - 0.5) * 0.16);
        let clear = apart(tone.at[start]) as i32;
        let is_taken = (-clear..=clear).any(|a| {
            (-clear..=clear).any(|b| {
                let (x, y) = (start_x + b, start_y + a);
                a * a + b * b <= clear * clear
                    && x >= 0
                    && y >= 0
                    && x < width as i32
                    && y < height as i32
                    && taken.at[y as usize * width + x as usize] != 0
            })
        });
        if is_taken {
            continue;
        }
        let steps = (layer.long * scale * (0.45 + rate) / 2.0 / step) as usize;
        let mut sides = [-1.0f32, 1.0].map(|side| {
            let mut path = Vec::new();
            let [u, v] = flow.at[start].map(|v| v * side);
            let (mut go_x, mut go_y) = (u, v);
            let (mut x, mut y) = (start_x as f32 + u * step, start_y as f32 + v * step);
            for _ in 0..steps {
                if x < 0.5 || y < 0.5 || x > width as f32 - 2.0 || y > height as f32 - 2.0 {
                    break;
                }
                let i = (y + 0.5) as usize * width + (x + 0.5) as usize;
                if shape.ids[i] != shape.ids[start] || tone.at[i] < layer.from * 0.9 || stops.at[i]
                {
                    break;
                }
                let [mut u, mut v] = flow.at[i];
                if u * go_x + v * go_y < 0.0 {
                    (u, v) = (-u, -v);
                }
                (go_x, go_y) = (
                    0.6 * go_x + 0.4 * u - turn * v * 0.3,
                    0.6 * go_y + 0.4 * v + turn * u * 0.3,
                );
                let long = go_x.hypot(go_y) + 1e-9;
                (go_x, go_y) = (go_x / long, go_y / long);
                let reach = ((apart(tone.at[i]) * 0.62) as i32).max(1);
                let meets = (-reach..=reach).any(|k| {
                    let k = k as f32;
                    let (x, y) = (x - go_y * k + 0.5, y + go_x * k + 0.5);
                    x >= 0.0 && y >= 0.0 && (x as usize) < width && (y as usize) < height && {
                        let other = taken.at[y as usize * width + x as usize];
                        other != 0 && other != number
                    }
                });
                if meets {
                    break;
                }
                path.push((x, y));
                (x, y) = (x + go_x * step, y + go_y * step);
            }
            path
        });
        let mut path = std::mem::take(&mut sides[0]);
        path.reverse();
        path.push((start_x as f32, start_y as f32));
        path.append(&mut sides[1]);
        if path.len() < 4 {
            continue;
        }
        for (x, y) in &path {
            taken.at[(y + 0.5) as usize * width + (x + 0.5) as usize] = number;
        }
        let strength = between(dice, 0.75, 1.1);
        let count = path.len();
        let (off_x, off_y) = (wander(dice, count, 14.0), wander(dice, count, 14.0));
        pen.stroke(path.iter().enumerate().map(|(at, (x, y))| {
            let share = at as f32 / (count - 1) as f32;
            let press = (share * 6.0 + 0.25)
                .min((1.0 - share) * 3.0 + 0.1)
                .clamp(0.0, 1.0)
                * strength;
            let dark = tone.near(*x, *y);
            Dot {
                x: x + off_x[at] * 0.5 * scale,
                y: y + off_y[at] * 0.5 * scale,
                wide: (layer.wide * scale).max(0.8) * (0.6 + 0.6 * dark) * (0.5 + 0.5 * press),
                press: (layer.press * press * (0.55 + 0.6 * dark)).clamp(0.0, 1.0),
            }
        }));
    }
    pen
}
