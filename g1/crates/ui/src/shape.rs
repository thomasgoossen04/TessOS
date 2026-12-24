//! `Shape`: curve pieces drawn by signed distance, for charts and other line art. A shape packs
//! into the parameters of one instanced quad; the desktop renderer's shader and
//! `SoftwareRenderer` compute the same coverage from them.

use crate::geom::{Point, Rect};

/// Which side of a cut a pixel center lying on it belongs to must not depend on rounding, and
/// centers are at halves of a pixel, so every cut is moved by this much.
const CUT_BIAS: f32 = 0.0137;

/// A shape of `DrawCommand::Shape`, in logical pixels. Neighbouring pieces of one line or fill
/// share each pixel between them without overlap, so translucent colors stay even.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A straight piece of a line with round ends. A cut is the direction of the plane through
    /// that end which divides the pixels with the next piece; zero leaves the end whole.
    /// [`Shape::polyline`] works them out.
    Segment {
        from: Point,
        to: Point,
        width: f32,
        from_cut: Point,
        to_cut: Point,
    },
    /// The part of an area between `x.0` and `x.1`: `top` and `bottom` are its edges at both. The
    /// color's alpha goes from full at `fade.0` to `fade.2` of it at `fade.1`, vertically.
    Slice {
        x: (f32, f32),
        top: (f32, f32),
        bottom: (f32, f32),
        fade: (f32, f32, f32),
    },
    /// A ring sector from angle `start` to `end` in radians, clockwise from the right. `inner` 0
    /// makes a pie slice, a full turn a ring or a disc. `gap` is the width left free between two
    /// sectors that meet.
    Sector {
        center: Point,
        inner: f32,
        outer: f32,
        start: f32,
        end: f32,
        gap: f32,
        corner_radius: f32,
    },
    /// The triangle from `apex` to the edge `from`-`to`, in clockwise order. Only that edge is
    /// anti-aliased; the other two meet the neighbouring triangles of a polygon.
    Fan { apex: Point, from: Point, to: Point },
}

fn sub(a: Point, b: Point) -> Point {
    Point::new(a.x - b.x, a.y - b.y)
}

fn dot(a: Point, b: Point) -> f32 {
    a.x * b.x + a.y * b.y
}

fn cross(a: Point, b: Point) -> f32 {
    a.x * b.y - a.y * b.x
}

fn unit(p: Point) -> Point {
    let length = p.x.hypot(p.y);
    if length > 1e-6 {
        Point::new(p.x / length, p.y / length)
    } else {
        Point::default()
    }
}

impl Shape {
    /// The pieces of a line through `points`, with round joins and ends. Neighbours are cut along
    /// the bisector of their directions, or across the line where it turns right back.
    pub fn polyline(points: &[Point], width: f32) -> Vec<Shape> {
        let mut path: Vec<Point> = Vec::with_capacity(points.len());
        for &p in points {
            if path
                .last()
                .is_none_or(|&last| (p.x - last.x).hypot(p.y - last.y) > 1e-3)
            {
                path.push(p);
            }
        }
        let cut = |i: usize| {
            if i == 0 || i + 1 >= path.len() {
                return Point::default();
            }
            let (a, b) = (
                unit(sub(path[i], path[i - 1])),
                unit(sub(path[i + 1], path[i])),
            );
            let sum = Point::new(a.x + b.x, a.y + b.y);
            if sum.x.hypot(sum.y) < 1e-3 {
                a
            } else {
                unit(sum)
            }
        };
        (1..path.len())
            .map(|i| Shape::Segment {
                from: path[i - 1],
                to: path[i],
                width,
                from_cut: cut(i - 1),
                to_cut: cut(i),
            })
            .collect()
    }

    /// A filled disc.
    pub fn disc(center: Point, radius: f32) -> Shape {
        Shape::Sector {
            center,
            inner: 0.0,
            outer: radius,
            start: 0.0,
            end: std::f32::consts::TAU,
            gap: 0.0,
            corner_radius: 0.0,
        }
    }

    /// The shape moved by `by`.
    pub(crate) fn moved(self, by: Point) -> Shape {
        let at = |p: Point| Point::new(p.x + by.x, p.y + by.y);
        match self {
            Shape::Segment {
                from,
                to,
                width,
                from_cut,
                to_cut,
            } => Shape::Segment {
                from: at(from),
                to: at(to),
                width,
                from_cut,
                to_cut,
            },
            Shape::Slice {
                x,
                top,
                bottom,
                fade,
            } => Shape::Slice {
                x: (x.0 + by.x, x.1 + by.x),
                top: (top.0 + by.y, top.1 + by.y),
                bottom: (bottom.0 + by.y, bottom.1 + by.y),
                fade: (fade.0 + by.y, fade.1 + by.y, fade.2),
            },
            Shape::Sector {
                center,
                inner,
                outer,
                start,
                end,
                gap,
                corner_radius,
            } => Shape::Sector {
                center: at(center),
                inner,
                outer,
                start,
                end,
                gap,
                corner_radius,
            },
            Shape::Fan { apex, from, to } => Shape::Fan {
                apex: at(apex),
                from: at(from),
                to: at(to),
            },
        }
    }

    /// The shape at `s` target pixels per logical pixel. A line thinner than a pixel keeps that
    /// width and fades instead of breaking up, a slice's fade becomes `b[0] + b[1] * y`, and a
    /// disc is a ring that reaches past its center.
    pub(crate) fn pack(&self, s: f32) -> Packed {
        let around = |points: &[Point], by: f32| {
            let (mut min, mut max) = (points[0], points[0]);
            for p in points {
                min = Point::new(min.x.min(p.x), min.y.min(p.y));
                max = Point::new(max.x.max(p.x), max.y.max(p.y));
            }
            Rect::new(
                min.x * s,
                min.y * s,
                (max.x - min.x) * s,
                (max.y - min.y) * s,
            )
            .outset(by)
        };
        match *self {
            Shape::Segment {
                from,
                to,
                width,
                from_cut,
                to_cut,
            } => {
                let half = (width * s * 0.5).max(0.5);
                Packed {
                    kind: SEGMENT,
                    rect: around(&[from, to], half + 1.0),
                    a: [from.x * s, from.y * s, to.x * s, to.y * s],
                    b: [from_cut.x, from_cut.y],
                    c: [half, to_cut.x, to_cut.y],
                    alpha: (width * s).min(1.0),
                }
            }
            Shape::Slice {
                x,
                top,
                bottom,
                fade,
            } => {
                let corners = [
                    Point::new(x.0, top.0.min(bottom.0)),
                    Point::new(x.1, top.1.min(bottom.1)),
                    Point::new(x.0, top.0.max(bottom.0)),
                    Point::new(x.1, top.1.max(bottom.1)),
                ];
                let span = (fade.1 - fade.0) * s;
                let slope = if span.abs() > 1e-3 {
                    (fade.2 - 1.0) / span
                } else {
                    0.0
                };
                Packed {
                    kind: SLICE,
                    rect: around(&corners, 1.0),
                    a: [top.0 * s, top.1 * s, bottom.0 * s, bottom.1 * s],
                    b: [1.0 - slope * fade.0 * s, slope],
                    c: [x.0 * s, x.1 * s, fade.2],
                    alpha: 1.0,
                }
            }
            Shape::Sector {
                center,
                inner,
                outer,
                start,
                end,
                gap,
                corner_radius,
            } => {
                let sweep = (end - start).clamp(0.0, std::f32::consts::TAU);
                let (mid, half) = (start + sweep * 0.5, sweep * 0.5);
                let full = sweep >= std::f32::consts::TAU - 1e-4;
                Packed {
                    kind: SECTOR,
                    rect: around(&[center], outer * s + 1.0),
                    a: [mid.cos(), mid.sin(), half.cos(), half.sin()],
                    b: [corner_radius * s, 0.0],
                    c: [
                        if inner > 0.0 { inner * s } else { -outer * s },
                        outer * s,
                        if full { -1.0 } else { gap * s * 0.5 },
                    ],
                    alpha: if sweep > 0.0 { 1.0 } else { 0.0 },
                }
            }
            Shape::Fan { apex, from, to } => Packed {
                kind: FAN,
                rect: around(&[apex, from, to], 1.0),
                a: [from.x * s, from.y * s, to.x * s, to.y * s],
                b: [apex.x * s, apex.y * s],
                c: [0.0; 3],
                alpha: 1.0,
            },
        }
    }
}

pub(crate) const SEGMENT: f32 = 5.0;
pub(crate) const SLICE: f32 = 6.0;
pub(crate) const SECTOR: f32 = 7.0;
pub(crate) const FAN: f32 = 8.0;

/// A shape in target pixels, as the shader takes it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Packed {
    pub(crate) kind: f32,
    pub(crate) rect: Rect,
    pub(crate) a: [f32; 4],
    pub(crate) b: [f32; 2],
    /// A sector's `c[2]` is half its gap, or below zero for a full turn, which has no straight edges.
    pub(crate) c: [f32; 3],
    /// Goes into the color.
    pub(crate) alpha: f32,
}

impl Packed {
    /// How much of the pixel centered on `(x, y)` the shape covers, times its fade. The shader's
    /// `drawn` is the same function.
    pub(crate) fn coverage(&self, x: f32, y: f32) -> f32 {
        let p = Point::new(x, y);
        let (a, b, c) = (self.a, self.b, self.c);
        let covered = |d: f32| (0.5 - d).clamp(0.0, 1.0);
        if self.kind == SEGMENT {
            let (from, to) = (Point::new(a[0], a[1]), Point::new(a[2], a[3]));
            let (from_cut, to_cut) = (Point::new(b[0], b[1]), Point::new(c[1], c[2]));
            let (pa, pb) = (sub(p, from), sub(p, to));
            if dot(pa, from_cut) < CUT_BIAS && dot(from_cut, from_cut) > 0.5 {
                return 0.0;
            }
            if dot(pb, to_cut) >= CUT_BIAS && dot(to_cut, to_cut) > 0.5 {
                return 0.0;
            }
            let along = sub(to, from);
            let t = (dot(pa, along) / dot(along, along).max(1e-6)).clamp(0.0, 1.0);
            return covered((pa.x - along.x * t).hypot(pa.y - along.y * t) - c[0]);
        }
        if self.kind == SLICE {
            if x < c[0] + CUT_BIAS || x >= c[1] + CUT_BIAS {
                return 0.0;
            }
            let width = c[1] - c[0];
            let t = (x - c[0]) / width;
            let mut top = a[0] + (a[1] - a[0]) * t;
            let mut bottom = a[2] + (a[3] - a[2]) * t;
            let mut top_slope = (a[1] - a[0]) / width;
            let mut bottom_slope = (a[3] - a[2]) / width;
            if top > bottom {
                std::mem::swap(&mut top, &mut bottom);
                std::mem::swap(&mut top_slope, &mut bottom_slope);
            }
            let above = (top - y) / (1.0 + top_slope * top_slope).sqrt();
            let below = (y - bottom) / (1.0 + bottom_slope * bottom_slope).sqrt();
            let fade = (b[0] + b[1] * y).clamp(c[2].min(1.0), c[2].max(1.0));
            return (covered(above) + covered(below) - 1.0).max(0.0) * fade;
        }
        if self.kind == SECTOR {
            let center = Point::new(
                self.rect.x + self.rect.width * 0.5,
                self.rect.y + self.rect.height * 0.5,
            );
            let local = sub(p, center);
            let r = local.x.hypot(local.y);
            let ring = (r - (c[0] + c[1]) * 0.5).abs() - (c[1] - c[0]) * 0.5;
            if c[2] < 0.0 {
                return covered(ring);
            }
            let mid = Point::new(a[0], a[1]);
            let q = Point::new(dot(local, mid), cross(mid, local).abs());
            let mut edge = q.y * a[2] - q.x * a[3];
            if q.x * a[2] + q.y * a[3] < 0.0 {
                edge = if edge > 0.0 { r } else { -r };
            }
            let k = b[0];
            let (dx, dy) = (ring + k, edge + c[2] + k);
            return covered(dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - k);
        }
        let (from, to, apex) = (
            Point::new(a[0], a[1]),
            Point::new(a[2], a[3]),
            Point::new(b[0], b[1]),
        );
        let local = sub(p, apex);
        if cross(sub(from, apex), local) < 0.5 || cross(sub(to, apex), local) >= 0.5 {
            return 0.0;
        }
        let edge = unit(sub(to, from));
        covered(-cross(edge, sub(p, from)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(shapes: &[Shape], x: f32, y: f32) -> f32 {
        shapes.iter().map(|s| s.pack(1.0).coverage(x, y)).sum()
    }

    #[test]
    fn pieces_of_a_line_never_overlap() {
        let points = [
            Point::new(2.5, 10.5),
            Point::new(9.5, 10.5),
            Point::new(14.5, 4.0),
            Point::new(20.5, 16.0),
            Point::new(28.0, 16.0),
        ];
        let line = Shape::polyline(&points, 3.0);
        assert_eq!(line.len(), 4);
        for y in 0..24 {
            for x in 0..32 {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                assert!(total(&line, x, y) <= 1.0 + 1e-4, "{x} {y}");
            }
        }
        for x in 3..9 {
            assert_eq!(total(&line, x as f32 + 0.5, 10.5), 1.0, "{x}");
        }
    }

    #[test]
    fn slices_and_fans_tile_without_seams() {
        let slices: Vec<Shape> = (0..4)
            .map(|i| Shape::Slice {
                x: (i as f32 * 5.5, (i + 1) as f32 * 5.5),
                top: (4.0, 4.0),
                bottom: (20.0, 20.0),
                fade: (4.0, 20.0, 1.0),
            })
            .collect();
        for x in 1..21 {
            assert!((total(&slices, x as f32 + 0.5, 12.5) - 1.0).abs() < 1e-5);
        }
        let square = [(4.5, 4.5), (20.5, 4.5), (20.5, 20.5), (4.5, 20.5)];
        let square = square.map(|(x, y)| Point::new(x, y));
        let fan: Vec<Shape> = (0..4)
            .map(|i| Shape::Fan {
                apex: Point::new(12.5, 12.5),
                from: square[i],
                to: square[(i + 1) % 4],
            })
            .collect();
        for y in 6..19 {
            for x in 6..19 {
                let sum = total(&fan, x as f32 + 0.5, y as f32 + 0.5);
                assert!(
                    (sum - 1.0).abs() < 1e-4 || (x, y) == (12, 12),
                    "{x} {y} {sum}"
                );
            }
        }
    }

    #[test]
    fn sectors_cover_their_angles() {
        let at = |start: f32, end: f32, inner: f32| Shape::Sector {
            center: Point::new(16.0, 16.0),
            inner,
            outer: 12.0,
            start,
            end,
            gap: 0.0,
            corner_radius: 0.0,
        };
        use std::f32::consts::{PI, TAU};
        let quarter = [at(0.0, PI * 0.5, 0.0)];
        assert_eq!(total(&quarter, 20.5, 20.5), 1.0);
        assert_eq!(total(&quarter, 11.5, 20.5), 0.0);
        let most = [at(0.2, TAU - 0.2, 0.0)];
        assert_eq!(total(&most, 7.5, 16.5), 1.0);
        assert_eq!(total(&most, 25.5, 16.0), 0.0);
        let ring = [at(0.0, TAU, 6.0)];
        assert_eq!(total(&ring, 16.5, 16.5), 0.0);
        assert_eq!(total(&ring, 25.5, 16.5), 1.0);
        assert_eq!(
            total(&[Shape::disc(Point::new(16.0, 16.0), 5.0)], 16.5, 16.5),
            1.0
        );
    }
}
