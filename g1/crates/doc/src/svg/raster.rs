//! Pixels: how much of each a shape covers, and what is painted there.

use g1_ui::{Color, Image, Point};

use super::path::Matrix;

/// Red, green, blue and alpha, the colors multiplied by the alpha.
pub(crate) type Pixel = [u8; 4];

/// A rectangle of whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: usize,
    pub(crate) h: usize,
}

impl Area {
    /// The pixels touched by what lies between two corners.
    pub(crate) fn around(from: Point, to: Point) -> Area {
        let (x, y) = (from.x.floor() as i32, from.y.floor() as i32);
        let side = |low: i32, high: f32| (high.ceil() as i32).saturating_sub(low).max(0) as usize;
        Area {
            x,
            y,
            w: side(x, to.x),
            h: side(y, to.y),
        }
    }

    pub(crate) fn intersect(self, other: Area) -> Area {
        let end = |at: i32, size: usize| at.saturating_add(size.min(i32::MAX as usize) as i32);
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = end(self.x, self.w).min(end(other.x, other.w));
        let bottom = end(self.y, self.h).min(end(other.y, other.h));
        Area {
            x,
            y,
            w: right.saturating_sub(x).max(0) as usize,
            h: bottom.saturating_sub(y).max(0) as usize,
        }
    }

    pub(crate) fn size(&self) -> usize {
        self.w * self.h
    }
}

/// Adds up edges into how often each pixel is wound around: every edge adds its signed area to the
/// cells it crosses, and a running sum along each row gives the rest.
pub(crate) struct Cover {
    pub(crate) area: Area,
    cells: Vec<f32>,
    /// How many more pixels edges may go through; the rest of them is left out.
    pub(crate) left: usize,
}

impl Cover {
    pub(crate) fn new(area: Area) -> Cover {
        Cover {
            area,
            cells: vec![0.0; (area.w + 2) * area.h],
            left: usize::MAX,
        }
    }

    pub(crate) fn polygon(&mut self, points: impl Iterator<Item = Point>) {
        let mut points = points;
        let Some(first) = points.next() else { return };
        let mut from = first;
        for to in points.chain([first]) {
            self.line(from, to);
            from = to;
        }
    }

    fn line(&mut self, from: Point, to: Point) {
        let (x, y) = (self.area.x as f32, self.area.y as f32);
        let (from, to) = (
            Point::new(from.x - x, from.y - y),
            Point::new(to.x - x, to.y - y),
        );
        let finite = from.x.is_finite() && from.y.is_finite() && to.x.is_finite();
        if !finite || !to.y.is_finite() || from.y == to.y {
            return;
        }
        let (sign, top, bottom) = if from.y < to.y {
            (1.0, from, to)
        } else {
            (-1.0, to, from)
        };
        let slope = (bottom.x - top.x) / (bottom.y - top.y);
        let x_at = |y: f32| top.x + (y - top.y) * slope;
        let (low, high) = (top.y.max(0.0), bottom.y.min(self.area.h as f32));
        let width = self.area.w as f32;
        let touched = (high - low).max(0.0) + (to.x - from.x).abs().min(width);
        match self.left.checked_sub(touched as usize + 1) {
            Some(left) => self.left = left,
            None => {
                self.left = 0;
                return;
            }
        }
        let mut y = low;
        while y < high {
            let row = y as usize;
            let next = ((row + 1) as f32).min(high);
            let (a, b) = (x_at(y), x_at(next));
            self.row(row, a.min(b), a.max(b), (next - y) * sign, width);
            y = next;
        }
    }

    /// An edge from `a` to `b` within one row, which is `height` of the row high.
    fn row(&mut self, row: usize, a: f32, b: f32, height: f32, width: f32) {
        let start = row * (self.area.w + 2);
        if b <= 0.0 {
            self.cells[start] += height;
            return;
        }
        if a >= width {
            return;
        }
        let per_x = if b > a { height / (b - a) } else { 0.0 };
        if a < 0.0 {
            self.cells[start] += -a * per_x;
        }
        let (mut x, end) = (a.max(0.0), b.min(width));
        loop {
            let cell = (x as usize).min(self.area.w);
            let to = ((cell + 1) as f32).min(end);
            let part = if per_x != 0.0 {
                (to - x) * per_x
            } else {
                height
            };
            let right = (x + to) / 2.0 - cell as f32;
            self.cells[start + cell] += part * (1.0 - right);
            self.cells[start + cell + 1] += part * right;
            if to >= end {
                return;
            }
            x = to;
        }
    }

    /// How much of each pixel is covered, 0 to 255.
    pub(crate) fn finish(self, even_odd: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.area.size());
        for row in self.cells.chunks_exact(self.area.w + 2) {
            let mut sum = 0.0f32;
            for cell in &row[..self.area.w] {
                sum += cell;
                let around = sum.abs();
                let covered = if even_odd {
                    1.0 - (around % 2.0 - 1.0).abs()
                } else {
                    around.min(1.0)
                };
                out.push((covered * 255.0 + 0.5) as u8);
            }
        }
        out
    }
}

fn times(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

pub(crate) fn faded(pixel: Pixel, by: u8) -> Pixel {
    if by == 255 {
        return pixel;
    }
    pixel.map(|v| times(v, by))
}

pub(crate) fn pixel(color: Color) -> Pixel {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let a = color.a.clamp(0.0, 1.0);
    [
        byte(color.r * a),
        byte(color.g * a),
        byte(color.b * a),
        byte(a),
    ]
}

/// How a gradient or a tile goes on past its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spread {
    Pad,
    Reflect,
    Repeat,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Run {
    Linear {
        from: Point,
        to: Point,
    },
    Radial {
        center: Point,
        focus: Point,
        inner: f32,
        radius: f32,
    },
}

/// What a shape is filled with, by the place of a pixel's middle.
pub(crate) enum Shade<'a> {
    Plain(Pixel),
    Gradient {
        /// From pixels to the gradient's own space.
        back: Matrix,
        run: Run,
        spread: Spread,
        table: Vec<Pixel>,
    },
    Tile {
        back: Matrix,
        canvas: &'a Canvas,
        /// The size of the canvas in the space `back` leads to.
        size: (f32, f32),
        repeat: bool,
    },
}

/// The colors along a gradient in 256 steps.
pub(crate) fn table(stops: &[(f32, Color)]) -> Vec<Pixel> {
    (0..256)
        .map(|i| {
            let at = i as f32 / 255.0;
            let after = stops.iter().position(|s| s.0 > at).unwrap_or(stops.len());
            let color = match (after.checked_sub(1).map(|b| stops[b]), stops.get(after)) {
                (Some(before), Some(&next)) => {
                    let t = (at - before.0) / (next.0 - before.0).max(1e-6);
                    before.1.lerp(next.1, t)
                }
                (Some(only), None) => only.1,
                (None, Some(&only)) => only.1,
                (None, None) => Color::TRANSPARENT,
            };
            pixel(color)
        })
        .collect()
}

impl Shade<'_> {
    /// An image with nothing but this on it.
    pub(crate) fn image(&self, w: usize, h: usize) -> Image {
        let mut canvas = Canvas::new(Area { x: 0, y: 0, w, h });
        canvas.paint(canvas.area, &vec![255; w * h], self);
        canvas.into_image()
    }

    fn at(&self, x: f32, y: f32) -> Pixel {
        match self {
            Shade::Plain(pixel) => *pixel,
            Shade::Gradient {
                back,
                run,
                spread,
                table,
            } => {
                let Some(t) = run.place(back.apply(Point::new(x, y))) else {
                    return [0; 4];
                };
                let t = match spread {
                    Spread::Pad => t.clamp(0.0, 1.0),
                    Spread::Repeat => t.rem_euclid(1.0),
                    Spread::Reflect => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
                };
                table[((t * 255.0 + 0.5) as usize).min(255)]
            }
            Shade::Tile {
                back,
                canvas,
                size,
                repeat,
            } => {
                let p = back.apply(Point::new(x, y));
                let (w, h) = (canvas.area.w as f32, canvas.area.h as f32);
                canvas.smooth(p.x / size.0 * w - 0.5, p.y / size.1 * h - 0.5, *repeat)
            }
        }
    }
}

impl Run {
    /// How far along the gradient a point is; `None` where a radial one doesn't reach.
    fn place(&self, p: Point) -> Option<f32> {
        match *self {
            Run::Linear { from, to } => {
                let (dx, dy) = (to.x - from.x, to.y - from.y);
                let length = dx * dx + dy * dy;
                if length <= 0.0 {
                    return Some(1.0);
                }
                Some(((p.x - from.x) * dx + (p.y - from.y) * dy) / length)
            }
            Run::Radial {
                center,
                focus,
                inner,
                radius,
            } => {
                // The largest `t` for which `p` is on the circle between the focus and the edge.
                let (cx, cy) = (center.x - focus.x, center.y - focus.y);
                let (px, py) = (p.x - focus.x, p.y - focus.y);
                let grow = radius - inner;
                let a = cx * cx + cy * cy - grow * grow;
                let b = px * cx + py * cy + inner * grow;
                let c = px * px + py * py - inner * inner;
                if a.abs() < 1e-9 {
                    return (b != 0.0).then_some(c / (2.0 * b));
                }
                let root = b * b - a * c;
                if root < 0.0 {
                    return None;
                }
                let root = root.sqrt();
                let (one, two) = ((b + root) / a, (b - root) / a);
                let fits = |t: &f32| inner + t * grow >= 0.0;
                [one.max(two), one.min(two)].into_iter().find(fits)
            }
        }
    }
}

/// Pixels to draw on, somewhere on the picture.
#[derive(Clone, Debug, Default)]
pub(crate) struct Canvas {
    pub(crate) area: Area,
    pub(crate) pixels: Vec<Pixel>,
}

impl Canvas {
    pub(crate) fn new(area: Area) -> Canvas {
        Canvas {
            area,
            pixels: vec![[0; 4]; area.size()],
        }
    }

    pub(crate) fn from_image(image: &Image) -> Canvas {
        let area = Area {
            x: 0,
            y: 0,
            w: image.width() as usize,
            h: image.height() as usize,
        };
        let source = image.pixels().as_chunks::<4>().0;
        let pixels = source.iter().map(|&[r, g, b, a]| {
            let [r, g, b] = [r, g, b].map(|v| times(v, a));
            [r, g, b, a]
        });
        Canvas {
            area,
            pixels: pixels.collect(),
        }
    }

    pub(crate) fn into_image(self) -> Image {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for [r, g, b, a] in self.pixels {
            let alpha = u32::from(a.max(1));
            let own = |v: u8| ((u32::from(v) * 255 + alpha / 2) / alpha).min(255) as u8;
            out.extend([own(r), own(g), own(b), a]);
        }
        Image::from_rgba(self.area.w as u32, self.area.h as u32, out)
    }

    /// Paints `shade` over the part of the canvas at `area`, as much as `cover` says.
    pub(crate) fn paint(&mut self, area: Area, cover: &[u8], shade: &Shade) {
        let left = (area.x - self.area.x) as usize;
        let top = (area.y - self.area.y) as usize;
        for (y, covered) in cover.chunks_exact(area.w.max(1)).enumerate() {
            let start = (top + y) * self.area.w + left;
            let row = &mut self.pixels[start..start + area.w];
            let middle = area.y as f32 + y as f32 + 0.5;
            for (x, (pixel, &covered)) in row.iter_mut().zip(covered).enumerate() {
                if covered > 0 {
                    let source = shade.at(area.x as f32 + x as f32 + 0.5, middle);
                    over(pixel, faded(source, covered));
                }
            }
        }
    }

    /// Draws `other`, which lies within this canvas.
    pub(crate) fn draw(&mut self, other: &Canvas) {
        let left = (other.area.x - self.area.x) as usize;
        let top = (other.area.y - self.area.y) as usize;
        for (y, source) in other.pixels.chunks_exact(other.area.w.max(1)).enumerate() {
            let start = (top + y) * self.area.w + left;
            let row = &mut self.pixels[start..start + other.area.w];
            row.iter_mut()
                .zip(source)
                .for_each(|(to, &from)| over(to, from));
        }
    }

    /// The four pixels around a place, blended.
    fn smooth(&self, x: f32, y: f32, repeat: bool) -> Pixel {
        let (left, top) = (x.floor(), y.floor());
        let (right, down) = (x - left, y - top);
        let place = |v: f32, size: usize| {
            let v = v as i64;
            let size = size as i64;
            (if repeat {
                v.rem_euclid(size)
            } else {
                v.clamp(0, size - 1)
            }) as usize
        };
        if self.pixels.is_empty() {
            return [0; 4];
        }
        let (x0, x1) = (place(left, self.area.w), place(left + 1.0, self.area.w));
        let (y0, y1) = (place(top, self.area.h), place(top + 1.0, self.area.h));
        let at = |x: usize, y: usize| self.pixels[y * self.area.w + x];
        let corners = [at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1)];
        std::array::from_fn(|c| {
            let [a, b, d, e] = corners.map(|p| f32::from(p[c]));
            let (upper, lower) = (a + (b - a) * right, d + (e - d) * right);
            (upper + (lower - upper) * down + 0.5) as u8
        })
    }
}

fn over(to: &mut Pixel, from: Pixel) {
    if from[3] == 255 {
        *to = from;
        return;
    }
    let rest = 255 - from[3];
    for (to, from) in to.iter_mut().zip(from) {
        *to = from.saturating_add(times(*to, rest));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        x: 0,
        y: 0,
        w: 4,
        h: 2,
    };

    fn cover(points: &[(f32, f32)]) -> Vec<u8> {
        let mut cover = Cover::new(AREA);
        cover.polygon(points.iter().map(|&(x, y)| Point::new(x, y)));
        cover.finish(false)
    }

    #[test]
    fn covers_parts_of_pixels() {
        let half = cover(&[(0.5, 0.0), (2.0, 0.0), (2.0, 1.5), (0.5, 1.5)]);
        assert_eq!(half, [128, 255, 0, 0, 64, 128, 0, 0]);
    }

    #[test]
    fn shapes_past_the_edges_are_cut() {
        let all = cover(&[(-9.0, -9.0), (99.0, -9.0), (99.0, 99.0), (-9.0, 99.0)]);
        assert_eq!(all, [255; 8]);
        let slanted = cover(&[(-4.0, 0.0), (4.0, 2.0), (-4.0, 2.0)]);
        assert_eq!(slanted[4], 223);
        assert_eq!(slanted[0], 0);
        assert_eq!(cover(&[(5.0, 0.0), (9.0, 0.0), (9.0, 2.0)]), [0; 8]);
        assert_eq!(cover(&[(f32::NAN, 0.0), (1.0, 1.0), (0.0, 2.0)]).len(), 8);
    }

    #[test]
    fn a_slope_covers_its_area() {
        let sum: u32 = cover(&[(0.0, 0.0), (4.0, 0.0), (0.0, 2.0)])
            .iter()
            .map(|&c| u32::from(c))
            .sum();
        assert!((sum as f32 / 255.0 - 4.0).abs() < 0.02);
    }

    #[test]
    fn a_radial_gradient_runs_from_its_focus_to_its_edge() {
        let run = Run::Radial {
            center: Point::new(0.0, 0.0),
            focus: Point::new(0.0, 0.0),
            inner: 0.0,
            radius: 10.0,
        };
        assert_eq!(run.place(Point::new(5.0, 0.0)), Some(0.5));
        assert_eq!(run.place(Point::new(0.0, 20.0)), Some(2.0));
    }
}
