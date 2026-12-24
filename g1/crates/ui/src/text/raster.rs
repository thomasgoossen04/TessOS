//! Turns glyph outlines into coverage bitmaps. Every edge adds its signed area to the cells it
//! crosses; a running sum along each row then gives the coverage of every pixel (the approach of
//! font-rs). Quadratic curves are flattened into lines first.

use super::ttf::{Face, Outline, OutlinePoint};

/// A rasterized glyph. `left` is the bitmap's offset right of the pen and `top` its offset above
/// the baseline, in pixels.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlyphBitmap {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) pixels: Vec<u8>,
}

#[derive(Clone, Copy)]
pub(super) struct P {
    pub(super) x: f32,
    pub(super) y: f32,
}

/// Is given the start of a line or curve, the control point of a curve, and the end.
type Emit<'a> = dyn FnMut(P, Option<P>, P) + 'a;

struct Accumulator {
    width: usize,
    height: usize,
    cells: Vec<f32>,
}

impl Accumulator {
    fn line(&mut self, p0: P, p1: P) {
        if (p0.y - p1.y).abs() <= f32::EPSILON {
            return;
        }
        let (dir, p0, p1) = if p0.y < p1.y {
            (1.0, p0, p1)
        } else {
            (-1.0, p1, p0)
        };
        let dxdy = (p1.x - p0.x) / (p1.y - p0.y);
        let mut x = p0.x;
        if p0.y < 0.0 {
            x -= p0.y * dxdy;
        }
        let y_start = p0.y.max(0.0) as usize;
        let y_end = self.height.min(p1.y.ceil() as usize);
        for y in y_start..y_end {
            let row = y * self.width;
            let dy = ((y + 1) as f32).min(p1.y) - (y as f32).max(p0.y);
            let x_next = x + dxdy * dy;
            let d = dy * dir;
            let (x0, x1) = if x < x_next { (x, x_next) } else { (x_next, x) };
            let x0_floor = x0.floor();
            let x0i = x0_floor as usize;
            let x1_ceil = x1.ceil();
            let x1i = x1_ceil as usize;
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (x + x_next) - x0_floor;
                self.cells[row + x0i] += d - d * xmf;
                self.cells[row + x0i + 1] += d * xmf;
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0_floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = x1 - x1_ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                self.cells[row + x0i] += d * a0;
                if x1i == x0i + 2 {
                    self.cells[row + x0i + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.cells[row + x0i + 1] += d * (a1 - a0);
                    for xi in x0i + 2..x1i - 1 {
                        self.cells[row + xi] += d * s;
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.cells[row + x1i - 1] += d * (1.0 - a2 - am);
                }
                self.cells[row + x1i] += d * am;
            }
            x = x_next;
        }
    }

    /// Target a maximum chord error of 1/64 pixel, capped at 32 segments.
    fn quad(&mut self, p0: P, p1: P, p2: P) {
        let ddx = p0.x - 2.0 * p1.x + p2.x;
        let ddy = p0.y - 2.0 * p1.y + p2.y;
        let steps = (1.0 + (16.0 * (ddx * ddx + ddy * ddy).sqrt()).sqrt()).min(32.0) as u32;
        let mut from = p0;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let mt = 1.0 - t;
            let to = P {
                x: mt * mt * p0.x + 2.0 * mt * t * p1.x + t * t * p2.x,
                y: mt * mt * p0.y + 2.0 * mt * t * p1.y + t * t * p2.y,
            };
            self.line(from, to);
            from = to;
        }
    }
}

/// Fits small letters to pixel rows while preserving their widths and curved overshoots.
pub(crate) fn hint_vertical(outline: &mut Outline, face: &Face, px: f32) {
    if !(8.0..24.0).contains(&px) || outline.points.is_empty() {
        return;
    }
    let (Some(x_height), Some(cap)) = (face.glyph_top('x'), face.glyph_top('H')) else {
        return;
    };
    let scale = px / face.units_per_em;
    if x_height * scale < 3.0 || (cap - x_height) * scale < 1.0 {
        return;
    }
    let strength = ((24.0 - px) / 6.0).min(1.0);
    let shift = |height: f32| {
        let y = height * scale;
        (y.round() - y) * strength / scale
    };
    let near = |height: f32| {
        outline
            .points
            .iter()
            .any(|p| p.on_curve && (p.y - height).abs() <= face.units_per_em * 0.02)
    };
    let lowercase = near(x_height);
    let uppercase = near(cap);
    if !lowercase && !uppercase {
        return;
    }
    let base = if lowercase { x_height } else { cap };
    let delta = shift(base);
    let upper_delta = if uppercase { shift(cap) } else { delta };
    for p in &mut outline.points {
        if p.y <= 0.0 {
            continue;
        }
        if p.y <= base {
            p.y += delta * (p.y / base);
        } else if lowercase && uppercase && p.y < cap {
            p.y += delta + (upper_delta - delta) * ((p.y - base) / (cap - base));
        } else {
            p.y += upper_delta;
        }
    }
}

/// Rasterizes `outline` scaled by `scale` (pixels per font unit), with a one-pixel empty border.
pub(crate) fn rasterize(outline: &Outline, scale: f32, offset_x: f32) -> GlyphBitmap {
    if outline.points.is_empty() {
        return GlyphBitmap::default();
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &outline.points {
        let (x, y) = (p.x * scale + offset_x, -p.y * scale);
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let left = min_x.floor() as i32 - 1;
    let top_y = min_y.floor() as i32 - 1;
    let width = (max_x.ceil() as i32 - left + 1).max(1) as usize;
    let height = (max_y.ceil() as i32 - top_y + 1).max(1) as usize;
    let mut acc = Accumulator {
        width,
        height,
        cells: vec![0.0; width * height + 2],
    };
    let to_pixels = |p: &OutlinePoint| P {
        x: p.x * scale + offset_x - left as f32,
        y: -p.y * scale - top_y as f32,
    };
    curves(
        outline,
        &to_pixels,
        &mut |from, control, to| match control {
            Some(control) => acc.quad(from, control, to),
            None => acc.line(from, to),
        },
    );
    let mut pixels = Vec::with_capacity(width * height);
    let mut sum = 0.0f32;
    for cell in &acc.cells[..width * height] {
        sum += cell;
        pixels.push((sum.abs().min(1.0) * 255.0 + 0.5) as u8);
    }
    GlyphBitmap {
        width: width as u32,
        height: height as u32,
        left,
        top: -top_y,
        pixels,
    }
}

/// The lines and curves of every contour of `outline`, each contour closed.
pub(super) fn curves(outline: &Outline, place: &dyn Fn(&OutlinePoint) -> P, emit: &mut Emit) {
    let mut start = 0;
    for &end in &outline.ends {
        if end > start + 1 && end <= outline.points.len() {
            contour(&outline.points[start..end], place, emit);
        }
        start = end;
    }
}

/// Walks one closed contour, inserting the on-curve point TrueType implies between two off-curve
/// points.
fn contour(points: &[OutlinePoint], place: &dyn Fn(&OutlinePoint) -> P, emit: &mut Emit) {
    let n = points.len();
    let mut expanded: Vec<(P, bool)> = Vec::with_capacity(n * 2);
    for i in 0..n {
        let current = &points[i];
        let next = &points[(i + 1) % n];
        let p = place(current);
        expanded.push((p, current.on_curve));
        if !current.on_curve && !next.on_curve {
            let q = place(next);
            expanded.push((
                P {
                    x: 0.5 * (p.x + q.x),
                    y: 0.5 * (p.y + q.y),
                },
                true,
            ));
        }
    }
    let Some(first_on) = expanded.iter().position(|&(_, on)| on) else {
        return;
    };
    expanded.rotate_left(first_on);
    let m = expanded.len();
    let mut pen = expanded[0].0;
    let mut j = 1;
    while j <= m {
        let (p, on) = expanded[j % m];
        if on {
            emit(pen, None, p);
            pen = p;
            j += 1;
        } else {
            let end = expanded[(j + 1) % m].0;
            emit(pen, Some(p), end);
            pen = end;
            j += 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f32) -> Outline {
        let corner = |x, y| OutlinePoint {
            x,
            y,
            on_curve: true,
        };
        Outline {
            points: vec![
                corner(0.0, 0.0),
                corner(0.0, size),
                corner(size, size),
                corner(size, 0.0),
            ],
            ends: vec![4],
        }
    }

    #[test]
    fn a_pixel_aligned_square_is_fully_covered_inside_and_empty_outside() {
        let bitmap = rasterize(&square(4.0), 1.0, 0.0);
        assert_eq!((bitmap.width, bitmap.height), (6, 6));
        assert_eq!((bitmap.left, bitmap.top), (-1, 5));
        let at = |x: u32, y: u32| bitmap.pixels[(y * bitmap.width + x) as usize];
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(1, 1), 255);
        assert_eq!(at(4, 4), 255);
        assert_eq!(at(5, 5), 0);
        let covered = bitmap.pixels.iter().filter(|&&p| p == 255).count();
        assert_eq!(covered, 16);
    }

    #[test]
    fn half_covered_pixels_are_half_grey() {
        let bitmap = rasterize(&square(1.5), 1.0, 0.0);
        let at = |x: u32, y: u32| bitmap.pixels[(y * bitmap.width + x) as usize];
        assert_eq!(at(1, 2), 255);
        assert!((at(2, 2) as i32 - 128).abs() <= 1, "got {}", at(2, 2));
    }

    #[test]
    fn fractional_pen_moves_coverage_without_blurring_the_interior() {
        let bitmap = rasterize(&square(2.0), 1.0, 0.25);
        assert_eq!(bitmap.width, 5);
        assert_eq!(&bitmap.pixels[5..10], &[0, 191, 255, 64, 0]);
    }

    #[test]
    fn small_quadratic_arch_preserves_its_area() {
        let mut arch = square(2.0);
        arch.points[1].x = 1.0;
        arch.points[1].on_curve = false;
        arch.points.remove(2);
        arch.ends[0] = 3;
        let bitmap = rasterize(&arch, 1.0, 0.0);
        let area = bitmap.pixels.iter().map(|&p| f32::from(p)).sum::<f32>() / 255.0;
        assert!((area - 4.0 / 3.0).abs() < 0.025);
    }

    #[test]
    fn small_round_letters_concentrate_the_top_stroke_in_one_row() {
        let face = crate::text::face(crate::Font::REGULAR);
        let mut outline = Outline::default();
        face.outline(face.glyph_index('o'), &mut outline);
        let peak = |outline: &Outline| {
            let bitmap = rasterize(outline, 12.0 / face.units_per_em, 0.0);
            let center = bitmap.width as usize / 2;
            bitmap
                .pixels
                .chunks_exact(bitmap.width as usize)
                .take(4)
                .map(|row| row[center])
                .max()
                .expect("visible glyph")
        };
        let before = peak(&outline);
        hint_vertical(&mut outline, face, 12.0);
        let after = peak(&outline);
        assert!(after > before && after > 225);
    }

    #[test]
    fn hinting_preserves_widths_descenders_and_large_outlines() {
        let face = crate::text::face(crate::Font::REGULAR);
        let mut outline = Outline::default();
        face.outline(face.glyph_index('g'), &mut outline);
        let original = outline.points.clone();
        hint_vertical(&mut outline, face, 24.0);
        assert_eq!(outline.points, original);
        hint_vertical(&mut outline, face, 14.0);
        assert_ne!(outline.points, original);
        for (point, before) in outline.points.iter().zip(original) {
            assert_eq!(point.x, before.x);
            if before.y <= 0.0 {
                assert_eq!(point.y, before.y);
            }
        }
    }

    #[test]
    fn rasterizes_a_real_glyph() {
        let face = super::super::ttf::Face::parse(include_bytes!("../../assets/Inter-Regular.ttf"))
            .expect("Inter parses");
        let mut outline = Outline::default();
        face.outline(face.glyph_index('O'), &mut outline);
        let bitmap = rasterize(&outline, 16.0 / face.units_per_em, 0.0);
        assert!(bitmap.width > 8 && bitmap.height > 10);
        let center = bitmap.pixels[(bitmap.height / 2 * bitmap.width + bitmap.width / 2) as usize];
        assert_eq!(center, 0, "the inside of an O is empty");
        assert!(bitmap.pixels.contains(&255));
    }
}
