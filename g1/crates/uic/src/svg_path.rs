//! Minimal SVG path parser and signed-area rasterizer for filled icon sets.
//!
//! Uses the same edge signed-area accumulation approach as `g1-ui`'s TrueType rasterizer,
//! supporting `M/m`, `L/l`, `H/h`, `V/v`, `Q/q`, `C/c`, and `Z/z` commands with non-zero or
//! even-odd fill rules.

use g1_ui::{Color, Image};

/// Winding rule used when filling an SVG path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Clone, Copy)]
struct P {
    x: f32,
    y: f32,
}

struct Accumulator {
    width: usize,
    height: usize,
    cells: Vec<f32>,
}

impl Accumulator {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec![0.0; (width + 1) * height],
        }
    }

    fn stride(&self) -> usize {
        self.width + 1
    }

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
        let stride = self.stride();
        let w_f = self.width as f32;
        for y in y_start..y_end {
            let row = y * stride;
            let dy = ((y + 1) as f32).min(p1.y) - (y as f32).max(p0.y);
            let x_next = x + dxdy * dy;
            let d = dy * dir;
            let (x0, x1) = if x < x_next { (x, x_next) } else { (x_next, x) };
            if x1 <= 0.0 {
                self.cells[row] += d;
                x = x_next;
                continue;
            }
            if x0 >= w_f {
                x = x_next;
                continue;
            }
            let cx0 = x0.clamp(0.0, w_f);
            let cx1 = x1.clamp(0.0, w_f);
            if x0 < 0.0 {
                let frac = (0.0 - x0) / (x1 - x0);
                self.cells[row] += d * frac;
            }
            let x0_floor = cx0.floor();
            let x0i = (x0_floor as usize).min(self.width);
            let x1_ceil = cx1.ceil();
            let x1i = (x1_ceil as usize).min(self.width);
            let remain = if x1 > x0 {
                d * ((cx1 - cx0) / (x1 - x0))
            } else {
                d
            };
            if x1i <= x0i + 1 {
                let xmf = (0.5 * (cx0 + cx1) - x0_floor).clamp(0.0, 1.0);
                self.cells[row + x0i] += remain - remain * xmf;
                if x0i + 1 < stride {
                    self.cells[row + x0i + 1] += remain * xmf;
                }
            } else {
                let s = 1.0 / (cx1 - cx0);
                let x0f = cx0 - x0_floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = cx1 - x1_ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                self.cells[row + x0i] += remain * a0;
                if x1i == x0i + 2 {
                    self.cells[row + x0i + 1] += remain * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.cells[row + x0i + 1] += remain * (a1 - a0);
                    for xi in x0i + 2..x1i - 1 {
                        self.cells[row + xi] += remain * s;
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.cells[row + x1i - 1] += remain * (1.0 - a2 - am);
                }
                if x1i < stride {
                    self.cells[row + x1i] += remain * am;
                }
            }
            x = x_next;
        }
    }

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

    fn cubic(&mut self, p0: P, p1: P, p2: P, p3: P) {
        let d1 = (p0.x - 2.0 * p1.x + p2.x).hypot(p0.y - 2.0 * p1.y + p2.y);
        let d2 = (p1.x - 2.0 * p2.x + p3.x).hypot(p1.y - 2.0 * p2.y + p3.y);
        let steps = (2.0 + (24.0 * d1.max(d2)).sqrt()).min(48.0) as u32;
        let mut from = p0;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let mt = 1.0 - t;
            let mt2 = mt * mt;
            let t2 = t * t;
            let to = P {
                x: mt2 * mt * p0.x + 3.0 * mt2 * t * p1.x + 3.0 * mt * t2 * p2.x + t2 * t * p3.x,
                y: mt2 * mt * p0.y + 3.0 * mt2 * t * p1.y + 3.0 * mt * t2 * p2.y + t2 * t * p3.y,
            };
            self.line(from, to);
            from = to;
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_sep(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' | b',' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn next_cmd(&mut self) -> Option<u8> {
        self.skip_sep();
        let &b = self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            self.pos += 1;
            Some(b)
        } else {
            None
        }
    }

    fn has_number(&mut self) -> bool {
        self.skip_sep();
        matches!(
            self.bytes.get(self.pos),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.')
        )
    }

    fn next_number(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'-' | b'+')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
            self.pos += 1;
            saw_digit = true;
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
                saw_digit = true;
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'-' | b'+')) {
                self.pos += 1;
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse::<f32>()
            .ok()
    }
}

fn trace_path(d: &str, scale: f32, acc: &mut Accumulator) {
    let mut parser = Parser::new(d);
    let mut cur = P { x: 0.0, y: 0.0 };
    let mut start = cur;
    let mut cmd = 0u8;

    while parser.pos < parser.bytes.len() {
        if let Some(c) = parser.next_cmd() {
            cmd = c;
        } else if cmd == 0 || (!parser.has_number() && !matches!(cmd, b'Z' | b'z')) {
            break;
        }
        let pt = |x: f32, y: f32| P {
            x: x * scale,
            y: y * scale,
        };
        match cmd {
            b'M' | b'm' => {
                let Some(x) = parser.next_number() else {
                    break;
                };
                let Some(y) = parser.next_number() else {
                    break;
                };
                cur = if cmd == b'm' {
                    P {
                        x: cur.x + x,
                        y: cur.y + y,
                    }
                } else {
                    P { x, y }
                };
                start = cur;
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let Some(x) = parser.next_number() else {
                    break;
                };
                let Some(y) = parser.next_number() else {
                    break;
                };
                let next = if cmd == b'l' {
                    P {
                        x: cur.x + x,
                        y: cur.y + y,
                    }
                } else {
                    P { x, y }
                };
                acc.line(pt(cur.x, cur.y), pt(next.x, next.y));
                cur = next;
            }
            b'H' | b'h' => {
                let Some(x) = parser.next_number() else {
                    break;
                };
                let next = P {
                    x: if cmd == b'h' { cur.x + x } else { x },
                    y: cur.y,
                };
                acc.line(pt(cur.x, cur.y), pt(next.x, next.y));
                cur = next;
            }
            b'V' | b'v' => {
                let Some(y) = parser.next_number() else {
                    break;
                };
                let next = P {
                    x: cur.x,
                    y: if cmd == b'v' { cur.y + y } else { y },
                };
                acc.line(pt(cur.x, cur.y), pt(next.x, next.y));
                cur = next;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    parser.next_number(),
                    parser.next_number(),
                    parser.next_number(),
                    parser.next_number(),
                ) else {
                    break;
                };
                let (p1, p2) = if cmd == b'q' {
                    (
                        P {
                            x: cur.x + x1,
                            y: cur.y + y1,
                        },
                        P {
                            x: cur.x + x2,
                            y: cur.y + y2,
                        },
                    )
                } else {
                    (P { x: x1, y: y1 }, P { x: x2, y: y2 })
                };
                acc.quad(pt(cur.x, cur.y), pt(p1.x, p1.y), pt(p2.x, p2.y));
                cur = p2;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    parser.next_number(),
                    parser.next_number(),
                    parser.next_number(),
                    parser.next_number(),
                    parser.next_number(),
                    parser.next_number(),
                ) else {
                    break;
                };
                let (p1, p2, p3) = if cmd == b'c' {
                    (
                        P {
                            x: cur.x + x1,
                            y: cur.y + y1,
                        },
                        P {
                            x: cur.x + x2,
                            y: cur.y + y2,
                        },
                        P {
                            x: cur.x + x3,
                            y: cur.y + y3,
                        },
                    )
                } else {
                    (P { x: x1, y: y1 }, P { x: x2, y: y2 }, P { x: x3, y: y3 })
                };
                acc.cubic(
                    pt(cur.x, cur.y),
                    pt(p1.x, p1.y),
                    pt(p2.x, p2.y),
                    pt(p3.x, p3.y),
                );
                cur = p3;
            }
            b'Z' | b'z' => {
                acc.line(pt(cur.x, cur.y), pt(start.x, start.y));
                cur = start;
                cmd = 0;
            }
            _ => break,
        }
    }
}

fn pack_rgba(c: Color) -> (u8, u8, u8, u8) {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (ch(c.r), ch(c.g), ch(c.b), ch(c.a))
}

/// Rasterizes a filled SVG path string `d` authored in a `view_box × view_box` coordinate space.
pub(crate) fn rasterize_svg_path(
    d: &str,
    view_box: f32,
    px: u32,
    color: Color,
    rule: FillRule,
) -> Image {
    let (r, g, b, a) = pack_rgba(color);
    if px == 0 || a == 0 {
        return Image::from_rgba(px.max(1), px.max(1), vec![0, 0, 0, 0]);
    }
    let scale = px as f32 / view_box;
    let mut acc = Accumulator::new(px as usize, px as usize);
    trace_path(d, scale, &mut acc);

    let stride = acc.stride();
    let alpha_scale = f32::from(a);
    let mut pixels = vec![0u8; px as usize * px as usize * 4];
    for y in 0..px as usize {
        let mut winding = 0.0f32;
        for x in 0..px as usize {
            winding += acc.cells[y * stride + x];
            let cov = match rule {
                FillRule::NonZero => winding.abs().min(1.0),
                FillRule::EvenOdd => {
                    let m = winding.abs() % 2.0;
                    if m > 1.0 { 2.0 - m } else { m }
                }
            };
            let out_a = (cov * alpha_scale).round() as u8;
            if out_a > 0 {
                let idx = (y * px as usize + x) * 4;
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = out_a;
            }
        }
    }
    Image::from_rgba(px, px, pixels)
}

/// Rasterizes a 1-bit pixel grid (up to 16×16) with crisp nearest-neighbor scaling.
pub(crate) fn rasterize_pixel_grid(grid: &[u16; 12], px: u32, color: Color) -> Image {
    let (r, g, b, a) = pack_rgba(color);
    if px == 0 || a == 0 {
        return Image::from_rgba(px.max(1), px.max(1), vec![0, 0, 0, 0]);
    }
    let mut pixels = vec![0u8; px as usize * px as usize * 4];
    for y in 0..px {
        let gy = ((y as usize * 12) / px as usize).min(11);
        let row = grid[gy];
        for x in 0..px {
            let gx = ((x as usize * 12) / px as usize).min(11);
            if (row >> (11 - gx)) & 1 != 0 {
                let idx = (y as usize * px as usize + x as usize) * 4;
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = a;
            }
        }
    }
    Image::from_rgba(px, px, pixels)
}

/// Rasterizes a 24×24 1-bit bitmap (72 bytes, 3 bytes per row, MSB first) with nearest-neighbor scaling.
pub(crate) fn rasterize_pixel_24(grid: &[u8; 72], px: u32, color: Color) -> Image {
    let (r, g, b, a) = pack_rgba(color);
    if px == 0 || a == 0 {
        return Image::from_rgba(px.max(1), px.max(1), vec![0, 0, 0, 0]);
    }
    let mut pixels = vec![0u8; px as usize * px as usize * 4];
    for y in 0..px {
        let gy = ((y as usize * 24) / px as usize).min(23);
        let row = gy * 3;
        for x in 0..px {
            let gx = ((x as usize * 24) / px as usize).min(23);
            let byte = grid[row + (gx >> 3)];
            if (byte >> (7 - (gx & 7))) & 1 != 0 {
                let idx = (y as usize * px as usize + x as usize) * 4;
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = a;
            }
        }
    }
    Image::from_rgba(px, px, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(img: &Image, x: u32, y: u32) -> u8 {
        let idx = (y as usize * img.width() as usize + x as usize) * 4 + 3;
        img.pixels()[idx]
    }

    #[test]
    fn fills_square_with_hole_using_nonzero_and_evenodd() {
        let d = "M 2 2 H 22 V 22 H 2 Z M 8 8 V 16 H 16 V 8 Z";
        let nonzero = rasterize_svg_path(d, 24.0, 24, Color::WHITE, FillRule::NonZero);
        assert_eq!(alpha_at(&nonzero, 4, 4), 255, "outer ring is filled");
        assert_eq!(alpha_at(&nonzero, 12, 12), 0, "inner hole stays empty");
        assert_eq!(alpha_at(&nonzero, 0, 0), 0, "outside stays empty");

        let same_winding = "M 2 2 H 22 V 22 H 2 Z M 8 8 H 16 V 16 H 8 Z";
        let evenodd = rasterize_svg_path(same_winding, 24.0, 24, Color::WHITE, FillRule::EvenOdd);
        assert_eq!(alpha_at(&evenodd, 4, 4), 255, "outer ring is filled");
        assert_eq!(alpha_at(&evenodd, 12, 12), 0, "even-odd cuts hole");
    }

    #[test]
    fn handles_relative_cubic_and_quadratic_curves() {
        let d = "M 12 2 C 18 2 22 6 22 12 Q 22 22 12 22 c -6 0 -10 -4 -10 -10 q 0 -10 10 -10 z";
        let img = rasterize_svg_path(d, 24.0, 24, Color::WHITE, FillRule::NonZero);
        assert_eq!(alpha_at(&img, 12, 12), 255, "center of curved shape filled");
        assert_eq!(alpha_at(&img, 0, 0), 0, "corner outside shape empty");
    }

    #[test]
    fn pixel_grid_scales_crisply() {
        let plus = [
            0b0000_0000_0000,
            0b0000_0110_0000,
            0b0000_0110_0000,
            0b0000_0110_0000,
            0b0000_0110_0000,
            0b0111_1111_1110,
            0b0111_1111_1110,
            0b0000_0110_0000,
            0b0000_0110_0000,
            0b0000_0110_0000,
            0b0000_0110_0000,
            0b0000_0000_0000,
        ];
        let img = rasterize_pixel_grid(&plus, 24, Color::WHITE);
        assert_eq!(alpha_at(&img, 12, 12), 255);
        assert_eq!(alpha_at(&img, 0, 0), 0);
        // Every pixel is either fully opaque or fully transparent.
        assert!(
            img.pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 0 || p[3] == 255)
        );
    }
}
