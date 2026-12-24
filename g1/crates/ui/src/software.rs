//! `SoftwareRenderer`: draws a `DrawList` on the CPU, with the same shapes and edge math as the
//! desktop renderer's shaders. See `docs/ui/frames.md`.

use g1_core::parallel_chunks_mut;

use crate::color::Color;
use crate::desktop::atlas::{Atlas, GlyphKey};
use crate::geom::Rect;
use crate::image::Image;
use crate::paint::{DrawCommand, DrawList};
use crate::shader::{self, Shader, ShaderParams, SoftwareShader};

/// Static shader fills kept between frames.
const CACHED_SHADERS: usize = 8;
/// Backdrop blurs kept between frames.
const CACHED_BLURS: usize = 4;

/// Draws frames into a pixel buffer, without a GPU.
pub struct SoftwareRenderer {
    atlas: Atlas,
    /// Shader fills by everything that decides their pixels, latest used last.
    fills: Vec<(FillKey, Fill)>,
    /// Blurs with the pixels they were made from, latest used last.
    blurs: Vec<Blurred>,
    /// A quarter-size copy of the target, for backdrop blurs.
    quarter: Vec<[f32; 3]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FillKey {
    shader: Shader,
    params: [u8; 80],
}

impl Default for SoftwareRenderer {
    fn default() -> SoftwareRenderer {
        SoftwareRenderer::new()
    }
}

/// What a shader draws over its rectangle, row by row.
enum Fill {
    /// Every pixel covers what is under it, so rows are copied.
    Opaque(Vec<u32>),
    Translucent(Vec<[f32; 4]>),
}

/// A backdrop blur: what decides its shape, the pixels it read and the pixels it left.
struct Blurred {
    key: [u32; 19],
    source: Vec<u32>,
    result: Vec<u32>,
}

/// A target and the rounded clip in force: `0x00RRGGBB` pixels, row by row from the top left.
struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
    height: usize,
    /// Rectangle and radius in target pixels; a radius of 0 cuts nothing.
    round: (Rect, f32),
}

/// The pixels of a `Canvas` whose centers lie in `rect` and `clip`.
#[derive(Clone, Copy)]
struct Span {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

fn unpack(p: u32) -> [f32; 3] {
    let channel = |shift: u32| f32::from((p >> shift) as u8) / 255.0;
    [channel(16), channel(8), channel(0)]
}

fn pack(c: [f32; 3]) -> u32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2])
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Signed distance from `(x, y)`, relative to the center, to a rounded box of half size `half`.
fn rounded(x: f32, y: f32, half: (f32, f32), r: f32) -> f32 {
    let (qx, qy) = (x.abs() - half.0 + r, y.abs() - half.1 + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// The pixel columns or rows whose centers lie in `from..to`, within `0..limit`.
fn pixels_in(from: f32, to: f32, limit: usize) -> (usize, usize) {
    let at = |v: f32| ((v - 0.5).ceil().max(0.0) as usize).min(limit);
    let start = at(from);
    (start, at(to).max(start))
}

impl Canvas<'_> {
    fn span(&self, rect: Rect, clip: Rect) -> Span {
        let area = rect.intersect(clip);
        let (x0, x1) = pixels_in(area.x, area.right(), self.width);
        let (y0, y1) = pixels_in(area.y, area.bottom(), self.height);
        Span { x0, x1, y0, y1 }
    }

    /// The pixels of `span`, row by row.
    fn copy_of(&self, span: Span) -> Vec<u32> {
        (span.y0..span.y1)
            .flat_map(|y| &self.pixels[y * self.width..][span.x0..span.x1])
            .copied()
            .collect()
    }

    fn holds(&self, span: Span, pixels: &[u32]) -> bool {
        pixels.len() == (span.x1 - span.x0) * (span.y1 - span.y0)
            && (span.y0..span.y1)
                .zip(pixels.chunks_exact((span.x1 - span.x0).max(1)))
                .all(|(y, row)| self.pixels[y * self.width..][span.x0..span.x1] == *row)
    }

    fn put(&mut self, span: Span, pixels: &[u32]) {
        let rows = pixels.chunks_exact((span.x1 - span.x0).max(1));
        for (y, row) in (span.y0..span.y1).zip(rows) {
            self.pixels[y * self.width..][span.x0..span.x1].copy_from_slice(row);
        }
    }

    /// How much of the pixel at `(x, y)` the rounded clip leaves.
    fn kept(&self, x: f32, y: f32) -> f32 {
        let (rect, r) = self.round;
        if r <= 0.0 {
            return 1.0;
        }
        let half = (rect.width * 0.5, rect.height * 0.5);
        let d = rounded(x - rect.x - half.0, y - rect.y - half.1, half, r);
        (0.5 - d).clamp(0.0, 1.0)
    }

    fn blend(&mut self, x: usize, y: usize, color: [f32; 3], alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let pixel = &mut self.pixels[y * self.width + x];
        if alpha >= 1.0 {
            *pixel = pack(color);
        } else {
            let under = unpack(*pixel);
            *pixel = pack(std::array::from_fn(|i| mix(under[i], color[i], alpha)));
        }
    }

    /// Visits `span`, blending `shade(center)` into each pixel. Pixels inside `solid`, in every
    /// case, take `fill` instead, which saves evaluating a shape's interior.
    fn shade(
        &mut self,
        span: Span,
        solid: Rect,
        fill: ([f32; 3], f32),
        mut shade: impl FnMut(f32, f32) -> ([f32; 3], f32),
    ) {
        let solid = if self.round.1 > 0.0 {
            Rect::default()
        } else {
            solid
        };
        let (sx0, sx1) = pixels_in(solid.x, solid.right(), self.width);
        let (sy0, sy1) = pixels_in(solid.y, solid.bottom(), self.height);
        for y in span.y0..span.y1 {
            let cy = y as f32 + 0.5;
            let (from, to) = if (sy0..sy1).contains(&y) && !solid.is_empty() {
                (sx0.clamp(span.x0, span.x1), sx1.clamp(span.x0, span.x1))
            } else {
                (span.x1, span.x1)
            };
            for x in (span.x0..from).chain(to.max(from)..span.x1) {
                let cx = x as f32 + 0.5;
                let (color, alpha) = shade(cx, cy);
                let alpha = alpha * self.kept(cx, cy);
                self.blend(x, y, color, alpha);
            }
            let (color, alpha) = fill;
            if from < to && alpha >= 1.0 {
                let start = y * self.width;
                self.pixels[start + from..start + to].fill(pack(color));
            } else if alpha > 0.0 {
                for x in from..to {
                    self.blend(x, y, color, alpha);
                }
            }
        }
    }

    fn rect(&mut self, rect: Rect, clip: Rect, color: Color, radius: f32, border: (f32, Color)) {
        let half = (rect.width * 0.5, rect.height * 0.5);
        let (cx, cy) = (rect.x + half.0, rect.y + half.1);
        let (width, edge) = border;
        let inner = (half.0 - width, half.1 - width);
        let fill = [color.r, color.g, color.b];
        let solid = rect.inset(crate::geom::Edges::all(radius.max(width) + 1.0));
        let span = self.span(rect, clip);
        self.shade(span, solid, (fill, color.a), |x, y| {
            let coverage = (0.5 - rounded(x - cx, y - cy, half, radius)).clamp(0.0, 1.0);
            if width <= 0.0 {
                return (fill, color.a * coverage);
            }
            let d = rounded(x - cx, y - cy, inner, (radius - width).max(0.0));
            let over = edge.a * (1.0 - (0.5 - d).clamp(0.0, 1.0));
            let below = color.a * (1.0 - over);
            let alpha = over + below;
            if alpha <= 0.0 {
                return (fill, 0.0);
            }
            let edge = [edge.r, edge.g, edge.b];
            let mixed = std::array::from_fn(|i| (edge[i] * over + fill[i] * below) / alpha);
            (mixed, alpha * coverage)
        });
    }

    fn shadow(&mut self, rect: Rect, clip: Rect, color: Color, radius: f32, blur: f32) {
        let half = (rect.width * 0.5, rect.height * 0.5);
        let (cx, cy) = (rect.x + half.0, rect.y + half.1);
        let soft = blur.max(0.5);
        let rgb = [color.r, color.g, color.b];
        let span = self.span(rect.outset(blur * 1.5 + 1.0), clip);
        let solid = rect.inset(crate::geom::Edges::all(radius + soft + 1.0));
        self.shade(span, solid, (rgb, color.a), |x, y| {
            let d = rounded(x - cx, y - cy, half, radius);
            (rgb, color.a * (1.0 - smoothstep(-soft, soft, d)))
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn inset_shadow(
        &mut self,
        rect: Rect,
        clip: Rect,
        color: Color,
        radius: f32,
        offset: (f32, f32),
        blur: f32,
        spread: f32,
    ) {
        let half = (rect.width * 0.5, rect.height * 0.5);
        let (cx, cy) = (rect.x + half.0, rect.y + half.1);
        let soft = (blur * 0.6).max(0.5);
        let hole = (half.0 - spread, half.1 - spread);
        let rgb = [color.r, color.g, color.b];
        let span = self.span(rect, clip);
        // The middle of the hole, where nothing is drawn.
        let mut empty = rect.inset(crate::geom::Edges::all(spread + radius + soft + 1.0));
        empty.x += offset.0;
        empty.y += offset.1;
        self.shade(span, empty, (rgb, 0.0), |x, y| {
            let inside = (0.5 - rounded(x - cx, y - cy, half, radius)).clamp(0.0, 1.0);
            let d = rounded(
                x - cx - offset.0,
                y - cy - offset.1,
                hole,
                (radius - spread).max(0.0),
            );
            (rgb, color.a * smoothstep(-soft, soft, d) * inside)
        });
    }

    fn image(&mut self, image: &Image, rect: Rect, clip: Rect, radius: f32, opacity: f32) {
        let (width, height) = (image.width() as usize, image.height() as usize);
        if width == 0 || height == 0 || rect.is_empty() {
            return;
        }
        let half = (rect.width * 0.5, rect.height * 0.5);
        let (cx, cy) = (rect.x + half.0, rect.y + half.1);
        let span = self.span(rect, clip);
        let texel = |x: usize, y: usize| {
            let at = (y * width + x) * 4;
            let p = &image.pixels()[at..at + 4];
            [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0)
        };
        self.shade(span, Rect::default(), ([0.0; 3], 0.0), |x, y| {
            let u = ((x - rect.x) / rect.width * width as f32 - 0.5).max(0.0);
            let v = ((y - rect.y) / rect.height * height as f32 - 0.5).max(0.0);
            let (x0, y0) = ((u as usize).min(width - 1), (v as usize).min(height - 1));
            let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
            let (fx, fy) = (u.fract(), v.fract());
            let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
            let s: [f32; 4] =
                std::array::from_fn(|i| mix(mix(a[i], b[i], fx), mix(c[i], d[i], fx), fy));
            let coverage = (0.5 - rounded(x - cx, y - cy, half, radius)).clamp(0.0, 1.0);
            ([s[0], s[1], s[2]], s[3] * opacity * coverage)
        });
    }
}

/// Fills `out` with `shader` over a `width` by `height` rectangle, on every core.
fn fill_shader(shader: SoftwareShader, params: &ShaderParams, width: usize, out: &mut [[f32; 4]]) {
    let height = out.len() / width;
    parallel_chunks_mut(out, |start, chunk| {
        for (i, pixel) in chunk.iter_mut().enumerate() {
            let (x, y) = ((start + i) % width, (start + i) / width);
            let uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            *pixel = shader(params, uv);
        }
    });
}

fn scaled(r: Rect, s: f32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s, r.height * s)
}

/// `r` in target pixels with its edges on whole ones.
fn snapped(r: Rect, s: f32) -> Rect {
    let (x, y) = ((r.x * s).round(), (r.y * s).round());
    let (right, bottom) = ((r.right() * s).round(), (r.bottom() * s).round());
    Rect::new(x, y, right - x, bottom - y)
}

impl SoftwareRenderer {
    pub fn new() -> SoftwareRenderer {
        SoftwareRenderer {
            atlas: Atlas::new(1024),
            fills: Vec::new(),
            blurs: Vec::new(),
            quarter: Vec::new(),
        }
    }

    /// `list` as an opaque image of `width` by `height` pixels.
    pub fn image(&mut self, list: &DrawList, width: u32, height: u32) -> Image {
        let mut pixels = vec![0; width as usize * height as usize];
        self.draw(list, width, height, &mut pixels);
        let rgba = pixels
            .iter()
            .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
            .collect();
        Image::from_rgba(width, height, rgba)
    }

    /// Draws `list` into `pixels` (`0x00RRGGBB`, `width * height` of them, rows from the top),
    /// over the list's background.
    ///
    /// # Panics
    /// When `pixels` doesn't hold `width * height` values.
    pub fn draw(&mut self, list: &DrawList, width: u32, height: u32, pixels: &mut [u32]) {
        assert_eq!(pixels.len(), width as usize * height as usize);
        let s = list.scale;
        self.rasterize_glyphs(list);
        let b = list.background;
        pixels.fill(pack([b.r, b.g, b.b]));
        let mut canvas = Canvas {
            pixels,
            width: width as usize,
            height: height as usize,
            round: (Rect::default(), 0.0),
        };
        let mut rounds = Vec::new();
        for command in &list.commands {
            match command {
                DrawCommand::PushClip {
                    rect,
                    corner_radius,
                } => {
                    rounds.push(canvas.round);
                    canvas.round = (snapped(*rect, s), corner_radius * s);
                }
                DrawCommand::PopClip => {
                    canvas.round = rounds.pop().unwrap_or((Rect::default(), 0.0));
                }
                DrawCommand::Rect {
                    rect,
                    clip,
                    color,
                    corner_radius,
                    border_width,
                    border_color,
                } => {
                    let border = if *border_width > 0.0 {
                        (border_width * s).round().max(1.0)
                    } else {
                        0.0
                    };
                    canvas.rect(
                        snapped(*rect, s),
                        scaled(*clip, s),
                        *color,
                        corner_radius * s,
                        (border, *border_color),
                    );
                }
                DrawCommand::Shadow {
                    rect,
                    clip,
                    color,
                    corner_radius,
                    blur,
                } => canvas.shadow(
                    scaled(*rect, s),
                    scaled(*clip, s),
                    *color,
                    corner_radius * s,
                    blur * s,
                ),
                DrawCommand::InsetShadow {
                    rect,
                    clip,
                    color,
                    corner_radius,
                    offset,
                    blur,
                    spread,
                } => canvas.inset_shadow(
                    snapped(*rect, s),
                    scaled(*clip, s),
                    *color,
                    corner_radius * s,
                    (offset.x * s, offset.y * s),
                    blur * s,
                    spread * s,
                ),
                DrawCommand::Glyph {
                    font,
                    glyph,
                    size,
                    origin,
                    color,
                    clip,
                } => {
                    let (key, pen) = GlyphKey::positioned(*font, *glyph, size * s, origin.x * s);
                    let Ok(Some(slot)) = self.atlas.get(key) else {
                        continue;
                    };
                    let x = pen + slot.left as f32;
                    let y = (origin.y * s).round() - slot.top as f32;
                    let quad = Rect::new(x, y, slot.width as f32, slot.height as f32);
                    let span = canvas.span(quad, scaled(*clip, s));
                    for py in span.y0..span.y1 {
                        for px in span.x0..span.x1 {
                            let u = slot.x as usize + (px as f32 - x) as usize;
                            let v = slot.y as usize + (py as f32 - y) as usize;
                            let coverage = self.atlas.pixels[v * self.atlas.size as usize + u];
                            let alpha = color.a * f32::from(coverage) / 255.0;
                            canvas.blend(px, py, [color.r, color.g, color.b], alpha);
                        }
                    }
                }
                DrawCommand::Shape { shape, color, clip } => {
                    let packed = shape.pack(s);
                    let rgb = [color.r, color.g, color.b];
                    let alpha = color.a * packed.alpha;
                    let span = canvas.span(packed.rect, scaled(*clip, s));
                    canvas.shade(span, Rect::default(), (rgb, 0.0), |x, y| {
                        (rgb, alpha * packed.coverage(x, y))
                    });
                }
                DrawCommand::Image {
                    image,
                    rect,
                    clip,
                    corner_radius,
                    opacity,
                } => canvas.image(
                    image,
                    snapped(*rect, s),
                    scaled(*clip, s),
                    corner_radius * s,
                    *opacity,
                ),
                DrawCommand::Shader {
                    shader,
                    rect,
                    clip,
                    corner_radius,
                    opacity,
                    p0,
                    p1,
                } => {
                    let target = scaled(*rect, s);
                    let params = ShaderParams {
                        viewport: [width as f32, height as f32],
                        size: [rect.width, rect.height],
                        rect: [target.x, target.y, target.width, target.height],
                        time: 0.0,
                        corner_radius: *corner_radius,
                        opacity: *opacity,
                        srgb: 0.0,
                        p0: *p0,
                        p1: *p1,
                    };
                    self.shader(&mut canvas, *shader, &params, scaled(*clip, s));
                }
                DrawCommand::BackdropBlur {
                    rect,
                    clip,
                    corner_radius,
                    blur,
                    tint,
                    rim_color,
                } => self.blur(
                    &mut canvas,
                    scaled(*rect, s),
                    scaled(*clip, s),
                    corner_radius * s,
                    blur * s,
                    (*tint, rim_color.a),
                ),
            }
        }
    }

    /// Puts the frame's glyphs in the atlas, growing it until they fit.
    fn rasterize_glyphs(&mut self, list: &DrawList) {
        for _ in 0..3 {
            let full = list.commands.iter().any(|command| match command {
                DrawCommand::Glyph {
                    font,
                    glyph,
                    size,
                    origin,
                    ..
                } => {
                    let s = list.scale;
                    let (key, _) = GlyphKey::positioned(*font, *glyph, size * s, origin.x * s);
                    self.atlas.get(key).is_err()
                }
                _ => false,
            });
            if !full {
                return;
            }
            self.atlas.reset_larger();
        }
    }

    fn shader(&mut self, canvas: &mut Canvas, shader: Shader, params: &ShaderParams, clip: Rect) {
        let Some(function) = shader::lookup(shader).and_then(|entry| entry.software) else {
            return;
        };
        let [x, y, w, h] = params.rect;
        let rect = Rect::new(x, y, w, h);
        let (width, height) = (w.round() as usize, h.round() as usize);
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return;
        }
        let key = FillKey {
            shader,
            params: params.as_bytes(),
        };
        let fill = match self.fills.iter().position(|(k, _)| *k == key) {
            Some(i) => self.fills.remove(i).1,
            None => {
                let mut fill = vec![[0.0; 4]; width * height];
                fill_shader(function, params, width, &mut fill);
                if fill.iter().all(|c| c[3] >= 1.0) {
                    Fill::Opaque(fill.iter().map(|c| pack([c[0], c[1], c[2]])).collect())
                } else {
                    Fill::Translucent(fill)
                }
            }
        };
        let span = canvas.span(rect, clip);
        if span.x0 < span.x1 {
            // The fill's row and column under a pixel; a rectangle between pixels repeats its edge.
            let column = |px: usize| ((px as f32 + 0.5 - x).max(0.0) as usize).min(width - 1);
            let first = column(span.x0);
            let copied = (width - first).min(span.x1 - span.x0);
            for py in span.y0..span.y1 {
                let row = ((py as f32 + 0.5 - y).max(0.0) as usize).min(height - 1) * width;
                match &fill {
                    Fill::Opaque(fill) => {
                        let target = &mut canvas.pixels[py * canvas.width..][span.x0..span.x1];
                        target[..copied].copy_from_slice(&fill[row + first..][..copied]);
                        target[copied..].fill(fill[row + width - 1]);
                    }
                    Fill::Translucent(fill) => {
                        for px in span.x0..span.x1 {
                            let [r, g, b, a] = fill[row + column(px)];
                            canvas.blend(px, py, [r, g, b], a);
                        }
                    }
                }
            }
        }
        if self.fills.len() == CACHED_SHADERS {
            self.fills.remove(0);
        }
        self.fills.push((key, fill));
    }

    /// Frosted glass: the pixels behind `rect`, blurred from a quarter-size copy, saturated and
    /// tinted.
    fn blur(
        &mut self,
        canvas: &mut Canvas,
        rect: Rect,
        clip: Rect,
        radius: f32,
        blur: f32,
        (tint, rim): (Color, f32),
    ) {
        let span = canvas.span(rect, clip);
        if span.x0 == span.x1 || span.y0 == span.y1 {
            return;
        }
        let (qw, qh) = (canvas.width.div_ceil(4), canvas.height.div_ceil(4));
        let reach = rect.outset(blur * 1.6 + 8.0);
        let (x0, x1) = pixels_in(reach.x / 4.0, reach.right() / 4.0 + 1.0, qw);
        let (y0, y1) = pixels_in(reach.y / 4.0, reach.bottom() / 4.0 + 1.0, qh);
        // The same shape over the same pixels blurs to the same ones: typing on a frosted panel
        // changes nothing behind it.
        let read = Span {
            x0: (x0 * 4).min(canvas.width),
            x1: (x1 * 4).min(canvas.width),
            y0: (y0 * 4).min(canvas.height),
            y1: (y1 * 4).min(canvas.height),
        };
        let (round, round_radius) = canvas.round;
        let numbers = [
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            radius,
            blur,
            tint.r,
            tint.g,
            tint.b,
            tint.a,
            rim,
            round.x,
            round.y,
            round.width,
            round.height,
            round_radius,
        ]
        .map(f32::to_bits);
        let mut key = [0; 19];
        key[..16].copy_from_slice(&numbers);
        key[16] = (span.x0 << 16 | span.x1) as u32;
        key[17] = (span.y0 << 16 | span.y1) as u32;
        key[18] = (canvas.width << 16 | canvas.height) as u32;
        let known = self
            .blurs
            .iter()
            .position(|b| b.key == key && canvas.holds(read, &b.source));
        if let Some(i) = known {
            let blurred = self.blurs.remove(i);
            canvas.put(span, &blurred.result);
            self.blurs.push(blurred);
            return;
        }
        let source = canvas.copy_of(read);
        self.quarter.clear();
        self.quarter.resize(qw * qh, [0.0; 3]);
        for qy in y0..y1 {
            for qx in x0..x1 {
                let mut sum = [0.0; 3];
                for dy in 0..4 {
                    for dx in 0..4 {
                        let x = (qx * 4 + dx).min(canvas.width - 1);
                        let y = (qy * 4 + dy).min(canvas.height - 1);
                        let p = unpack(canvas.pixels[y * canvas.width + x]);
                        sum = std::array::from_fn(|i| sum[i] + p[i]);
                    }
                }
                self.quarter[qy * qw + qx] = sum.map(|v| v / 16.0);
            }
        }
        let quarter = &self.quarter;
        let sample = |x: f32, y: f32| -> [f32; 3] {
            let u = (x / 4.0 - 0.5).clamp(0.0, (qw - 1) as f32);
            let v = (y / 4.0 - 0.5).clamp(0.0, (qh - 1) as f32);
            let (x0, y0) = (u as usize, v as usize);
            let (x1, y1) = ((x0 + 1).min(qw - 1), (y0 + 1).min(qh - 1));
            let (fx, fy) = (u.fract(), v.fract());
            std::array::from_fn(|i| {
                let top = mix(quarter[y0 * qw + x0][i], quarter[y0 * qw + x1][i], fx);
                let bottom = mix(quarter[y1 * qw + x0][i], quarter[y1 * qw + x1][i], fx);
                mix(top, bottom, fy)
            })
        };
        // Offsets in blur radii and their weights, as the desktop renderer samples.
        const TAPS: [(f32, f32, f32); 13] = [
            (0.0, 0.0, 0.20),
            (1.0, 0.0, 0.08),
            (-1.0, 0.0, 0.08),
            (0.0, 1.0, 0.08),
            (0.0, -1.0, 0.08),
            (0.7, 0.7, 0.06),
            (-0.7, 0.7, 0.06),
            (0.7, -0.7, 0.06),
            (-0.7, -0.7, 0.06),
            (1.6, 0.6, 0.06),
            (-1.6, -0.6, 0.06),
            (-0.6, 1.6, 0.06),
            (0.6, -1.6, 0.06),
        ];
        let half = (rect.width * 0.5, rect.height * 0.5);
        for py in span.y0..span.y1 {
            for px in span.x0..span.x1 {
                let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
                let d = rounded(x - rect.x - half.0, y - rect.y - half.1, half, radius);
                let coverage = (0.5 - d).clamp(0.0, 1.0) * canvas.kept(x, y);
                if coverage <= 0.001 {
                    continue;
                }
                let mut sum = [0.0; 3];
                for (dx, dy, weight) in TAPS {
                    let s = sample(x + dx * blur, y + dy * blur);
                    sum = std::array::from_fn(|i| sum[i] + s[i] * weight);
                }
                let lum = 0.2126 * sum[0] + 0.7152 * sum[1] + 0.0722 * sum[2];
                let uv = ((x - rect.x) / rect.width, (y - rect.y) / rect.height);
                let sheen = (1.0 - (uv.0 * 0.45 + uv.1 * 0.95)).clamp(0.0, 1.0);
                let wash = sheen * sheen * 0.07 * rim;
                let tint_rgb = [tint.r, tint.g, tint.b];
                let color = std::array::from_fn(|i| {
                    let saturated = mix(lum, sum[i], 1.45).clamp(0.0, 1.0);
                    mix(saturated, tint_rgb[i], tint.a) + wash
                });
                canvas.blend(px, py, color, coverage);
            }
        }
        // One blur per shape: a new one over changed pixels replaces the old.
        self.blurs.retain(|b| b.key != key);
        if self.blurs.len() == CACHED_BLURS {
            self.blurs.remove(0);
        }
        self.blurs.push(Blurred {
            key,
            source,
            result: canvas.copy_of(span),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Size;

    fn list(commands: Vec<DrawCommand>) -> DrawList {
        DrawList {
            size: Size::new(32.0, 32.0),
            scale: 1.0,
            time: 0.0,
            background: Color::BLACK,
            commands,
        }
    }

    fn all() -> Rect {
        Rect::new(0.0, 0.0, 32.0, 32.0)
    }

    fn rect(at: Rect, color: Color, corner_radius: f32) -> DrawCommand {
        DrawCommand::Rect {
            rect: at,
            clip: all(),
            color,
            corner_radius,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        }
    }

    fn drawn(commands: Vec<DrawCommand>) -> impl Fn(usize, usize) -> u32 {
        let mut pixels = vec![0; 32 * 32];
        SoftwareRenderer::new().draw(&list(commands), 32, 32, &mut pixels);
        move |x, y| pixels[y * 32 + x]
    }

    #[test]
    fn fills_rounded_rects_and_leaves_their_corners() {
        let at = drawn(vec![rect(all(), Color::hex(0xff0000), 8.0)]);
        assert_eq!(at(16, 16), 0xff0000);
        assert_eq!(at(16, 0), 0xff0000);
        assert_eq!(at(0, 0), 0);
    }

    #[test]
    fn rounded_clips_cut_what_is_inside_them() {
        let at = drawn(vec![
            DrawCommand::PushClip {
                rect: all(),
                corner_radius: 12.0,
            },
            rect(all(), Color::WHITE, 0.0),
            DrawCommand::PopClip,
        ]);
        assert_eq!((at(16, 16), at(0, 0)), (0xffffff, 0));
    }

    #[test]
    fn blends_translucent_colors_over_what_is_there() {
        let half = Color::rgba(1.0, 1.0, 1.0, 0.5);
        let at = drawn(vec![rect(all(), half, 0.0)]);
        assert_eq!(at(16, 16), 0x808080);
    }

    #[test]
    fn a_kept_blur_is_dropped_when_what_is_behind_it_changes() {
        let scene = |behind: Color| {
            list(vec![
                rect(Rect::new(4.0, 4.0, 12.0, 24.0), behind, 0.0),
                DrawCommand::BackdropBlur {
                    rect: Rect::new(2.0, 2.0, 28.0, 28.0),
                    clip: all(),
                    corner_radius: 6.0,
                    blur: 4.0,
                    tint: Color::rgba(1.0, 1.0, 1.0, 0.2),
                    rim_color: Color::WHITE,
                },
            ])
        };
        let mut renderer = SoftwareRenderer::new();
        let mut draw = |behind: Color| {
            let mut kept = vec![0; 32 * 32];
            renderer.draw(&scene(behind), 32, 32, &mut kept);
            let mut fresh = vec![0; 32 * 32];
            SoftwareRenderer::new().draw(&scene(behind), 32, 32, &mut fresh);
            assert_eq!(kept, fresh);
            kept
        };
        let red = draw(Color::hex(0xff0000));
        assert_eq!(draw(Color::hex(0xff0000)), red);
        assert_ne!(draw(Color::hex(0x0000ff)), red);
    }

    #[test]
    fn draws_glyphs_of_the_built_in_font() {
        let font = crate::Font::REGULAR;
        let at = drawn(vec![DrawCommand::Glyph {
            font,
            glyph: font.glyph('H').unwrap_or_default(),
            size: 28.0,
            origin: crate::Point::new(4.0, 26.0),
            color: Color::WHITE,
            clip: all(),
        }]);
        let lit = (0..32)
            .flat_map(|y| (0..32).map(move |x| (x, y)))
            .filter(|&(x, y)| at(x, y) == 0xffffff)
            .count();
        assert!(lit > 40, "{lit}");
    }
}
