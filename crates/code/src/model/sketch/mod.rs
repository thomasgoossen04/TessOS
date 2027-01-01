//! Draws a rendered model by hand: what Blender says about the light and the shape of each pixel
//! becomes lines, hatching, washes and chalk on paper. The same shape, style and seed give the same
//! picture on every computer.

mod grid;
mod hatch;
pub(crate) mod lines;
mod pen;

use g1::Rng;
use g1::ui::Image;

use grid::{Grid, chance, noise};
use hatch::{Layer, hatch};
use lines::{Lines, find};
use pen::{Dot, Pen, bell, between, wander};

/// The bits of an id that say what a part is for. Above them is its number.
pub(crate) const LETTERING: u32 = 1;
pub(crate) const GLOWS: u32 = 2;
/// The lengths of strokes are for a picture with this many pixels.
const USUAL: f32 = 2600.0 * 1840.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Render,
    Ink,
    Pencil,
    Wash,
    Silhouette,
}

impl Style {
    pub(crate) const ALL: [(&str, Style); 5] = [
        ("render", Style::Render),
        ("ink", Style::Ink),
        ("pencil", Style::Pencil),
        ("wash", Style::Wash),
        ("silhouette", Style::Silhouette),
    ];

    /// Whether it takes more than the light.
    pub(crate) fn needs_shape(self) -> bool {
        self != Style::Render
    }
}

/// What Blender says about a picture, pixel by pixel from the top left.
#[derive(Debug, Clone, Default)]
pub(crate) struct Shape {
    pub width: usize,
    pub height: usize,
    /// The rendered picture, clear where nothing is.
    pub light: Vec<[u8; 4]>,
    /// Where the surface faces, in the world.
    pub normal: Vec<[f32; 3]>,
    /// The distance from the camera, along where it looks.
    pub depth: Vec<f32>,
    /// A number for each piece, or 0 where nothing is.
    pub ids: Vec<u32>,
    /// The camera's directions in the world.
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// The distance to something that fills the width, in times that width.
    pub focal: f32,
    /// What a pixel measures in a picture without perspective, or 0.
    pub finest: f32,
    /// Along and across the model, in the world.
    pub axes: [[f32; 3]; 2],
    /// Lines to construct the drawing on.
    pub guides: Vec<Vec<[f32; 2]>>,
    /// How large the picture is beside the usual one.
    pub scale: f32,
}

impl Shape {
    pub(crate) fn scale_for(width: usize, height: usize) -> f32 {
        ((width * height) as f32 / USUAL).sqrt()
    }

    /// A length of the usual picture in this one.
    fn pixels(&self, length: f32) -> f32 {
        length * self.scale
    }
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Paper and what is drawn with.
struct Kit {
    paper: [f32; 3],
    /// How uneven the paper is.
    grain: f32,
    ink: [f32; 3],
    layers: [Layer; 3],
    /// How much of the tone is rubbed in below the hatching.
    smudge: f32,
    /// How strong the lines are, and how much paper shows through them.
    lines: f32,
    dry: f32,
    chalk: bool,
}

const fn layer(around: [f32; 3], apart: (f32, f32), from: f32, pen: (f32, f32, f32)) -> Layer {
    Layer {
        around,
        apart,
        from,
        wide: pen.0,
        press: pen.1,
        long: pen.2,
    }
}

const INK: Kit = Kit {
    paper: [0.80, 0.745, 0.655],
    grain: 1.0,
    ink: [0.105, 0.10, 0.115],
    layers: [
        layer([1.0, 0.0, 0.12], (3.0, 11.0), 0.24, (1.9, 0.72, 130.0)),
        layer([0.45, 1.0, 0.0], (3.4, 12.0), 0.55, (1.8, 0.66, 90.0)),
        layer([0.8, -0.7, 0.3], (3.0, 9.0), 0.78, (1.9, 0.75, 70.0)),
    ],
    smudge: 0.80,
    lines: 1.0,
    dry: 0.5,
    chalk: true,
};

const PENCIL: Kit = Kit {
    paper: [0.945, 0.935, 0.905],
    grain: 0.7,
    ink: [0.19, 0.19, 0.205],
    layers: [
        layer([1.0, 0.0, 0.12], (3.6, 11.0), 0.16, (2.3, 0.62, 150.0)),
        layer([0.45, 1.0, 0.0], (4.2, 13.0), 0.46, (2.3, 0.58, 110.0)),
        layer([0.8, -0.7, 0.3], (3.6, 10.0), 0.72, (2.5, 0.66, 80.0)),
    ],
    smudge: 0.34,
    lines: 0.9,
    dry: 0.72,
    chalk: false,
};

/// Draws `shape`, which is a picture of its own size.
pub(crate) fn draw(shape: &Shape, style: Style, seed: u64) -> Image {
    let colors = match style {
        Style::Render => render(shape),
        Style::Ink => drawn(shape, &INK, seed),
        Style::Pencil => drawn(shape, &PENCIL, seed),
        Style::Wash => wash(shape, seed),
        Style::Silhouette => silhouette(shape, seed),
    };
    image(&colors)
}

fn image(colors: &Grid<[f32; 3]>) -> Image {
    let mut pixels = vec![255; colors.at.len() * 4];
    g1::parallel_for!(i, pixel in &mut *pixels.as_chunks_mut::<4>().0 {
        for (to, from) in pixel.iter_mut().zip(colors.at[i]) {
            *to = (from.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    });
    Image::from_rgba(colors.width as u32, colors.height as u32, pixels)
}

fn mix(a: [f32; 3], b: [f32; 3], share: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * share)
}

fn rgb(pixel: [u8; 4]) -> [f32; 3] {
    [0, 1, 2].map(|i| f32::from(pixel[i]) / 255.0)
}

/// The render before a light wall.
fn render(shape: &Shape) -> Grid<[f32; 3]> {
    let height = shape.height as f32;
    Grid::from(shape.width, shape.height, |i| {
        let down = (i / shape.width) as f32 / height;
        let wall = mix([0.93, 0.93, 0.925], [0.80, 0.80, 0.80], down);
        let pixel = shape.light[i];
        mix(wall, rgb(pixel), f32::from(pixel[3]) / 255.0)
    })
}

/// What the styles have in common about the light.
struct Light {
    there: Grid<bool>,
    lettering: Grid<bool>,
    /// The render's brightness from 0 to 1, spread over what the picture has.
    bright: Grid,
    /// How dark to draw each place, more so beside lighter ones.
    tone: Grid,
    /// How dark the shadow on the ground is, where nothing stands.
    shadow: Grid,
}

impl Light {
    fn new(shape: &Shape) -> Light {
        let (width, height) = (shape.width, shape.height);
        let grid = |make: &(dyn Fn(usize) -> f32 + Sync)| Grid::from(width, height, make);
        let there = Grid::from(width, height, |i| shape.ids[i] != 0);
        let lettering = Grid::from(width, height, |i| shape.ids[i] & LETTERING != 0);
        let raw = grid(&|i| dot(rgb(shape.light[i]), [0.3, 0.59, 0.11]));
        // A model that is white or black all over is still drawn with light and dark.
        let mut counts = [0usize; 256];
        for (value, there) in raw.at.iter().zip(&there.at) {
            counts[(value * 255.0) as usize & 255] += usize::from(*there);
        }
        let total: usize = counts.iter().sum();
        let at = |share: f32| {
            let mut left = (total as f32 * share) as usize;
            let place = counts.iter().position(|count| {
                let found = left < *count;
                left = left.saturating_sub(*count);
                found
            });
            place.unwrap_or(0) as f32 / 255.0
        };
        let low = 0.05 * 0.5 + at(0.03) * 0.5;
        let high = (0.71 * 0.5 + at(0.985) * 0.5).max(low + 0.3);
        let bright = grid(&|i| {
            if there.at[i] {
                ((raw.at[i] - low) / (high - low)).clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        let plain = grid(&|i| {
            if there.at[i] {
                1.0 - bright.at[i].powf(0.95)
            } else {
                0.0
            }
        });
        let wide = shape.pixels(18.0);
        let (near, weight) = (plain.blurred(wide), there.soft().blurred(wide));
        let tone = grid(&|i| {
            if !there.at[i] {
                return 0.0;
            }
            let around = near.at[i] / weight.at[i].max(0.05);
            (plain.at[i] + 0.5 * (plain.at[i] - around)).clamp(0.0, 1.0)
        });
        let shadow = grid(&|i| {
            let pixel = shape.light[i];
            if there.at[i] || there.at[i.saturating_sub(1)] || pixel[3] < 10 {
                0.0
            } else {
                f32::from(pixel[3]) / 255.0 * 0.85
            }
        });
        Light {
            there,
            lettering,
            bright,
            tone,
            shadow,
        }
    }

    /// Whether the lettering at each place is lighter than what it is on.
    fn is_light(&self, shape: &Shape) -> Grid<bool> {
        let wide = shape.pixels(25.0);
        let part = |of: &(dyn Fn(usize) -> f32 + Sync)| {
            Grid::from(shape.width, shape.height, of).blurred(wide)
        };
        let on = |i: usize, letters: bool| self.there.at[i] && self.lettering.at[i] == letters;
        let sum = |letters| {
            part(&|i| {
                if on(i, letters) {
                    self.bright.at[i]
                } else {
                    0.0
                }
            })
        };
        let count = |letters| part(&|i| if on(i, letters) { 1.0 } else { 0.0 });
        let (of, by) = ((sum(true), count(true)), (sum(false), count(false)));
        Grid::from(shape.width, shape.height, |i| {
            of.0.at[i] / of.1.at[i].max(1e-4) >= by.0.at[i] / by.1.at[i].max(1e-4)
        })
    }
}

/// The lines alone.
pub(crate) fn lines_of(shape: &Shape) -> Lines {
    find(shape, &Grid::new(shape.width, shape.height))
}

/// An empty sheet of paper.
pub(crate) fn sheet(width: usize, height: usize, color: [f32; 3], seed: u64) -> Image {
    let shape = Shape {
        width,
        height,
        scale: Shape::scale_for(width, height),
        ..Shape::default()
    };
    image(&paper(&shape, color, 1.0, &tooth(&shape, seed), seed))
}

/// How the paper catches what is drawn on it, around 0.5.
fn tooth(shape: &Shape, seed: u64) -> Grid {
    let fine = |size: f32| (size * shape.scale).max(size * 0.6);
    let (width, height) = (shape.width, shape.height);
    let small = noise(width, height, seed ^ 0x51, fine(0.8), fine(0.8));
    let large = noise(width, height, seed ^ 0x52, fine(2.2), fine(2.2));
    Grid::from(width, height, |i| {
        1.0 / (1.0 + (-1.5 * (small.at[i] * 0.65 + large.at[i] * 0.5)).exp())
    })
}

/// Paper with fibres and clouds, a little darker at its corners.
fn paper(shape: &Shape, color: [f32; 3], grain: f32, tooth: &Grid, seed: u64) -> Grid<[f32; 3]> {
    let (width, height) = (shape.width, shape.height);
    let size = |length: f32| (length * shape.scale).max(0.7);
    let weft = noise(width, height, seed ^ 0x61, size(7.0), size(1.0));
    let warp = noise(width, height, seed ^ 0x62, size(1.0), size(6.0));
    let clouds = noise(
        width.div_ceil(8),
        height.div_ceil(8),
        seed ^ 0x63,
        size(14.0),
        size(14.0),
    );
    Grid::from(width, height, |i| {
        let (x, y) = (i % width, i / width);
        let cloud = {
            let at = |v: usize, most: usize| {
                let v = (v as f32 / 8.0 - 0.5).clamp(0.0, (most - 1) as f32);
                (v as usize, (v as usize + 1).min(most - 1), v.fract())
            };
            let (x0, x1, a) = at(x, clouds.width);
            let (y0, y1, b) = at(y, clouds.height);
            let get = |x: usize, y: usize| clouds.at[y * clouds.width + x];
            let row = |y: usize| get(x0, y) * (1.0 - a) + get(x1, y) * a;
            row(y0) * (1.0 - b) + row(y1) * b
        };
        let out = |v: usize, most: usize| (v as f32 / most as f32 - 0.5).powi(2);
        let fibres = 0.007 * (weft.at[i] + warp.at[i]);
        let uneven = fibres + 0.018 * cloud + 0.04 * (tooth.at[i] - 0.5);
        let corner = 0.16 * (out(x, width) + out(y, height));
        color.map(|v| v * (1.0 + grain * (uneven - corner)))
    })
}

fn over(below: f32, above: f32) -> f32 {
    1.0 - (1.0 - below) * (1.0 - above)
}

/// The faint lines that the drawing was constructed on, weaker where it covers them.
fn construction(shape: &Shape, light: &Light, tooth: &Grid, dice: &mut Rng) -> Grid {
    let mut onto = Grid::new(shape.width, shape.height);
    let covered = light.there.at.iter().filter(|v| **v).count();
    // A picture of a whole place has no paper around it to draw them on.
    if covered * 10 > light.there.at.len() * 7 {
        return onto;
    }
    let mut pen = Pen::default();
    for guide in &shape.guides {
        let long: f32 = guide
            .windows(2)
            .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
            .sum();
        let count = ((long / shape.pixels(6.0)) as usize).clamp(4, 2000);
        let (off_x, off_y) = (wander(dice, count, 40.0), wander(dice, count, 40.0));
        let press = wander(dice, count, 15.0);
        pen.stroke((0..count).map(|at| {
            let share = at as f32 / (count - 1) as f32;
            let place = share * (guide.len() - 1) as f32;
            let low = (place as usize).min(guide.len() - 2);
            let part = place - low as f32;
            let on = |axis: usize| guide[low][axis] * (1.0 - part) + guide[low + 1][axis] * part;
            let turn = 0.12 + (std::f32::consts::PI - 0.24) * share;
            Dot {
                x: on(0) + off_x[at] * shape.pixels(1.2),
                y: on(1) + off_y[at] * shape.pixels(1.2),
                wide: shape.pixels(1.5).max(0.8),
                press: 0.28 * (turn.sin() * 2.2).clamp(0.0, 1.0) * (0.8 + 0.25 * press[at]),
            }
        }));
    }
    pen.ink(&mut onto, tooth, 0.5);
    onto.change(|i, v| if light.there.at[i] { v * 0.25 } else { v });
    onto
}

/// Outlines and edges, searched for with more than one stroke where they matter.
fn contours(shape: &Shape, lines: &Lines, tone: &Grid, strong: f32, dice: &mut Rng) -> Pen {
    let scale = shape.scale;
    let mut pen = Pen::default();
    let seed = dice.u64();
    for path in &lines.paths {
        let (first_x, first_y) = path.at[0];
        let place = first_y as usize * shape.width + first_x as usize;
        let dice = &mut Rng::new(chance(seed, place));
        let count = path.at.len();
        if (count as f32) < 7.0 * scale.max(0.5) {
            continue;
        }
        let soft = shape.pixels(2.2).max(0.9).min(count as f32 / 8.0);
        let (x, y) = smooth(&path.at, soft);
        let wide = match (path.level - 0.1).round() as i32 {
            ..=1 => 1.8,
            2 => 2.8,
            _ => 4.8,
        } * strong;
        let passes = if path.level < 2.0 { 1 } else { 2 };
        for pass in 0..passes {
            let off = (0.35 + 0.9 * pass as f32) * scale;
            let less = 1.0 - 0.45 * pass as f32;
            let every = 45.0 * scale.max(0.3);
            let press = wander(dice, count, every * 0.8);
            let (off_x, off_y) = (wander(dice, count, every), wander(dice, count, every));
            pen.stroke((0..count).map(|at| {
                let press = (0.85 + 0.22 * press[at]).clamp(0.35, 1.2);
                let end = at.min(count - 1 - at) as f32 / (8.0 * scale.max(0.4)) + 0.4;
                let end = end.clamp(0.0, 1.0);
                let dark = 0.8 + 0.35 * tone.near(x[at], y[at]);
                let most = if path.level >= 2.0 { 0.92 } else { 0.75 };
                Dot {
                    x: x[at] + off_x[at] * off,
                    y: y[at] + off_y[at] * off,
                    wide: (wide * less * press * dark * end * scale)
                        .clamp(0.7_f32.min(wide * scale), 5.0 * strong),
                    press: (most * strong.min(1.0) * press * end).clamp(0.0, 1.0),
                }
            }));
        }
        // The hand runs on where a long outline ends.
        if path.level > 2.8 && count as f32 > 110.0 * scale {
            let back = ((14.0 * scale) as usize).clamp(2, count - 1);
            for (end, before) in [(0, back), (count - 1, count - 1 - back)] {
                let (dx, dy) = (x[end] - x[before], y[end] - y[before]);
                let far = between(dice, 12.0, 55.0) * scale / dx.hypot(dy).max(1e-3);
                pen.stroke((0..10).map(|at| {
                    let share = at as f32 / 9.0;
                    Dot {
                        x: x[end] + dx * far * share,
                        y: y[end] + dy * far * share,
                        wide: (1.3 * scale).max(0.8),
                        press: (0.5 * (1.0 - share) + 0.05) * strong.min(1.0),
                    }
                }));
            }
        }
    }
    pen
}

/// A path without the steps of its pixels.
fn smooth(path: &[(u32, u32)], sigma: f32) -> (Vec<f32>, Vec<f32>) {
    let line = |get: &(dyn Fn(&(u32, u32)) -> u32 + Sync)| Grid {
        width: path.len(),
        height: 1,
        at: path.iter().map(|at| get(at) as f32).collect(),
    };
    let sigma = sigma.max(0.3);
    (
        line(&|at| at.0).stretched(sigma, 0.01).at,
        line(&|at| at.1).stretched(sigma, 0.01).at,
    )
}

/// A loose scribble behind the model, which brings its light edges forward.
fn scribble(shape: &Shape, light: &Light, tooth: &Grid, dice: &mut Rng) -> Grid {
    let (width, height) = (shape.width as f32, shape.height as f32);
    let mut onto = Grid::new(shape.width, shape.height);
    let Some((across, down)) = light.there.bounds() else {
        return onto;
    };
    let middle_x = (across.start + across.end) as f32 / 2.0 - across.len() as f32 * 0.03;
    let middle_y = (down.start + down.end) as f32 / 2.0 - down.len() as f32 * 0.08;
    let (wide, high) = (across.len() as f32 * 0.31, down.len() as f32 * 0.40);
    let shade = |x: f32, y: f32| {
        let out = ((x - middle_x) / wide).powi(2) + ((y - middle_y) / high).powi(2);
        (-out.powf(1.5)).exp()
    };
    let mut pen = Pen::default();
    for _ in 0..1500 {
        let (x, y) = (
            middle_x + bell(dice) * wide * 0.67,
            middle_y + bell(dice) * high * 0.67,
        );
        let long = between(dice, 70.0, 240.0) * shape.scale;
        let (down, along) = (-0.95 + 0.07 * bell(dice)).sin_cos();
        let off = wander(dice, 40, 12.0);
        pen.stroke((0..40).map(|at| {
            let share = at as f32 / 39.0 - 0.5;
            let x = x + along * long * share + 6.0 * shape.scale * share * share;
            let y = y + down * long * share + off[at] * shape.scale;
            let inside = x >= 0.0 && y >= 0.0 && x < width && y < height;
            let free = inside && !light.there.at[y as usize * shape.width + x as usize];
            let fade = ((0.5 - share.abs()) * 7.0).clamp(0.0, 1.0);
            Dot {
                x,
                y,
                wide: (2.1 * shape.scale).max(0.8),
                press: if free { 0.62 * shade(x, y) * fade } else { 0.0 },
            }
        }));
    }
    pen.ink(&mut onto, tooth, 0.5);
    onto.change(|i, v| if light.there.at[i] { 0.0 } else { v * 0.8 });
    onto
}

/// Chalk or ink in the shape of the letters, so that they can be read.
fn letter(shape: &Shape, light: &Light, tooth: &Grid, dark: &mut Grid, chalk: &mut Grid) {
    if !light.lettering.at.iter().any(|v| *v) {
        return;
    }
    let is_light = light.is_light(shape);
    let around = light
        .lettering
        .grown(shape.pixels(2.0).ceil() as usize)
        .soft();
    let letters = light
        .lettering
        .soft()
        .blurred(shape.pixels(0.7).clamp(0.3, 1.0));
    dark.change(|i, v| {
        if is_light.at[i] {
            // Ink around light letters holds them where the light is strong.
            let hold = if around.at[i] > 0.0 { v.max(0.45) } else { v };
            hold * (1.0 - letters.at[i])
        } else {
            over(v * (1.0 - around.at[i] * 0.8), letters.at[i] * 0.92)
        }
    });
    chalk.change(|i, v| {
        let free = v * (1.0 - around.at[i]);
        if is_light.at[i] {
            free.max(letters.at[i] * (0.97 - 0.22 * tooth.at[i]))
        } else {
            free
        }
    });
}

/// Hatching, lines and, on toned paper, chalk.
fn drawn(shape: &Shape, kit: &Kit, seed: u64) -> Grid<[f32; 3]> {
    let light = Light::new(shape);
    let mut dice = Rng::new(seed);
    let tooth = tooth(shape, seed);
    let lines = find(shape, &light.lettering);
    let letters = light.lettering.grown(shape.pixels(3.0).ceil() as usize);
    let stops = Grid::from(shape.width, shape.height, |i| {
        lines.level.at[i] >= 1.0 || letters.at[i]
    });

    let mut dark = construction(shape, &light, &tooth, &mut dice);
    let rubbed = light.tone.blurred(shape.pixels(1.6).max(0.6));
    dark.change(|i, v| {
        let soft = rubbed.at[i].powf(1.15) * kit.smudge * (1.0 - 0.35 * tooth.at[i]);
        if light.there.at[i] {
            over(v, soft.clamp(0.0, 1.0))
        } else {
            over(v, light.shadow.at[i] * kit.smudge * 0.5)
        }
    });
    let mut even = light.tone.blurred(shape.pixels(2.5).max(0.8));
    even.change(|i, v| if light.there.at[i] { v } else { 0.0 });
    for layer in &kit.layers {
        hatch(shape, &even, &stops, layer, &mut dice).ink(&mut dark, &tooth, kit.dry);
    }
    if light.shadow.at.iter().any(|v| *v > 0.0) {
        ground(shape, &light, kit, &mut dice).ink(&mut dark, &tooth, kit.dry);
    }
    contours(shape, &lines, &light.tone, kit.lines, &mut dice).ink(
        &mut dark,
        &tooth,
        kit.dry + 0.1,
    );
    let behind = scribble(shape, &light, &tooth, &mut dice);
    let weak = if kit.chalk { 1.0 } else { 0.6 };
    dark.change(|i, v| over(v, behind.at[i] * weak));

    let mut chalk = Grid::new(shape.width, shape.height);
    if kit.chalk {
        highlights(shape, &light, &lines, &stops, &tooth, &mut dice, &mut chalk);
    }
    letter(shape, &light, &tooth, &mut dark, &mut chalk);
    let sheet = paper(shape, kit.paper, kit.grain, &tooth, seed);
    Grid::from(shape.width, shape.height, |i| {
        let mut color = mix(sheet.at[i], kit.ink, dark.at[i]);
        if shape.ids[i] & GLOWS != 0 {
            color = mix(
                color,
                glow(shape.light[i]),
                0.72 * (1.0 - 0.4 * tooth.at[i]),
            );
        }
        mix(
            color,
            [0.975, 0.965, 0.935],
            chalk.at[i].clamp(0.0, 1.0) * 0.93,
        )
    })
}

/// The color of a light, as a stick of chalk has it.
fn glow(pixel: [u8; 4]) -> [f32; 3] {
    let color = rgb(pixel);
    let most = color.into_iter().fold(0.05, f32::max);
    let middle = dot(color, [1.0 / 3.0; 3]);
    color.map(|v| ((v + (v - middle) * 1.2) / most * 0.82).clamp(0.1, 1.0))
}

/// Level strokes in the shadow on the ground.
fn ground(shape: &Shape, light: &Light, kit: &Kit, dice: &mut Rng) -> Pen {
    let level = Shape {
        normal: vec![[0.0, 0.0, 1.0]; shape.ids.len()],
        ids: light
            .shadow
            .at
            .iter()
            .map(|v| u32::from(*v > 0.0))
            .collect(),
        axes: [shape.up, shape.right],
        ..shape.clone()
    };
    let free = Grid::new(shape.width, shape.height);
    let layer = Layer {
        around: [1.0, 0.0, 0.0],
        apart: (kit.layers[0].apart.0, 14.0),
        from: 0.10,
        long: 170.0,
        ..kit.layers[0]
    };
    let soft = light.shadow.blurred(shape.pixels(3.0).max(0.8));
    hatch(&level, &soft, &free, &layer, dice)
}

/// White chalk where the light falls, and along the upper edges it meets.
fn highlights(
    shape: &Shape,
    light: &Light,
    lines: &Lines,
    stops: &Grid<bool>,
    tooth: &Grid,
    dice: &mut Rng,
    chalk: &mut Grid,
) {
    let soft = light.bright.blurred(shape.pixels(1.2).max(0.5));
    let lit = Grid::from(shape.width, shape.height, |i| {
        if light.there.at[i] {
            ((soft.at[i] - 0.64) / 0.5).clamp(0.0, 1.0)
        } else {
            0.0
        }
    });
    let layer = layer([0.1, 1.0, 0.1], (2.6, 8.0), 0.10, (2.2, 0.85, 80.0));
    hatch(shape, &lit, stops, &layer, dice).ink(chalk, tooth, 0.5);
    chalk.change(|i, v| {
        let full = ((light.bright.at[i] - 0.83) / 0.3).clamp(0.0, 1.0);
        v.max(full * 0.85 * (1.0 - 0.4 * tooth.at[i]))
    });
    let mut pen = Pen::default();
    let seed = dice.u64();
    for path in &lines.paths {
        let (first_x, first_y) = path.at[0];
        let place = first_y as usize * shape.width + first_x as usize;
        let dice = &mut Rng::new(chance(seed, place));
        let count = path.at.len();
        if (count as f32) < 40.0 * shape.scale {
            continue;
        }
        let (x, y) = smooth(&path.at, shape.pixels(2.0));
        let press = wander(dice, count, 30.0 * shape.scale.max(0.3));
        pen.stroke((0..count).map(|at| {
            let below = y[at] + shape.pixels(4.0).max(1.5);
            let there = light.there.near_is(x[at], below);
            let lit = ((light.bright.near(x[at], below) - 0.38) * 2.6).clamp(0.0, 1.0);
            let press = (0.5 + 0.7 * press[at]).clamp(0.0, 1.0);
            Dot {
                x: x[at],
                y: y[at] + shape.pixels(2.6).max(1.0),
                wide: shape.pixels(1.5).max(0.8),
                press: if there { 0.75 * lit * press } else { 0.0 },
            }
        }));
    }
    pen.ink(chalk, tooth, 0.5);
}

impl Grid<bool> {
    fn near_is(&self, x: f32, y: f32) -> bool {
        let (x, y) = ((x.max(0.0) + 0.5) as usize, (y.max(0.0) + 0.5) as usize);
        self.at[y.min(self.height - 1) * self.width + x.min(self.width - 1)]
    }
}

/// Thin ink lines, and ink in water laid over each other in flat washes that dry darker at their
/// edges.
fn wash(shape: &Shape, seed: u64) -> Grid<[f32; 3]> {
    let (width, height) = (shape.width, shape.height);
    let light = Light::new(shape);
    let mut dice = Rng::new(seed);
    let tooth = tooth(shape, seed);
    let lines = find(shape, &light.lettering);
    let size = |length: f32| (length * shape.scale).max(0.8);
    let uneven = noise(width, height, seed ^ 0x71, size(26.0), size(26.0));
    let weight = light.there.soft().blurred(size(3.0));
    let soft = light.tone.blurred(size(3.0));
    let tone = Grid::from(width, height, |i| {
        if light.there.at[i] {
            soft.at[i] / weight.at[i].max(0.2) * 0.6 + light.tone.at[i] * 0.4
        } else {
            0.0
        }
    });
    let mut water = Grid::from(width, height, |i| tone.at[i].powf(1.4) * 0.22);
    for (from, press) in [(0.26, 0.17), (0.48, 0.27), (0.68, 0.38), (0.86, 0.45)] {
        let wet = Grid::from(width, height, |i| {
            let edge = from + 0.016 * uneven.at[i];
            let inside = light.there.at[i] && !light.lettering.at[i];
            if inside {
                ((tone.at[i] - edge) / 0.07).clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        let around = wet.blurred(size(7.0));
        water.change(|i, v| {
            let rim = (wet.at[i] - around.at[i]).max(0.0) * 0.45;
            let pools = 1.0 + 0.10 * uneven.at[i] + 0.25 * (tooth.at[i] - 0.5);
            over(v, (wet.at[i] * press * (1.0 + rim) * pools).clamp(0.0, 1.0))
        });
    }
    let shade = light.shadow.blurred(size(5.0));
    let behind = backdrop(shape, &light, &uneven);
    water.change(|i, v| {
        if light.there.at[i] {
            v
        } else {
            let pool = (shade.at[i] / 0.5).clamp(0.0, 1.0) * 0.34 + shade.at[i] * 0.35;
            over(behind.at[i], pool * (1.0 + 0.12 * uneven.at[i])).clamp(0.0, 1.0)
        }
    });
    let mut dark = Grid::new(width, height);
    contours(shape, &lines, &light.tone, 0.72, &mut dice).ink(&mut dark, &tooth, 0.35);
    let mut white = Grid::new(width, height);
    let mut both = Grid::from(width, height, |i| over(water.at[i], dark.at[i] * 0.94));
    letter(shape, &light, &tooth, &mut both, &mut white);
    let sheet = paper(shape, [0.965, 0.955, 0.93], 0.8, &tooth, seed);
    Grid::from(width, height, |i| {
        // Thin washes of black ink are a little blue and thick ones warm.
        let thick = both.at[i].clamp(0.0, 1.0);
        let ink = mix([0.25, 0.28, 0.34], [0.085, 0.08, 0.085], thick);
        let mut color = mix(sheet.at[i], ink, thick);
        if shape.ids[i] & GLOWS != 0 {
            color = mix(color, glow(shape.light[i]), 0.7);
        }
        mix(color, sheet.at[i], white.at[i])
    })
}

/// A pale wash behind the model that fades out into the paper.
fn backdrop(shape: &Shape, light: &Light, uneven: &Grid) -> Grid {
    let Some((across, down)) = light.there.bounds() else {
        return Grid::new(shape.width, shape.height);
    };
    let middle = |range: &std::ops::Range<usize>| (range.start + range.end) as f32 / 2.0;
    let (x, y) = (middle(&across), middle(&down) - down.len() as f32 * 0.06);
    let (wide, high) = (across.len() as f32 * 0.52, down.len() as f32 * 0.50);
    Grid::from(shape.width, shape.height, |i| {
        let (px, py) = ((i % shape.width) as f32, (i / shape.width) as f32);
        let out = ((px - x) / wide).powi(2) + ((py - y) / high).powi(2);
        let inside = ((1.0 - out + 0.07 * uneven.at[i]) / 0.6).clamp(0.0, 1.0);
        0.13 * inside * inside * (3.0 - 2.0 * inside) * (1.0 + 0.15 * uneven.at[i])
    })
}

/// A dark shape alone, to choose between rough ones.
fn silhouette(shape: &Shape, seed: u64) -> Grid<[f32; 3]> {
    let light = Light::new(shape);
    let tooth = tooth(shape, seed);
    let cover = light.there.soft().blurred(0.7);
    let sheet = paper(shape, INK.paper, INK.grain, &tooth, seed);
    Grid::from(shape.width, shape.height, |i| {
        let ink = cover.at[i].max(light.shadow.at[i] * 0.4);
        mix(sheet.at[i], INK.ink, ink * (0.97 - 0.05 * tooth.at[i]))
    })
}

#[cfg(test)]
pub(crate) mod tests;
