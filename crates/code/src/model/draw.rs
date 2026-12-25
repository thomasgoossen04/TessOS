//! Draws a scene on the processor: triangles into a depth buffer in bands that run on every core, lit
//! by a studio that turns with the camera, so that metal has something to mirror from every side.

use std::sync::OnceLock;

use g1::parallel_for;

use super::scene::{Corner, Material, Picture, Scene, Vec3, add, cross, dot, sub, times, unit};

/// Half of the height of the view at a distance of 1.
const WIDE: f32 = 0.32;
/// The rows of a band.
const BAND: usize = 24;
/// No part has this number.
pub(crate) const NOBODY: u32 = u32::MAX;

/// Where the scene is seen from: a point it turns around, in radians, and the distance to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Camera {
    pub target: Vec3,
    /// 0 is the front, and a quarter turn the model's left side.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

/// The directions right, up and forward of a view.
struct Axes {
    right: Vec3,
    up: Vec3,
    ahead: Vec3,
}

impl Camera {
    fn axes(&self) -> Axes {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let ahead = [-sy * cp, -sp, -cy * cp];
        let right = [cy, 0.0, -sy];
        Axes {
            right,
            up: cross(right, ahead),
            ahead,
        }
    }

    fn eye(&self) -> Vec3 {
        sub(self.target, times(self.axes().ahead, self.distance))
    }

    /// Stands where the box from `low` to `high` fills a view of this shape.
    pub(crate) fn fit(yaw: f32, pitch: f32, low: Vec3, high: Vec3, aspect: f32) -> Camera {
        let mut camera = Camera {
            target: times(add(low, high), 0.5),
            yaw,
            pitch,
            distance: 1.0,
        };
        let axes = camera.axes();
        let half = times(sub(high, low), 0.5);
        let mut distance: f32 = 1e-4;
        for corner in 0..8 {
            let side = |i: usize| {
                if corner >> i & 1 == 0 {
                    half[i]
                } else {
                    -half[i]
                }
            };
            let at = [side(0), side(1), side(2)];
            let reach = |along: Vec3, wide: f32| dot(at, along).abs() / wide;
            let far = reach(axes.right, WIDE * aspect).max(reach(axes.up, WIDE));
            distance = distance.max(far - dot(at, axes.ahead));
        }
        camera.distance = distance * 1.08;
        camera
    }

    /// Moves along the view by pixels of one that is `height` high, as if the target were grabbed.
    pub(crate) fn pan(&mut self, x: f32, y: f32, height: f32) {
        let axes = self.axes();
        let size = 2.0 * WIDE * self.distance / height.max(1.0);
        let by = add(times(axes.right, -x * size), times(axes.up, y * size));
        self.target = add(self.target, by);
    }
}

pub(crate) struct Look<'a> {
    pub camera: Camera,
    pub width: usize,
    pub height: usize,
    /// How many samples a pixel has along each side.
    pub samples: usize,
    pub hidden: &'a [bool],
    pub chosen: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Drawn {
    pub width: usize,
    pub height: usize,
    /// RGBA, opaque.
    pub pixels: Vec<u8>,
    /// The part at each pixel, or [`NOBODY`].
    pub parts: Vec<u32>,
}

/// A triangle on the screen. What it shows of its corners is a mix of three shares.
struct Facet {
    triangle: u32,
    /// Pixels and one over the distance.
    at: [Vec3; 3],
    /// The shares of the triangle's corners at each, which differ when it was cut off.
    shares: [Vec3; 3],
}

/// Keeps what is further away than `near` of a triangle, given as distances along the view.
fn cut(points: [(Vec3, Vec3); 3], near: f32) -> ([(Vec3, Vec3); 4], usize) {
    let mut out = [points[0]; 4];
    let mut count = 0;
    for i in 0..3 {
        let (a, b) = (points[i], points[(i + 1) % 3]);
        if a.0[2] > near {
            out[count] = a;
            count += 1;
        }
        if (a.0[2] > near) != (b.0[2] > near) {
            let t = (near - a.0[2]) / (b.0[2] - a.0[2]);
            let mix = |a: Vec3, b: Vec3| add(a, times(sub(b, a), t));
            out[count] = (mix(a.0, b.0), mix(a.1, b.1));
            count += 1;
        }
    }
    (out, count)
}

const CORNERS: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

struct View {
    eye: Vec3,
    axes: Axes,
    width: f32,
    height: f32,
    /// Pixels at a distance of 1.
    scale: f32,
    near: f32,
}

impl View {
    /// The direction through a pixel, as long as makes its distance along the view 1.
    fn ray(&self, x: f32, y: f32) -> Vec3 {
        let right = times(self.axes.right, (x - self.width / 2.0) / self.scale);
        let up = times(self.axes.up, (self.height / 2.0 - y) / self.scale);
        add(self.axes.ahead, add(right, up))
    }

    fn facets(&self, corners: [Vec3; 3], triangle: u32, out: &mut Vec<Facet>) {
        let seen = corners.map(|at| {
            let at = sub(at, self.eye);
            let axes = &self.axes;
            [dot(at, axes.right), dot(at, axes.up), dot(at, axes.ahead)]
        });
        let points = std::array::from_fn(|i| (seen[i], CORNERS[i]));
        let (points, count) = cut(points, self.near);
        let place = |(p, _): (Vec3, Vec3)| {
            let w = 1.0 / p[2];
            [
                self.width / 2.0 + p[0] * w * self.scale,
                self.height / 2.0 - p[1] * w * self.scale,
                w,
            ]
        };
        for i in 2..count {
            let three = [points[0], points[i - 1], points[i]];
            let at = three.map(place);
            let side = |n: usize| {
                (
                    at[0][n].min(at[1][n]).min(at[2][n]),
                    at[0][n].max(at[1][n]).max(at[2][n]),
                )
            };
            let ((left, right), (top, bottom)) = (side(0), side(1));
            if right < 0.0 || bottom < 0.0 || left > self.width || top > self.height {
                continue;
            }
            out.push(Facet {
                triangle,
                at,
                shares: three.map(|(_, shares)| shares),
            });
        }
    }
}

/// Calls `each` with the pixels of a facet in some rows, and the weights of its points there.
fn cover(
    at: &[Vec3; 3],
    width: usize,
    rows: std::ops::Range<usize>,
    mut each: impl FnMut(usize, usize, Vec3),
) {
    let [a, b, c] = *at;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-9 || !area.is_finite() {
        return;
    }
    let low = |n: usize| a[n].min(b[n]).min(c[n]);
    let high = |n: usize| a[n].max(b[n]).max(c[n]);
    // A pixel is covered when its middle is.
    let top = ((low(1) - 0.5).ceil().max(0.0) as usize).max(rows.start);
    let bottom = ((high(1) + 0.5).floor().max(0.0) as usize).min(rows.end);
    let left = (low(0) - 0.5).ceil().max(0.0) as usize;
    let right = ((high(0) + 0.5).floor().max(0.0) as usize).min(width);
    let by = 1.0 / area;
    let edge = |p: Vec3, q: Vec3, x: f32, y: f32| {
        ((q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])) * by
    };
    for y in top..bottom {
        let fy = y as f32 + 0.5;
        for x in left..right {
            let fx = x as f32 + 0.5;
            let weights = [edge(b, c, fx, fy), edge(c, a, fx, fy), edge(a, b, fx, fy)];
            if weights.iter().all(|w| *w >= 0.0) {
                each(x, y, weights);
            }
        }
    }
}

/// What a facet shows at a pixel, from the weights of its points there.
fn corner(scene: &Scene, facet: &Facet, weights: Vec3) -> Corner {
    let near: Vec3 = std::array::from_fn(|i| weights[i] * facet.at[i][2]);
    let sum = near[0] + near[1] + near[2];
    let mut shares = [0.0; 3];
    for (share, at) in facet.shares.iter().zip(near) {
        shares = add(shares, times(*share, at / sum));
    }
    let of = &scene.triangles[facet.triangle as usize].corners;
    let mix = |get: fn(&Corner) -> Vec3| {
        let [a, b, c] = [0, 1, 2].map(|i| times(get(&of[i]), shares[i]));
        add(add(a, b), c)
    };
    let uv = |n: usize| of[0].uv[n] * shares[0] + of[1].uv[n] * shares[1] + of[2].uv[n] * shares[2];
    Corner {
        at: mix(|c| c.at),
        normal: mix(|c| c.normal),
        uv: [uv(0), uv(1)],
        color: mix(|c| c.color),
    }
}

fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What the studio shines from a direction, blurred as a surface of this roughness mirrors it. Seen
/// from the camera, with x to the right, y up and z toward it.
fn studio(to: Vec3, roughness: f32) -> Vec3 {
    let blur = 0.04 + roughness * 0.9;
    let floor = [0.36, 0.35, 0.335];
    // Brighter to the sides, so that a flat blade changes as it turns.
    let wall = times([0.62, 0.64, 0.68], 0.75 + 0.55 * to[0].abs());
    let roof = [0.95, 0.98, 1.04];
    let low = smooth(-blur, blur, to[1]);
    let high = smooth(0.35 - blur, 0.75 + blur, to[1]);
    let mut light = add(times(floor, 1.0 - low), times(wall, low * (1.0 - high)));
    light = add(light, times(roof, high));
    // Lamps: where they are, how wide and how bright.
    for (at, size, power) in [
        ([-0.55, 0.62, 0.56], 0.93, 4.6),
        ([0.88, 0.25, 0.40], 0.95, 2.2),
        ([0.25, 0.35, -0.90], 0.92, 3.0),
    ] {
        let near = smooth(size - blur * 0.8, size + 0.03 + blur * 0.12, dot(to, at));
        light = add(light, [near * power / (1.0 + 7.0 * roughness); 3]);
    }
    light
}

/// The light that a matt surface gets from every side.
fn shine(normal: Vec3) -> Vec3 {
    let high = normal[1] * 0.5 + 0.5;
    let around = add(
        times([0.20, 0.19, 0.18], 1.0 - high),
        times([0.52, 0.54, 0.58], high),
    );
    let key = dot(normal, [-0.55, 0.62, 0.56]).max(0.0) * 0.62;
    let fill = dot(normal, [0.88, 0.25, 0.40]).max(0.0) * 0.18;
    add(around, [key + fill; 3])
}

fn linear(byte: u8) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    })[byte as usize]
}

/// Light as a byte of the screen, which bright light only gets close to white in.
fn screen(light: f32) -> u8 {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let byte = |i: usize| {
            let v = i as f32 / 4095.0;
            let v = if v <= 0.0031308 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (v * 255.0).round() as u8
        };
        (0..4096).map(byte).collect()
    });
    let soft = if light <= 0.7 {
        light.max(0.0)
    } else {
        1.0 - 0.3 / (1.0 + (light - 0.7) / 0.3)
    };
    table[(soft * 4095.0) as usize]
}

/// The nearest pixel of a picture that repeats.
fn pick(picture: &Picture, uv: [f32; 2]) -> [u8; 4] {
    let at = |v: f32, size: usize| ((v - v.floor()) * size as f32) as usize % size.max(1);
    let (x, y) = (at(uv[0], picture.width), at(uv[1], picture.height));
    let pixel = picture.pixels.get(y * picture.width + x);
    pixel.copied().unwrap_or([255; 4])
}

struct Shader<'a> {
    scene: &'a Scene,
    view: &'a View,
}

impl Shader<'_> {
    /// The light from a point of a surface, and how much it covers.
    fn surface(&self, corner: &Corner, material: &Material) -> (Vec3, f32) {
        let mut base: Vec3 = std::array::from_fn(|i| material.color[i] * corner.color[i]);
        let (mut alpha, mut metallic, mut roughness) =
            (material.alpha, material.metallic, material.roughness);
        if let Some(picture) = material.picture.and_then(|at| self.scene.pictures.get(at)) {
            let [r, g, b, a] = pick(picture, corner.uv);
            base = [
                base[0] * linear(r),
                base[1] * linear(g),
                base[2] * linear(b),
            ];
            alpha *= f32::from(a) / 255.0;
        }
        if let Some(picture) = material.surface.and_then(|at| self.scene.pictures.get(at)) {
            let [_, g, b, _] = pick(picture, corner.uv);
            roughness *= f32::from(g) / 255.0;
            metallic *= f32::from(b) / 255.0;
        }
        let roughness = roughness.clamp(0.05, 1.0);
        let to_eye = unit(sub(self.view.eye, corner.at));
        // Both sides of a face show.
        let mut normal = unit(corner.normal);
        if dot(normal, to_eye) < 0.0 {
            normal = times(normal, -1.0);
        }
        let facing = dot(normal, to_eye);
        let mirrored = sub(times(normal, 2.0 * facing), to_eye);
        let turned = |v: Vec3| {
            let axes = &self.view.axes;
            [dot(v, axes.right), dot(v, axes.up), -dot(v, axes.ahead)]
        };
        // The studio stands upright however the camera looks down.
        let upright = |v: Vec3| {
            let seen = turned(v);
            let level = (1.0 - v[1] * v[1]).max(0.0).sqrt();
            let flat = (seen[0] * seen[0] + seen[2] * seen[2]).sqrt().max(1e-6);
            [seen[0] / flat * level, v[1], seen[2] / flat * level]
        };
        let edge = (1.0 - facing).clamp(0.0, 1.0).powi(5);
        let light = shine(upright(normal));
        let mirror = studio(upright(mirrored), roughness);
        let out = std::array::from_fn(|i| {
            let straight = 0.04 + (base[i] - 0.04) * metallic;
            let most = (1.0 - roughness).max(straight);
            let share = straight + (most - straight) * edge;
            base[i] * (1.0 - metallic) * light[i] + share * mirror[i] + material.glow[i]
        });
        // The edge of glass mirrors more than its middle.
        (
            out,
            if material.is_clear {
                alpha + (1.0 - alpha) * edge
            } else {
                alpha
            },
        )
    }

    /// The backdrop behind everything at a row.
    fn backdrop(&self, y: f32) -> Vec3 {
        let down = y / self.view.height;
        add(
            times([0.034, 0.037, 0.043], 1.0 - down),
            times([0.012, 0.013, 0.015], down),
        )
    }

    /// How much the grid on the ground covers a sample. `depth` is one over the distance of what is
    /// there already.
    fn grid(&self, ray: Vec3, depth: f32, grid: &Grid) -> f32 {
        let axes = &self.view.axes;
        let far = (grid.ground - self.view.eye[1]) / ray[1];
        if !far.is_finite() || far <= self.view.near || 1.0 / far <= depth {
            return 0.0;
        }
        let at = add(self.view.eye, times(ray, far));
        let off = sub(at, grid.middle);
        let near = 1.0 - smooth(grid.reach, 3.0 * grid.reach, off[0].hypot(off[2]));
        if near <= 0.0 {
            return 0.0;
        }
        let pixel = far * grid.samples / self.view.scale;
        // How far the ground moves along an axis from one pixel to the next, across and down.
        let moves = |axis: usize| {
            let along = |way: Vec3| (way[axis] - ray[axis] * way[1] / ray[1]) * pixel;
            along(axes.right).hypot(along(axes.up)).max(1e-12)
        };
        let moves = [moves(0), moves(2)];
        let strength = |step: f32| {
            let line = |v: f32, moves: f32| {
                let pixels = (v / step - (v / step).round()).abs() * step / moves;
                // Lines that come too close to each other to tell apart fade away.
                let apart = 1.0 - smooth(0.06, 0.25, moves / step);
                (1.0 - smooth(0.0, LINE, pixels)) * apart
            };
            line(at[0], moves[0]).max(line(at[2], moves[1]))
        };
        near * (0.09 * strength(grid.step)).max(0.18 * strength(grid.step * 10.0))
    }
}

/// How many pixels a line of the grid takes to fade out to each side.
const LINE: f32 = 1.4;

/// The grid on the ground, which fades out around the model.
struct Grid {
    middle: Vec3,
    ground: f32,
    step: f32,
    /// How far from the middle it starts to fade.
    reach: f32,
    /// The samples along a side of a pixel, so that lines are as wide with any number of them.
    samples: f32,
}

/// The distance between the lines of the grid for a model of this size: a power of ten.
pub(crate) fn grid_step(low: Vec3, high: Vec3) -> f32 {
    let [x, y, z] = sub(high, low);
    10f32.powf((x.max(y).max(z).max(1e-6) / 3.0).log10().floor())
}

struct Band<'a> {
    first: usize,
    colors: &'a mut [Vec3],
    parts: &'a mut [u32],
    solid: Vec<u32>,
    clear: Vec<u32>,
}

/// Draws the scene. The part at each pixel is the one in front, clear or not.
pub(crate) fn draw(scene: &Scene, look: &Look) -> Drawn {
    let samples = look.samples.max(1);
    let (width, height) = (look.width.max(1) * samples, look.height.max(1) * samples);
    let view = View {
        eye: look.camera.eye(),
        axes: look.camera.axes(),
        width: width as f32,
        height: height as f32,
        scale: height as f32 / (2.0 * WIDE),
        near: look.camera.distance * 0.002,
    };
    let is_hidden = |part: u32| look.hidden.get(part as usize).copied().unwrap_or(false);

    let chunks: Vec<usize> = (0..scene.triangles.len()).step_by(4096).collect();
    let mut found: Vec<Vec<Facet>> = chunks.iter().map(|_| Vec::new()).collect();
    parallel_for!(i, out in &mut found {
        let from = i * 4096;
        let to = (from + 4096).min(scene.triangles.len());
        for (n, triangle) in scene.triangles[from..to].iter().enumerate() {
            if !is_hidden(triangle.part) {
                view.facets(triangle.corners.map(|c| c.at), (from + n) as u32, out);
            }
        }
    });
    let facets: Vec<Facet> = found.into_iter().flatten().collect();
    let material = |facet: &Facet| {
        let triangle = &scene.triangles[facet.triangle as usize];
        &scene.materials[triangle.material as usize]
    };

    let mut colors = vec![[0.0; 3]; width * height];
    let mut parts = vec![NOBODY; width * height];
    let mut bands: Vec<Band> = colors
        .chunks_mut(width * BAND)
        .zip(parts.chunks_mut(width * BAND))
        .enumerate()
        .map(|(i, (colors, parts))| Band {
            first: i * BAND,
            colors,
            parts,
            solid: Vec::new(),
            clear: Vec::new(),
        })
        .collect();
    let mut sort = |i: u32, is_clear: bool| {
        let at = &facets[i as usize].at;
        let top = at[0][1].min(at[1][1]).min(at[2][1]).max(0.0) as usize / BAND;
        let bottom = at[0][1].max(at[1][1]).max(at[2][1]).max(0.0) as usize / BAND;
        let last = bands.len() - 1;
        for band in &mut bands[top.min(last)..=bottom.min(last)] {
            if is_clear {
                &mut band.clear
            } else {
                &mut band.solid
            }
            .push(i);
        }
    };
    let mut clear = Vec::new();
    for (i, facet) in facets.iter().enumerate() {
        if material(facet).is_clear {
            clear.push(i as u32);
        } else {
            sort(i as u32, false);
        }
    }
    // The furthest first, so that nearer ones cover them.
    let depth = |i: &u32| facets[*i as usize].at.iter().map(|p| p[2]).sum::<f32>();
    clear.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
    clear.iter().for_each(|i| sort(*i, true));

    let shader = Shader { scene, view: &view };
    let size = sub(scene.high, scene.low);
    let grid = Grid {
        middle: times(add(scene.low, scene.high), 0.5),
        ground: scene.low[1],
        step: grid_step(scene.low, scene.high),
        reach: dot(size, size).sqrt().max(look.camera.distance * 0.6),
        samples: samples as f32,
    };
    parallel_for!(band in &mut bands {
        let size = band.colors.len();
        let rows = band.first..band.first + size / width;
        let mut depths = vec![0.0f32; size];
        let mut nearest = vec![(u32::MAX, [0.0f32; 3]); size];
        for i in &band.solid {
            let facet = &facets[*i as usize];
            let material = material(facet);
            cover(&facet.at, width, rows.clone(), |x, y, weights| {
                let at = (y - band.first) * width + x;
                let depth = (0..3).map(|n| weights[n] * facet.at[n][2]).sum::<f32>();
                if depth <= depths[at] {
                    return;
                }
                if material.cutoff > 0.0 {
                    let corner = corner(scene, facet, weights);
                    if shader.surface(&corner, material).1 < material.cutoff {
                        return;
                    }
                }
                depths[at] = depth;
                nearest[at] = (*i, weights);
            });
        }
        for y in rows.clone() {
            let backdrop = shader.backdrop(y as f32);
            for x in 0..width {
                let at = (y - band.first) * width + x;
                let (i, weights) = nearest[at];
                band.colors[at] = backdrop;
                if let Some(facet) = facets.get(i as usize) {
                    let corner = corner(scene, facet, weights);
                    band.colors[at] = shader.surface(&corner, material(facet)).0;
                    band.parts[at] = scene.triangles[facet.triangle as usize].part;
                }
                let ray = view.ray(x as f32 + 0.5, y as f32 + 0.5);
                let line = shader.grid(ray, depths[at], &grid);
                band.colors[at] = add(band.colors[at], times(sub([0.5; 3], band.colors[at]), line));
            }
        }
        for i in &band.clear {
            let facet = &facets[*i as usize];
            let material = material(facet);
            cover(&facet.at, width, rows.clone(), |x, y, weights| {
                let at = (y - band.first) * width + x;
                let depth = (0..3).map(|n| weights[n] * facet.at[n][2]).sum::<f32>();
                if depth <= depths[at] {
                    return;
                }
                let (light, share) = shader.surface(&corner(scene, facet, weights), material);
                let under = band.colors[at];
                band.colors[at] = add(under, times(sub(light, under), share.clamp(0.0, 1.0)));
                band.parts[at] = scene.triangles[facet.triangle as usize].part;
            });
        }
    });
    drop(bands);
    reduce(&colors, &parts, width, look, samples)
}

/// Makes pixels of the samples, with the chosen part in a tint and an outline.
fn reduce(colors: &[Vec3], parts: &[u32], width: usize, look: &Look, samples: usize) -> Drawn {
    const MARK: [f32; 3] = [255.0, 150.0, 30.0];
    let (across, down) = (look.width.max(1), look.height.max(1));
    let height = down * samples;
    let mut drawn = Drawn {
        width: across,
        height: down,
        pixels: vec![255; across * down * 4],
        parts: vec![NOBODY; across * down],
    };
    let is_chosen =
        |x: usize, y: usize| look.chosen.is_some_and(|part| parts[y * width + x] == part);
    let is_edge = |x: usize, y: usize| {
        let by = samples;
        let sides = [
            (x.saturating_sub(by), y),
            ((x + by).min(width - 1), y),
            (x, y.saturating_sub(by)),
            (x, (y + by).min(height - 1)),
        ];
        sides.iter().any(|(x, y)| !is_chosen(*x, *y))
    };
    let mut rows: Vec<(&mut [u8], &mut [u32])> = drawn
        .pixels
        .chunks_mut(across * 4)
        .zip(drawn.parts.chunks_mut(across))
        .collect();
    parallel_for!(y, (pixels, front) in &mut rows {
        for x in 0..across {
            let mut sum = [0.0f32; 3];
            for sample in 0..samples * samples {
                let (sx, sy) = (x * samples + sample % samples, y * samples + sample / samples);
                let light = colors[sy * width + sx];
                let mark = match is_chosen(sx, sy) {
                    true if is_edge(sx, sy) => 1.0,
                    true => 0.16,
                    false => 0.0,
                };
                for i in 0..3 {
                    let byte = f32::from(screen(light[i]));
                    sum[i] += byte + (MARK[i] - byte) * mark;
                }
            }
            for i in 0..3 {
                pixels[x * 4 + i] = (sum[i] / (samples * samples) as f32).round() as u8;
            }
            let middle = samples / 2;
            front[x] = parts[(y * samples + middle) * width + x * samples + middle];
        }
    });
    drop(rows);
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Scratch;
    use crate::model::scene::{read, tests::boxes};

    fn look(camera: Camera, hidden: &[bool]) -> Look<'_> {
        Look {
            camera,
            width: 120,
            height: 90,
            samples: 1,
            hidden,
            chosen: None,
        }
    }

    fn count(drawn: &Drawn, part: u32) -> usize {
        drawn.parts.iter().filter(|p| **p == part).count()
    }

    #[test]
    fn a_model_fits_its_view_from_every_side() {
        let scratch = Scratch::new("draw-fit");
        let scene = read(&boxes(&scratch)).expect("a model");
        for (yaw, pitch) in [(0.0, 0.0), (0.7, 0.4), (3.0, -0.5), (0.0, 1.55)] {
            let camera = Camera::fit(yaw, pitch, scene.low, scene.high, 120.0 / 90.0);
            let drawn = draw(&scene, &look(camera, &[]));
            let is_border =
                |i: usize| !(120..120 * 89).contains(&i) || i % 120 == 0 || i % 120 == 119;
            let shown = |i: &usize| drawn.parts[*i] != NOBODY;
            assert!(
                !(0..drawn.parts.len()).filter(shown).any(is_border),
                "{yaw}"
            );
            assert!(
                (0..drawn.parts.len()).filter(shown).count() > 1500,
                "{yaw} {pitch}"
            );
        }
    }

    #[test]
    fn what_is_in_front_shows_and_what_is_hidden_does_not() {
        let scratch = Scratch::new("draw-front");
        let scene = read(&boxes(&scratch)).expect("a model");
        let camera = Camera::fit(0.0, 1.5, scene.low, scene.high, 120.0 / 90.0);
        let from_above = draw(&scene, &look(camera, &[]));
        assert!(count(&from_above, 1) > 10 * count(&from_above, 0));
        let without_lid = draw(&scene, &look(camera, &[false, true]));
        assert!(count(&without_lid, 0) > 500 && count(&without_lid, 1) == 0);
        // Its left is on the right of who looks at its front.
        let front = Camera::fit(0.0, 0.0, scene.low, scene.high, 120.0 / 90.0);
        let mut moved = front;
        moved.pan(30.0, 0.0, 90.0);
        let middle = |drawn: &Drawn| {
            let at = (0..drawn.parts.len()).filter(|i| drawn.parts[*i] != NOBODY);
            let columns: Vec<usize> = at.map(|i| i % 120).collect();
            columns.iter().sum::<usize>() as f32 / columns.len() as f32
        };
        let by =
            middle(&draw(&scene, &look(moved, &[]))) - middle(&draw(&scene, &look(front, &[])));
        assert!((by - 30.0).abs() < 5.0, "it follows the mouse: {by}");
    }

    #[test]
    fn a_camera_inside_a_model_sees_its_walls() {
        let scratch = Scratch::new("draw-inside");
        let scene = read(&boxes(&scratch)).expect("a model");
        let camera = Camera {
            target: [0.0, 1.0, 0.0],
            yaw: 0.3,
            pitch: 0.1,
            distance: 0.1,
        };
        let drawn = draw(&scene, &look(camera, &[]));
        assert_eq!(count(&drawn, NOBODY), 0);
    }

    #[test]
    fn metal_mirrors_and_glass_lets_through() {
        let scratch = Scratch::new("draw-metal");
        let scene = read(&boxes(&scratch)).expect("a model");
        let camera = Camera::fit(0.6, 0.35, scene.low, scene.high, 120.0 / 90.0);
        let brightness = |scene: &Scene, part: u32| {
            let drawn = draw(scene, &look(camera, &[]));
            let of = (0..drawn.parts.len()).filter(|i| drawn.parts[*i] == part);
            let bytes: Vec<f32> = of.map(|i| f32::from(drawn.pixels[i * 4])).collect();
            let mean = bytes.iter().sum::<f32>() / bytes.len() as f32;
            let spread = bytes.iter().map(|b| (b - mean).powi(2)).sum::<f32>() / bytes.len() as f32;
            (mean, spread.sqrt())
        };
        let mut matt = scene.clone();
        matt.materials[0].metallic = 0.0;
        matt.materials[0].roughness = 0.9;
        let (metal, plain) = (brightness(&scene, 0), brightness(&matt, 0));
        assert!(
            (metal.0 - plain.0).abs() + (metal.1 - plain.1).abs() > 12.0,
            "{metal:?} {plain:?}"
        );
        let mut solid = scene.clone();
        solid.materials[1].is_clear = false;
        solid.materials[1].alpha = 1.0;
        assert!(brightness(&solid, 1).0 > brightness(&scene, 1).0 + 10.0);
    }

    #[test]
    fn steel_stands_out_from_the_backdrop_as_it_turns() {
        let scratch = Scratch::new("draw-steel");
        let scene = read(&boxes(&scratch)).expect("a model");
        for step in 0..24 {
            let yaw = step as f32 * std::f32::consts::TAU / 24.0;
            let camera = Camera::fit(yaw, 0.2, scene.low, scene.high, 120.0 / 90.0);
            let drawn = draw(&scene, &look(camera, &[false, true]));
            let green = |i: usize| i32::from(drawn.pixels[i * 4 + 1]);
            let steel = (0..drawn.parts.len()).filter(|i| drawn.parts[*i] == 0);
            // Against what is behind it at the same height.
            let near = steel
                .clone()
                .filter(|i| green(*i) < green(i / 120 * 120) + 45);
            assert!(near.count() * 20 < steel.count(), "{yaw}");
        }
    }

    #[test]
    fn the_grid_is_even_and_looks_the_same_while_it_moves() {
        let scratch = Scratch::new("draw-grid");
        let scene = read(&boxes(&scratch)).expect("a model");
        let hidden = [true, true];
        for (yaw, pitch) in [(0.6, 0.35), (0.1, 0.15), (2.0, 1.2)] {
            let camera = Camera::fit(yaw, pitch, scene.low, scene.high, 120.0 / 90.0);
            let green = |samples: usize| {
                let look = Look {
                    width: 480,
                    height: 360,
                    samples,
                    ..look(camera, &hidden)
                };
                let pixels = draw(&scene, &look).pixels;
                pixels
                    .chunks(4)
                    .map(|p| i32::from(p[1]))
                    .collect::<Vec<_>>()
            };
            let (moving, resting) = (green(1), green(2));
            let most = |pixels: &[i32]| pixels.iter().copied().max().unwrap_or(0);
            assert!(most(&moving) > 60, "{yaw}: there are lines");
            let apart = moving.iter().zip(&resting).map(|(a, b)| (a - b).abs());
            assert!(apart.max().unwrap_or(0) <= 12, "{yaw} {pitch}");
        }
    }

    #[test]
    fn a_chosen_part_is_marked() {
        let scratch = Scratch::new("draw-chosen");
        let scene = read(&boxes(&scratch)).expect("a model");
        let camera = Camera::fit(0.0, 0.0, scene.low, scene.high, 120.0 / 90.0);
        let plain = draw(&scene, &look(camera, &[]));
        let marked = draw(
            &scene,
            &Look {
                chosen: Some(0),
                ..look(camera, &[])
            },
        );
        for (i, part) in plain.parts.iter().enumerate() {
            let is_same = plain.pixels[i * 4..][..3] == marked.pixels[i * 4..][..3];
            assert_eq!(is_same, *part != 0, "{i}");
        }
    }

    /// `TESS_CODE_MODEL=FILE cargo test --release -p tess-code how_long -- --ignored --nocapture`
    #[test]
    #[ignore = "measures"]
    #[allow(clippy::print_stdout)]
    fn how_long_a_frame_takes() {
        let path = std::env::var("TESS_CODE_MODEL").expect("TESS_CODE_MODEL");
        let now = std::time::Instant::now();
        let scene = read(std::path::Path::new(&path)).expect("a model");
        println!(
            "{} triangles read in {:?}",
            scene.triangles.len(),
            now.elapsed()
        );
        let camera = Camera::fit(0.6, 0.35, scene.low, scene.high, 1.0);
        for samples in [1, 2, 1, 2] {
            let now = std::time::Instant::now();
            let look = Look {
                width: 1000,
                height: 1000,
                samples,
                ..look(camera, &[])
            };
            draw(&scene, &look);
            println!("{samples} samples: {:?}", now.elapsed());
        }
    }
}
