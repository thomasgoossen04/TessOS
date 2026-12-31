//! Draws a `DrawList` with `g1-gpu`. Every command becomes one instanced quad that carries its
//! shape (rounded rectangle with border, glyph, image, shadow or curve piece), clip rectangle and colors; one
//! shader draws them all, anti-aliasing edges with signed distances. Draws are split into batches
//! only where the image a quad samples changes.

use g1_core::HashMap;
use g1_gpu::{
    Bind, Blend, BlendFactor, BufferOptions, BufferUsage, ColorAttachment, ColorTarget, Device,
    Format, LoadOp, MemoryLocation, Pipeline, RasterOptions, RenderPass, Sampler, SamplerOptions,
    Submission, Texture, TextureOptions, TextureUsage, VertexAttribute, VertexBuffer, VertexFormat,
    VertexStep,
};

use super::atlas::{Atlas, Full, GlyphKey};
use crate::color::Color;
use crate::geom::{Edges, Rect};
use crate::image::Image;
use crate::paint::{DrawCommand, DrawList};
use crate::shader::{self, Shader, ShaderParams};

g1_gpu::shader! {
    static UI_SHADER;

    struct Params { viewport: vec2, srgb: f32 }

    #[push] static params: Params;
    #[texture(0)] static atlas: Texture2D;
    #[texture(1)] static picture: Texture2D;
    #[sampler(2)] static smp: Sampler;

    struct Varyings {
        #[builtin(position)] pos: vec4,
        #[location(0)] local: vec2,
        #[location(1)] half: vec2,
        #[location(2)] color: vec4,
        #[location(3)] border_color: vec4,
        #[location(4)] uv: vec2,
        #[location(5)] shape: vec4,
        #[location(6)] round_rect: vec4,
        #[location(7)] round: vec4,
    }

    fn rounded(p: vec2, half: vec2, r: f32) -> f32 {
        let q = abs(p) - half + vec2(r);
        length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r
    }

    fn inside_round(p: vec2, rect: vec4, r: f32) -> f32 {
        if r <= 0.0 {
            return 1.0;
        }
        let half = rect.zw * 0.5;
        clamp(0.5 - rounded(p - rect.xy - half, half, r), 0.0, 1.0)
    }

    fn covered(d: f32) -> f32 {
        clamp(0.5 - d, 0.0, 1.0)
    }

    fn cross2(a: vec2, b: vec2) -> f32 {
        a.x * b.y - a.y * b.x
    }

    // The coverage of a `Shape`: `Packed::coverage` in `shape.rs`, which explains it.
    fn drawn(kind: f32, p: vec2, local: vec2, a: vec4, b: vec2, c: vec3) -> f32 {
        if kind < 5.5 {
            let pa = p - a.xy;
            let pb = p - a.zw;
            let to_cut = c.yz;
            if dot(pa, b) < 0.0137 && dot(b, b) > 0.5 {
                return 0.0;
            }
            if dot(pb, to_cut) >= 0.0137 && dot(to_cut, to_cut) > 0.5 {
                return 0.0;
            }
            let along = a.zw - a.xy;
            let t = clamp(dot(pa, along) / max(dot(along, along), 0.000001), 0.0, 1.0);
            return covered(length(pa - along * t) - c.x);
        }
        if kind < 6.5 {
            if p.x < c.x + 0.0137 || p.x >= c.y + 0.0137 {
                return 0.0;
            }
            let width = c.y - c.x;
            let t = (p.x - c.x) / width;
            let first = a.x + (a.y - a.x) * t;
            let second = a.z + (a.w - a.z) * t;
            let first_slope = (a.y - a.x) / width;
            let second_slope = (a.w - a.z) / width;
            let swap = first > second;
            let top_slope = select(swap, second_slope, first_slope);
            let bottom_slope = select(swap, first_slope, second_slope);
            let above = (min(first, second) - p.y) / sqrt(1.0 + top_slope * top_slope);
            let below = (p.y - max(first, second)) / sqrt(1.0 + bottom_slope * bottom_slope);
            let fade = clamp(b.x + b.y * p.y, min(c.z, 1.0), max(c.z, 1.0));
            return max(covered(above) + covered(below) - 1.0, 0.0) * fade;
        }
        if kind < 7.5 {
            let r = length(local);
            let ring = abs(r - (c.x + c.y) * 0.5) - (c.y - c.x) * 0.5;
            if c.z < 0.0 {
                return covered(ring);
            }
            let q = vec2(dot(local, a.xy), abs(cross2(a.xy, local)));
            let mut edge = q.y * a.z - q.x * a.w;
            if q.x * a.z + q.y * a.w < 0.0 {
                edge = select(edge > 0.0, r, 0.0 - r);
            }
            let d = vec2(ring + b.x, edge + c.z + b.x);
            return covered(length(max(d, vec2(0.0))) + min(max(d.x, d.y), 0.0) - b.x);
        }
        let from = p - b;
        if cross2(a.xy - b, from) < 0.5 || cross2(a.zw - b, from) >= 0.5 {
            return 0.0;
        }
        let edge = a.zw - a.xy;
        covered((0.0 - cross2(edge, p - a.xy)) / max(length(edge), 0.000001))
    }

    #[vertex]
    fn vs(
        #[location(0)] rect: vec4,
        #[location(1)] clip: vec4,
        #[location(2)] color: vec4,
        #[location(3)] border_color: vec4,
        #[location(4)] uv: vec4,
        #[location(5)] shape: vec4,
        #[location(6)] round_rect: vec4,
        #[location(7)] round: vec4,
    ) -> Varyings {
        let i = vertex_index() % 6;
        let corner = vec2(
            select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
            select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
        );
        // Only the part inside the clip rectangle is drawn at all.
        let low = max(rect.xy, clip.xy);
        let high = max(min(rect.xy + rect.zw, clip.zw), low);
        let p = low + (high - low) * corner;
        let part = (p - rect.xy) / max(rect.zw, vec2(0.0001));
        let half = rect.zw * 0.5;
        Varyings {
            pos: vec4(p / params.viewport * 2.0 - vec2(1.0), 0.0, 1.0),
            local: p - rect.xy - half,
            half: half,
            color: color,
            border_color: border_color,
            uv: uv.xy + (uv.zw - uv.xy) * part,
            shape: shape,
            round_rect: round_rect,
            round: round,
        }
    }

    #[fragment]
    fn fs(v: Varyings) -> vec4 {
        let kind = v.shape.z;
        if kind < -0.5 {
            return v.color;
        }
        let frag = v.pos.xy;
        if kind < 0.5 {
            let d = rounded(v.local, v.half, v.shape.x);
            let coverage = clamp(0.5 - d, 0.0, 1.0) * inside_round(frag, v.round_rect, v.round.x);
            let border = v.shape.y;
            if border <= 0.0 {
                return vec4(v.color.xyz, v.color.w * coverage);
            }
            let inner = rounded(v.local, v.half - vec2(border), max(v.shape.x - border, 0.0));
            let over = v.border_color.w * (1.0 - clamp(0.5 - inner, 0.0, 1.0));
            let below = v.color.w * (1.0 - over);
            let alpha = over + below;
            if alpha <= 0.0 {
                discard();
            }
            let rgb = (v.border_color.xyz * over + v.color.xyz * below) / alpha;
            return vec4(rgb, alpha * coverage);
        }
        if kind < 1.5 {
            let mut coverage = sample(atlas, smp, v.uv).x;
            if params.srgb > 0.5 {
                let luminance = dot(v.color.xyz, vec3(0.2126, 0.7152, 0.0722));
                coverage = pow(coverage, 0.75 + 0.55 * luminance);
            }
            return vec4(v.color.xyz, v.color.w * coverage);
        }
        if kind < 2.5 {
            let texel = sample(picture, smp, v.uv);
            let d = rounded(v.local, v.half, v.shape.x);
            let coverage = clamp(0.5 - d, 0.0, 1.0) * inside_round(frag, v.round_rect, v.round.x);
            return vec4(texel.xyz, texel.w * v.color.w * coverage);
        }
        let cut = inside_round(frag, v.round_rect, v.round.x);
        if kind < 3.5 {
            let blur = max(v.shape.y, 0.5);
            let d = rounded(v.local, v.half - vec2(v.shape.w), v.shape.x);
            let coverage = 1.0 - smoothstep(-blur, blur, d);
            return vec4(v.color.xyz, v.color.w * coverage * cut);
        }
        if kind > 4.5 {
            let coverage = drawn(kind, frag, v.local, v.border_color, v.uv, v.shape.xyw);
            return vec4(v.color.xyz, v.color.w * coverage * cut);
        }
        // Inset: inside the box, outside the hole. `uv` holds the hole's offset.
        let spread = v.shape.w;
        let soft = max(v.shape.y * 0.6, 0.5);
        let inside = clamp(0.5 - rounded(v.local, v.half, v.shape.x), 0.0, 1.0);
        let hole = rounded(v.local - v.uv, v.half - vec2(spread), max(v.shape.x - spread, 0.0));
        let coverage = smoothstep(-soft, soft, hole);
        vec4(v.color.xyz, v.color.w * coverage * inside * cut)
    }
}

g1_gpu::shader! {
    static GLASS_SHADER;

    struct GlassParams {
        viewport: vec2,
        radius: f32,
        pad: f32,
        rect: vec4,
        tint: vec4,
        rim: vec4,
    }

    #[push] static g: GlassParams;
    #[texture(0)] static backdrop: Texture2D;
    #[sampler(1)] static gsmp: Sampler;

    struct GlassOut {
        #[builtin(position)] pos: vec4,
        #[location(0)] uv: vec2,
    }

    fn glass_round(p: vec2, half: vec2, r: f32) -> f32 {
        let q = abs(p) - half + vec2(r);
        length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r
    }

    #[vertex]
    fn vs() -> GlassOut {
        let i = vertex_index() % 6;
        let uv = vec2(
            select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
            select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
        );
        let p = g.rect.xy + g.rect.zw * uv;
        GlassOut {
            pos: vec4(p / g.viewport * 2.0 - vec2(1.0), 0.0, 1.0),
            uv: uv,
        }
    }

    #[fragment]
    fn fs(v: GlassOut) -> vec4 {
        let half = g.rect.zw * 0.5;
        let local = v.uv * g.rect.zw - half;
        let d = glass_round(local, half, g.radius);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        if cov <= 0.001 {
            discard();
        }
        let suv = (g.rect.xy + v.uv * g.rect.zw) / g.viewport;
        let acc = sample(backdrop, gsmp, suv).xyz;
        let lum = dot(acc, vec3(0.2126, 0.7152, 0.0722));
        let sat = clamp(mix(vec3(lum), acc, 1.45), vec3(0.0), vec3(1.0));
        let sheen = clamp(1.0 - (v.uv.x * 0.45 + v.uv.y * 0.95), 0.0, 1.0);
        let wash = sheen * sheen * 0.07;
        let tinted = mix(sat, g.tint.xyz, g.tint.w) + vec3(wash * g.rim.w);
        vec4(clamp(tinted, vec3(0.0), vec3(1.0)), cov)
    }

    // In a transparent window the glass takes the place of what is behind it, as its own alpha
    // would let the sharp picture through: `cut` clears the shape and `pour` adds the glass, both
    // premultiplied.
    #[fragment]
    fn cut(v: GlassOut) -> vec4 {
        let half = g.rect.zw * 0.5;
        let d = glass_round(v.uv * g.rect.zw - half, half, g.radius);
        vec4(vec3(0.0), clamp(0.5 - d, 0.0, 1.0))
    }

    #[fragment]
    fn pour(v: GlassOut) -> vec4 {
        let half = g.rect.zw * 0.5;
        let d = glass_round(v.uv * g.rect.zw - half, half, g.radius);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        let suv = (g.rect.xy + v.uv * g.rect.zw) / g.viewport;
        let acc = sample(backdrop, gsmp, suv);
        let lum = dot(acc.xyz, vec3(0.2126, 0.7152, 0.0722));
        let sat = clamp(mix(vec3(lum), acc.xyz, 1.45), vec3(0.0), vec3(acc.w));
        let sheen = clamp(1.0 - (v.uv.x * 0.45 + v.uv.y * 0.95), 0.0, 1.0);
        let wash = sheen * sheen * 0.07 * g.rim.w * acc.w;
        let alpha = mix(acc.w, 1.0, g.tint.w);
        let tinted = mix(sat, g.tint.xyz, g.tint.w) + vec3(wash);
        vec4(clamp(tinted, vec3(0.0), vec3(alpha)), alpha) * cov
    }
}

// Filters the scaled-down frame before the glass shader stretches it back, which is much less work
// than filtering at every pixel of the glass.
g1_gpu::shader! {
    static BLUR_SHADER;

    struct BlurParams { reach: vec2 }

    #[push] static b: BlurParams;
    #[texture(0)] static sharp: Texture2D;
    #[sampler(1)] static fsmp: Sampler;

    struct BlurOut {
        #[builtin(position)] pos: vec4,
        #[location(0)] uv: vec2,
    }

    #[vertex]
    fn vs() -> BlurOut {
        let i = vertex_index() % 6;
        let uv = vec2(
            select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
            select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
        );
        BlurOut {
            pos: vec4(uv * 2.0 - vec2(1.0), 0.0, 1.0),
            uv: uv,
        }
    }

    #[fragment]
    fn fs(v: BlurOut) -> vec4 {
        let step = b.reach;
        let mut acc = sample(sharp, fsmp, v.uv) * 0.20;
        acc += sample(sharp, fsmp, v.uv + vec2(step.x, 0.0)) * 0.08;
        acc += sample(sharp, fsmp, v.uv + vec2(-step.x, 0.0)) * 0.08;
        acc += sample(sharp, fsmp, v.uv + vec2(0.0, step.y)) * 0.08;
        acc += sample(sharp, fsmp, v.uv + vec2(0.0, -step.y)) * 0.08;
        acc += sample(sharp, fsmp, v.uv + vec2(step.x * 0.7, step.y * 0.7)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(-step.x * 0.7, step.y * 0.7)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(step.x * 0.7, -step.y * 0.7)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(-step.x * 0.7, -step.y * 0.7)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(step.x * 1.6, step.y * 0.6)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(-step.x * 1.6, -step.y * 0.6)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(-step.x * 0.6, step.y * 1.6)) * 0.06;
        acc += sample(sharp, fsmp, v.uv + vec2(step.x * 0.6, -step.y * 1.6)) * 0.06;
        acc
    }
}

g1_gpu::shader! {
    static BLIT_SHADER;

    #[texture(0)] static src_tex: Texture2D;
    #[sampler(1)] static bsmp: Sampler;

    struct BlitOut {
        #[builtin(position)] pos: vec4,
        #[location(0)] uv: vec2,
    }

    #[vertex]
    fn vs() -> BlitOut {
        let i = vertex_index() % 6;
        let uv = vec2(
            select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
            select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
        );
        BlitOut {
            pos: vec4(uv * 2.0 - vec2(1.0), 0.0, 1.0),
            uv: uv,
        }
    }

    #[fragment]
    fn fs(v: BlitOut) -> vec4 {
        sample(src_tex, bsmp, v.uv)
    }
}

/// One color all over, without edges to smooth.
const PLAIN: f32 = -1.0;
const RECT: f32 = 0.0;
const GLYPH: f32 = 1.0;
const PICTURE: f32 = 2.0;
const SHADOW: f32 = 3.0;
const INSET: f32 = 4.0;

type Instance = [f32; 32];
const INSTANCE_BYTES: u64 = std::mem::size_of::<Instance>() as u64;

/// A run of instances drawn with one image bound (or none).
#[derive(Debug)]
pub(super) struct Batch {
    pub(super) image: Option<Image>,
    pub(super) first: u32,
    pub(super) count: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ShaderDraw {
    pub(super) shader: Shader,
    pub(super) rect: Rect,
    pub(super) logical_size: [f32; 2],
    pub(super) clip: Rect,
    pub(super) corner_radius: f32,
    pub(super) opacity: f32,
    pub(super) p0: [f32; 4],
    pub(super) p1: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct BlurDraw {
    pub(super) rect: Rect,
    pub(super) clip: Rect,
    pub(super) corner_radius: f32,
    pub(super) blur: f32,
    pub(super) tint: [f32; 4],
    pub(super) rim: [f32; 4],
}

#[derive(Debug)]
pub(super) enum DrawStep {
    Batch(Batch),
    Shader(ShaderDraw),
    Blur(BlurDraw),
}

#[derive(Default)]
pub(super) struct Instances {
    /// The rounded clip of the quads being pushed: its rectangle and radius in target pixels.
    round: [f32; 8],
    /// The target is a transparent window's. A backdrop blur with nothing of the window behind it
    /// is then its tint alone, as the compositor blurs the desktop.
    pub(super) see_through: bool,
    rounds: Vec<[f32; 8]>,
    pub(super) quads: Vec<Instance>,
    pub(super) steps: Vec<DrawStep>,
}

#[derive(Clone, Copy)]
struct Quad {
    rect: Rect,
    clip: [f32; 4],
    color: [f32; 4],
    border_color: [f32; 4],
    uv: [f32; 4],
    shape: [f32; 4],
}

impl Instances {
    fn clear(&mut self) {
        self.quads.clear();
        self.steps.clear();
        self.rounds.clear();
        self.round = [0.0; 8];
    }

    fn push(&mut self, quad: Quad, image: Option<&Image>) {
        let [left, top, right, bottom] = quad.clip;
        if left >= right || top >= bottom {
            return;
        }
        let index = self.quads.len() as u32;
        let joins = match (self.steps.last(), image) {
            (Some(DrawStep::Batch(_)), None) => true,
            (Some(DrawStep::Batch(batch)), Some(image)) => {
                batch.image.as_ref().is_none_or(|b| b == image)
            }
            _ => false,
        };
        match self.steps.last_mut() {
            Some(DrawStep::Batch(batch)) if joins => {
                batch.count += 1;
                if batch.image.is_none() {
                    batch.image = image.cloned();
                }
            }
            _ => self.steps.push(DrawStep::Batch(Batch {
                image: image.cloned(),
                first: index,
                count: 1,
            })),
        }
        let r = quad.rect;
        let mut instance = [0.0; 32];
        instance[0..4].copy_from_slice(&[r.x, r.y, r.width, r.height]);
        instance[4..8].copy_from_slice(&quad.clip);
        instance[8..12].copy_from_slice(&quad.color);
        instance[12..16].copy_from_slice(&quad.border_color);
        instance[16..20].copy_from_slice(&quad.uv);
        instance[20..24].copy_from_slice(&quad.shape);
        instance[24..32].copy_from_slice(&self.round);
        self.quads.push(instance);
    }

    /// Pushes a box whose edges are on whole pixels. The middle of a large one is one color, or
    /// nothing at all, so it is split off to spare those pixels the work of the edges.
    fn push_box(&mut self, quad: Quad) {
        const WORTH_SPLITTING: f32 = 64.0 * 64.0;
        let [radius, border, ..] = quad.shape;
        let filled = quad.color[3] > 0.0;
        if !filled && (border <= 0.0 || quad.border_color[3] <= 0.0) {
            return;
        }
        let edge = radius.max(border).ceil();
        let middle = quad.rect.inset(Edges::all(edge));
        let whole = edge == 0.0;
        if !whole
            && (middle.width <= 0.0
                || middle.height <= 0.0
                || middle.width * middle.height < WORTH_SPLITTING)
        {
            self.push(quad, None);
            return;
        }
        if filled {
            let clip = intersect(quad.clip, bounds(middle));
            let mut fill = Quad { clip, ..quad };
            if self.misses_round_corners(clip) {
                fill.shape[2] = PLAIN;
            }
            self.push(fill, None);
        }
        if whole {
            return;
        }
        let [left, top, right, bottom] = bounds(quad.rect);
        let [mid_left, mid_top, mid_right, mid_bottom] = bounds(middle);
        for side in [
            [left, top, right, mid_top],
            [left, mid_top, mid_left, mid_bottom],
            [mid_right, mid_top, right, mid_bottom],
            [left, mid_bottom, right, bottom],
        ] {
            let clip = intersect(quad.clip, side);
            self.push(Quad { clip, ..quad }, None);
        }
    }

    /// Whether the current rounded clip leaves all of `area` as it is.
    fn misses_round_corners(&self, area: [f32; 4]) -> bool {
        let [x, y, width, height, radius, ..] = self.round;
        let within = |dx: f32, dy: f32| {
            area[0] >= x + dx
                && area[1] >= y + dy
                && area[2] <= x + width - dx
                && area[3] <= y + height - dy
        };
        radius <= 0.0 || within(radius, 0.0) || within(0.0, radius)
    }

    fn push_shader(&mut self, draw: ShaderDraw) {
        self.steps.push(DrawStep::Shader(draw));
    }
}

fn bounds(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.right(), r.bottom()]
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

fn scaled(r: Rect, s: f32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.width * s, r.height * s)
}

/// `r` in target pixels with its edges on whole ones, so fills and images stay sharp at any scale.
fn snapped(r: Rect, s: f32) -> Rect {
    let (x, y) = ((r.x * s).round(), (r.y * s).round());
    let (right, bottom) = ((r.right() * s).round(), (r.bottom() * s).round());
    Rect::new(x, y, right - x, bottom - y)
}

/// A border width in whole target pixels, never losing a border that was there.
fn snapped_width(width: f32, s: f32) -> f32 {
    if width > 0.0 {
        (width * s).round().max(1.0)
    } else {
        0.0
    }
}

/// Whether something in `drawn` has an edge or a picture inside `area`, so that blurring it would
/// show. Shadows are soft already, and an even fill looks the same blurred.
fn covers_detail(drawn: &[DrawCommand], area: Rect) -> bool {
    let encloses = |rect: Rect, clip: Rect, edge: f32| {
        let inner = rect.inset(Edges::all(edge)).intersect(clip);
        inner.x <= area.x
            && inner.y <= area.y
            && inner.right() >= area.right()
            && inner.bottom() >= area.bottom()
    };
    let touches = |rect: Rect, clip: Rect| !rect.intersect(clip).intersect(area).is_empty();
    // How far the corners of a rounded box reach into it.
    let corner = |radius: f32| radius * 0.3;
    for command in drawn.iter().rev() {
        match command {
            DrawCommand::Rect {
                rect,
                clip,
                color,
                corner_radius,
                border_width,
                border_color,
            } => {
                let border = if border_color.a > 0.0 {
                    *border_width
                } else {
                    0.0
                };
                if color.a <= 0.0 && border <= 0.0 {
                    continue;
                }
                if encloses(*rect, *clip, border + corner(*corner_radius)) {
                    if color.a >= 1.0 {
                        return false;
                    }
                } else if touches(*rect, *clip) {
                    return true;
                }
            }
            DrawCommand::BackdropBlur {
                rect,
                clip,
                corner_radius,
                ..
            } => {
                // What is under it is blurred.
                if encloses(*rect, *clip, corner(*corner_radius)) {
                    return false;
                }
                if touches(*rect, *clip) {
                    return true;
                }
            }
            DrawCommand::Glyph {
                size, origin, clip, ..
            } => {
                let around = Rect::new(
                    origin.x - size * 0.5,
                    origin.y - size * 1.2,
                    size * 2.0,
                    size * 1.7,
                );
                if touches(around, *clip) {
                    return true;
                }
            }
            DrawCommand::Shape { clip, .. } => {
                if touches(*clip, *clip) {
                    return true;
                }
            }
            DrawCommand::Image {
                rect,
                clip,
                opacity,
                ..
            }
            | DrawCommand::Shader {
                rect,
                clip,
                opacity,
                ..
            } => {
                if *opacity > 0.0 && touches(*rect, *clip) {
                    return true;
                }
            }
            DrawCommand::Shadow { .. }
            | DrawCommand::InsetShadow { .. }
            | DrawCommand::PushClip { .. }
            | DrawCommand::PopClip => {}
        }
    }
    false
}

/// Turns a draw list into instances in target pixels, rasterizing new glyphs into `atlas`.
pub(super) fn build(
    list: &DrawList,
    atlas: &mut Atlas,
    srgb: bool,
    out: &mut Instances,
) -> Result<(), Full> {
    out.clear();
    let s = list.scale;
    let color = |c: Color| {
        if srgb {
            c.to_linear()
        } else {
            [c.r, c.g, c.b, c.a]
        }
    };
    // The whole pixels whose centers are inside, as edges through a center round either way on the
    // GPU.
    let clip_of = |c: Rect| bounds(scaled(c, s)).map(|edge| (edge - 0.5).ceil());
    for (index, command) in list.commands.iter().enumerate() {
        match command {
            DrawCommand::PushClip {
                rect,
                corner_radius,
            } => {
                out.rounds.push(out.round);
                let r = snapped(*rect, s);
                out.round = [
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    corner_radius * s,
                    0.0,
                    0.0,
                    0.0,
                ];
            }
            DrawCommand::PopClip => out.round = out.rounds.pop().unwrap_or_default(),
            DrawCommand::Rect {
                rect,
                clip,
                color: fill,
                corner_radius,
                border_width,
                border_color,
            } => out.push_box(Quad {
                rect: snapped(*rect, s),
                clip: clip_of(*clip),
                color: color(*fill),
                border_color: color(*border_color),
                uv: [0.0; 4],
                shape: [
                    corner_radius * s,
                    snapped_width(*border_width, s),
                    RECT,
                    0.0,
                ],
            }),
            DrawCommand::Shadow {
                rect,
                clip,
                color: shade,
                corner_radius,
                blur,
            } if shade.a > 0.0 => {
                let expand = blur * s * 1.5 + 1.0;
                out.push(
                    Quad {
                        rect: scaled(*rect, s).outset(expand),
                        clip: clip_of(*clip),
                        color: color(*shade),
                        border_color: [0.0; 4],
                        uv: [0.0; 4],
                        shape: [corner_radius * s, blur * s, SHADOW, expand],
                    },
                    None,
                );
            }
            DrawCommand::Shadow { .. } => {}
            DrawCommand::InsetShadow {
                rect,
                clip,
                color: shade,
                corner_radius,
                offset,
                blur,
                spread,
            } => out.push(
                Quad {
                    rect: snapped(*rect, s),
                    clip: clip_of(*clip),
                    color: color(*shade),
                    border_color: [0.0; 4],
                    uv: [offset.x * s, offset.y * s, offset.x * s, offset.y * s],
                    shape: [corner_radius * s, blur * s, INSET, spread * s],
                },
                None,
            ),
            DrawCommand::Glyph {
                font,
                glyph,
                size,
                origin,
                color: ink,
                clip,
            } => {
                let (key, pen) = GlyphKey::positioned(*font, *glyph, size * s, origin.x * s);
                let Some(slot) = atlas.get(key)? else {
                    continue;
                };
                let x = pen + slot.left as f32;
                let y = (origin.y * s).round() - slot.top as f32;
                let size = atlas.size as f32;
                out.push(
                    Quad {
                        rect: Rect::new(x, y, slot.width as f32, slot.height as f32),
                        clip: clip_of(*clip),
                        color: color(*ink),
                        border_color: [0.0; 4],
                        uv: [
                            slot.x as f32 / size,
                            slot.y as f32 / size,
                            (slot.x + slot.width) as f32 / size,
                            (slot.y + slot.height) as f32 / size,
                        ],
                        shape: [0.0, 0.0, GLYPH, 0.0],
                    },
                    None,
                );
            }
            DrawCommand::Shape {
                shape,
                color: ink,
                clip,
            } => {
                let packed = shape.pack(s);
                let mut color = color(*ink);
                color[3] *= packed.alpha;
                let [x, y] = packed.b;
                let [c0, c1, c2] = packed.c;
                out.push(
                    Quad {
                        rect: packed.rect,
                        clip: clip_of(*clip),
                        color,
                        border_color: packed.a,
                        uv: [x, y, x, y],
                        shape: [c0, c1, packed.kind, c2],
                    },
                    None,
                );
            }
            DrawCommand::Image {
                image,
                rect,
                clip,
                corner_radius,
                opacity,
            } => out.push(
                Quad {
                    rect: snapped(*rect, s),
                    clip: clip_of(*clip),
                    color: [1.0, 1.0, 1.0, *opacity],
                    border_color: [0.0; 4],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    shape: [corner_radius * s, 0.0, PICTURE, 0.0],
                },
                Some(image),
            ),
            DrawCommand::Shader {
                shader: handle,
                rect,
                clip,
                corner_radius,
                opacity,
                p0,
                p1,
            } => out.push_shader(ShaderDraw {
                shader: *handle,
                rect: scaled(*rect, s),
                logical_size: [rect.width, rect.height],
                clip: scaled(*clip, s),
                corner_radius: *corner_radius,
                opacity: *opacity,
                p0: *p0,
                p1: *p1,
            }),
            DrawCommand::BackdropBlur {
                rect,
                clip,
                corner_radius,
                tint,
                ..
            } if out.see_through
                && !covers_detail(&list.commands[..index], rect.intersect(*clip)) =>
            {
                out.push(
                    Quad {
                        rect: snapped(*rect, s),
                        clip: clip_of(*clip),
                        color: color(*tint),
                        border_color: [0.0; 4],
                        uv: [0.0; 4],
                        shape: [corner_radius * s, 0.0, RECT, 0.0],
                    },
                    None,
                )
            }
            DrawCommand::BackdropBlur {
                rect,
                clip,
                corner_radius,
                blur,
                tint,
                rim_color,
            } => out.steps.push(DrawStep::Blur(BlurDraw {
                rect: scaled(*rect, s),
                clip: scaled(*clip, s),
                corner_radius: corner_radius * s,
                blur: blur * s,
                tint: color(*tint),
                rim: color(*rim_color),
            })),
        }
    }
    Ok(())
}

/// Buffers for one in-flight frame and the submission that last read them.
#[derive(Default)]
struct Ring {
    buffer: Option<g1_gpu::Buffer>,
    capacity: u64,
    upload: Option<g1_gpu::Buffer>,
    upload_capacity: u64,
    in_use: Option<Submission>,
}

/// Frames an image may go unused before its texture is freed.
const IMAGE_FRAMES: u64 = 120;
/// Bytes of textures that unused images may keep. A view that makes an image for every frame would
/// otherwise hold on to all of the last `IMAGE_FRAMES`.
const IMAGE_BYTES: u64 = 64 << 20;

pub(crate) struct Renderer {
    device: Device,
    format: Format,
    pipeline: Pipeline,
    glass_pipeline: Pipeline,
    /// `cut` and `pour`, for glass in transparent windows.
    clear_glass: Option<[Pipeline; 2]>,
    blur_pipeline: Pipeline,
    blit_pipeline: Pipeline,
    scene: Option<Texture>,
    blur_half: Option<Texture>,
    blur_quarter: Option<Texture>,
    blurred: Option<Texture>,
    custom_pipelines: HashMap<Shader, Pipeline>,
    sampler: Sampler,
    atlas: Atlas,
    atlas_texture: Texture,
    /// What a changed atlas is copied to its texture from, and the ring of the frame that did so last.
    atlas_staging: Option<g1_gpu::Buffer>,
    atlas_reader: Option<usize>,
    white: Texture,
    images: HashMap<u64, (Texture, u64)>,
    rings: [Ring; 3],
    next_ring: usize,
    srgb: bool,
    frame: u64,
    instances: Instances,
}

impl Renderer {
    pub(crate) fn new(device: &Device, format: Format) -> Result<Renderer, g1_gpu::Error> {
        let vec4 = |location: u32| VertexAttribute {
            location,
            format: VertexFormat::Float32x4,
            offset: location * 16,
        };
        let pipeline = device.create_raster_pipeline(
            &UI_SHADER,
            "vs",
            "fs",
            RasterOptions {
                vertex_buffers: vec![VertexBuffer {
                    stride: INSTANCE_BYTES as u32,
                    step: VertexStep::Instance,
                    attributes: (0..8).map(vec4).collect(),
                }],
                color_targets: vec![ColorTarget {
                    format,
                    blend: Some(Blend::OVER),
                }],
                ..Default::default()
            },
        )?;
        let glass_pipeline = device.create_raster_pipeline(
            &GLASS_SHADER,
            "vs",
            "fs",
            RasterOptions {
                color_targets: vec![ColorTarget {
                    format,
                    blend: Some(Blend::OVER),
                }],
                ..Default::default()
            },
        )?;
        let blur_pipeline = device.create_raster_pipeline(
            &BLUR_SHADER,
            "vs",
            "fs",
            RasterOptions {
                color_targets: vec![ColorTarget {
                    format,
                    blend: None,
                }],
                ..Default::default()
            },
        )?;
        let blit_pipeline = device.create_raster_pipeline(
            &BLIT_SHADER,
            "vs",
            "fs",
            RasterOptions {
                color_targets: vec![ColorTarget {
                    format,
                    blend: None,
                }],
                ..Default::default()
            },
        )?;
        let sampler = device.create_sampler(SamplerOptions {
            address_u: g1_gpu::AddressMode::ClampToEdge,
            address_v: g1_gpu::AddressMode::ClampToEdge,
            address_w: g1_gpu::AddressMode::ClampToEdge,
            ..Default::default()
        })?;
        let srgb = matches!(format, Format::Rgba8Srgb | Format::Bgra8Srgb);
        let white = device.create_texture(TextureOptions::default())?;
        white.write(0, &[255; 4])?;
        let atlas = Atlas::new(1024);
        let atlas_texture = atlas_texture(device, atlas.size)?;
        Ok(Renderer {
            device: device.clone(),
            format,
            pipeline,
            glass_pipeline,
            clear_glass: None,
            blur_pipeline,
            blit_pipeline,
            scene: None,
            blur_half: None,
            blur_quarter: None,
            blurred: None,
            custom_pipelines: HashMap::default(),
            sampler,
            atlas,
            atlas_texture,
            atlas_staging: None,
            atlas_reader: None,
            white,
            images: HashMap::default(),
            rings: Default::default(),
            next_ring: 0,
            srgb,
            frame: 0,
            instances: Instances::default(),
        })
    }

    /// Draws `list` into `target`, over the list's background. A `see_through` target is that of a
    /// transparent window: it starts clear and ends premultiplied. Its glass blurs what the window
    /// draws behind it and leaves the desktop to the compositor.
    pub(crate) fn draw(
        &mut self,
        list: &DrawList,
        target: &Texture,
        see_through: bool,
    ) -> Result<(), g1_gpu::Error> {
        let background = if see_through {
            Color::TRANSPARENT
        } else {
            list.background
        };
        self.instances.see_through = see_through;
        let result = self.draw_over(list, background, target);
        self.instances.see_through = false;
        result
    }

    /// Draws `list` into `target`, clearing it to `background` first.
    pub(super) fn draw_over(
        &mut self,
        list: &DrawList,
        background: Color,
        target: &Texture,
    ) -> Result<(), g1_gpu::Error> {
        self.frame += 1;
        if build(list, &mut self.atlas, self.srgb, &mut self.instances).is_err() {
            self.atlas.reset_larger();
            let _ = build(list, &mut self.atlas, self.srgb, &mut self.instances);
        }
        let new_glyphs = self.stage_atlas()?;
        self.prepare_shaders()?;
        let tw = target.width();
        let th = target.height();
        let uses_blur = self
            .instances
            .steps
            .iter()
            .any(|s| matches!(s, DrawStep::Blur(_)));
        // Blurs read what is drawn so far, from the target itself where that is possible.
        let through_scene = uses_blur && !target.options().usage.contains(TextureUsage::COPY_SRC);
        if uses_blur {
            self.ensure_blur_targets(tw, th, through_scene)?;
            if self.instances.see_through && self.clear_glass.is_none() {
                self.clear_glass = Some(clear_glass(&self.device, self.format)?);
            }
        }
        let index = self.next_ring;
        self.next_ring = (index + 1) % self.rings.len();
        let ring = &mut self.rings[index];
        if let Some(previous) = ring.in_use.take() {
            previous.wait()?;
        }
        let bytes = self.instances.quads.len() as u64 * INSTANCE_BYTES;
        if bytes > ring.capacity || ring.buffer.is_none() {
            ring.capacity = bytes.max(64 * 1024).next_power_of_two();
            ring.buffer = Some(self.device.create_buffer(BufferOptions {
                size: ring.capacity,
                usage: BufferUsage::VERTEX,
                location: MemoryLocation::Upload,
            })?);
        }
        let buffer = ring.buffer.as_ref().expect("created above");
        if bytes > 0 {
            buffer.write(0, &self.instances.quads)?;
        }

        let clear = if self.srgb {
            background.to_linear()
        } else {
            let c = background;
            [c.r, c.g, c.b, c.a]
        };
        let active_target = if through_scene {
            self.scene.as_ref().expect("created above").clone()
        } else {
            target.clone()
        };
        let mut commands = self.device.begin_commands();
        if let (true, Some(staging)) = (new_glyphs, &self.atlas_staging) {
            commands.copy_buffer_to_texture(staging, 0, &self.atlas_texture, 0);
        }
        upload_images(
            &self.device,
            self.srgb,
            self.frame,
            &mut self.images,
            &self.instances.steps,
            &mut ring.upload,
            &mut ring.upload_capacity,
            &mut commands,
        )?;
        commands.begin_render(RenderPass {
            colors: vec![ColorAttachment {
                texture: active_target.clone(),
                load: LoadOp::Clear(clear),
            }],
            depth: None,
        });
        let full_scissor = g1_gpu::Rect {
            x: 0,
            y: 0,
            width: tw,
            height: th,
        };
        let mut ui_bound = false;
        let mut blur_dirty = true;
        // How far the latest blur reaches; another reach needs another blur.
        let mut reach = 0.0;
        for step in &self.instances.steps {
            match step {
                DrawStep::Batch(batch) => {
                    if !ui_bound {
                        commands.set_pipeline(&self.pipeline);
                        commands.push_constants(&Params {
                            viewport: [tw as f32, th as f32],
                            srgb: if self.srgb { 1.0 } else { 0.0 },
                            ..Default::default()
                        });
                        ui_bound = true;
                    }
                    let picture = batch
                        .image
                        .as_ref()
                        .and_then(|image| self.images.get(&image.id()))
                        .map_or(&self.white, |(texture, _)| texture);
                    commands.bind(&[
                        Bind::texture(0, &self.atlas_texture),
                        Bind::texture(1, picture),
                        Bind::sampler(2, &self.sampler),
                    ]);
                    commands.vertex_buffer(0, buffer, u64::from(batch.first) * INSTANCE_BYTES);
                    commands.draw(6, batch.count);
                    blur_dirty = true;
                }
                DrawStep::Shader(draw) => {
                    let Some(pipe) = self.custom_pipelines.get(&draw.shader) else {
                        continue;
                    };
                    let sx0 = draw.clip.x.floor().clamp(0.0, tw as f32) as i32;
                    let sy0 = draw.clip.y.floor().clamp(0.0, th as f32) as i32;
                    let sx1 = draw.clip.right().ceil().clamp(0.0, tw as f32) as i32;
                    let sy1 = draw.clip.bottom().ceil().clamp(0.0, th as f32) as i32;
                    if sx1 <= sx0 || sy1 <= sy0 || draw.rect.width <= 0.0 || draw.rect.height <= 0.0
                    {
                        continue;
                    }
                    let params = ShaderParams {
                        viewport: [tw as f32, th as f32],
                        size: draw.logical_size,
                        rect: [draw.rect.x, draw.rect.y, draw.rect.width, draw.rect.height],
                        time: list.time,
                        corner_radius: draw.corner_radius,
                        opacity: draw.opacity,
                        srgb: if self.srgb { 1.0 } else { 0.0 },
                        p0: draw.p0,
                        p1: draw.p1,
                    };
                    commands.set_scissor(g1_gpu::Rect {
                        x: sx0,
                        y: sy0,
                        width: (sx1 - sx0) as u32,
                        height: (sy1 - sy0) as u32,
                    });
                    commands.set_pipeline(pipe);
                    commands.push_constant_bytes(&params.as_bytes());
                    commands.draw(6, 1);
                    commands.set_scissor(full_scissor);
                    ui_bound = false;
                    blur_dirty = true;
                }
                DrawStep::Blur(draw) => {
                    let sx0 = draw.clip.x.floor().clamp(0.0, tw as f32) as i32;
                    let sy0 = draw.clip.y.floor().clamp(0.0, th as f32) as i32;
                    let sx1 = draw.clip.right().ceil().clamp(0.0, tw as f32) as i32;
                    let sy1 = draw.clip.bottom().ceil().clamp(0.0, th as f32) as i32;
                    if sx1 <= sx0 || sy1 <= sy0 || draw.rect.width <= 0.0 || draw.rect.height <= 0.0
                    {
                        continue;
                    }
                    let half = self.blur_half.as_ref().expect("blur_half").clone();
                    let quarter = self.blur_quarter.as_ref().expect("blur_quarter").clone();
                    let blurred = self.blurred.as_ref().expect("blurred").clone();
                    let wanted = (draw.blur * 0.65).max(4.0);
                    if blur_dirty || reach != wanted {
                        commands.end_render();
                        commands.blit_texture(&active_target, &half);
                        commands.blit_texture(&half, &quarter);
                        commands.begin_render(RenderPass {
                            colors: vec![ColorAttachment {
                                texture: blurred.clone(),
                                load: LoadOp::Clear([0.0; 4]),
                            }],
                            depth: None,
                        });
                        commands.set_pipeline(&self.blur_pipeline);
                        commands.push_constants(&BlurParams {
                            reach: [wanted / tw as f32, wanted / th as f32],
                        });
                        commands
                            .bind(&[Bind::texture(0, &quarter), Bind::sampler(1, &self.sampler)]);
                        commands.draw(6, 1);
                        commands.end_render();
                        commands.begin_render(RenderPass {
                            colors: vec![ColorAttachment {
                                texture: active_target.clone(),
                                load: LoadOp::Load,
                            }],
                            depth: None,
                        });
                        blur_dirty = false;
                        reach = wanted;
                    }
                    commands.set_scissor(g1_gpu::Rect {
                        x: sx0,
                        y: sy0,
                        width: (sx1 - sx0) as u32,
                        height: (sy1 - sy0) as u32,
                    });
                    let params = GlassParams {
                        viewport: [tw as f32, th as f32],
                        radius: draw.corner_radius,
                        pad: 0.0,
                        rect: [draw.rect.x, draw.rect.y, draw.rect.width, draw.rect.height],
                        tint: draw.tint,
                        rim: draw.rim,
                    };
                    let pipelines = match &self.clear_glass {
                        Some(both) if self.instances.see_through => &both[..],
                        _ => std::slice::from_ref(&self.glass_pipeline),
                    };
                    for pipeline in pipelines {
                        commands.set_pipeline(pipeline);
                        commands
                            .bind(&[Bind::texture(0, &blurred), Bind::sampler(1, &self.sampler)]);
                        commands.push_constants(&params);
                        commands.draw(6, 1);
                    }
                    commands.set_scissor(full_scissor);
                    ui_bound = false;
                }
            }
        }
        commands.end_render();
        if through_scene {
            commands.begin_render(RenderPass {
                colors: vec![ColorAttachment {
                    texture: target.clone(),
                    load: LoadOp::Clear(clear),
                }],
                depth: None,
            });
            commands.set_pipeline(&self.blit_pipeline);
            commands.push_constant_bytes(&[]);
            commands.bind(&[
                Bind::texture(0, &active_target),
                Bind::sampler(1, &self.sampler),
            ]);
            commands.draw(6, 1);
            commands.end_render();
        }
        ring.in_use = Some(self.device.submit(&commands)?);
        if new_glyphs {
            self.atlas.dirty = false;
            self.atlas_reader = Some(index);
        }
        Ok(())
    }

    /// Puts a changed atlas where this frame's commands copy it to its texture from, so that new
    /// glyphs cost no submission of their own to wait for. Whether it changed.
    fn stage_atlas(&mut self) -> Result<bool, g1_gpu::Error> {
        if !self.atlas.dirty {
            return Ok(false);
        }
        if self.atlas_texture.width() != self.atlas.size {
            self.atlas_texture = atlas_texture(&self.device, self.atlas.size)?;
        }
        let bytes = self.atlas.pixels.len() as u64;
        let reader = self.atlas_reader.take();
        match &self.atlas_staging {
            Some(staging) if staging.size() == bytes => {
                // Mapped writes are not synchronized: the frame that read it last has to be through.
                if let Some(frame) = reader.and_then(|ring| self.rings[ring].in_use.as_ref()) {
                    frame.wait()?;
                }
            }
            _ => {
                self.atlas_staging = Some(self.device.create_buffer(BufferOptions {
                    size: bytes,
                    usage: BufferUsage::COPY_SRC,
                    location: MemoryLocation::Upload,
                })?);
            }
        }
        let staging = self.atlas_staging.as_ref().expect("created above");
        staging.write(0, &self.atlas.pixels)?;
        Ok(true)
    }

    fn prepare_shaders(&mut self) -> Result<(), g1_gpu::Error> {
        for step in &self.instances.steps {
            let DrawStep::Shader(draw) = step else {
                continue;
            };
            if self.custom_pipelines.contains_key(&draw.shader) {
                continue;
            }
            let Some(entry) = shader::lookup(draw.shader) else {
                continue;
            };
            let pipe = self.device.create_raster_pipeline(
                entry.module,
                entry.vertex,
                entry.fragment,
                RasterOptions {
                    color_targets: vec![ColorTarget {
                        format: self.format,
                        blend: Some(Blend::OVER),
                    }],
                    ..Default::default()
                },
            )?;
            self.custom_pipelines.insert(draw.shader, pipe);
        }
        Ok(())
    }

    fn ensure_blur_targets(
        &mut self,
        width: u32,
        height: u32,
        scene: bool,
    ) -> Result<(), g1_gpu::Error> {
        let made = |texture: &Option<Texture>, w: u32, h: u32| {
            let size = (w.max(1), h.max(1));
            texture
                .as_ref()
                .is_some_and(|t| (t.width(), t.height()) == size)
        };
        let scene_made = !scene || made(&self.scene, width, height);
        if scene_made && made(&self.blur_half, width / 4, height / 4) {
            return Ok(());
        }
        let make = |w: u32, h: u32, usage: TextureUsage| {
            self.device.create_texture(TextureOptions {
                width: w.max(1),
                height: h.max(1),
                format: self.format,
                usage,
                ..Default::default()
            })
        };
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC;
        self.scene = scene.then(|| make(width, height, usage)).transpose()?;
        self.blur_half = Some(make(
            width / 4,
            height / 4,
            TextureUsage::COPY_DST | TextureUsage::COPY_SRC | TextureUsage::SAMPLED,
        )?);
        self.blur_quarter = Some(make(
            width / 8,
            height / 8,
            TextureUsage::COPY_DST | TextureUsage::SAMPLED,
        )?);
        self.blurred = Some(make(
            width / 8,
            height / 8,
            TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
        )?);
        Ok(())
    }
}

/// The pipelines that draw glass into a transparent window, in their order.
fn clear_glass(device: &Device, format: Format) -> Result<[Pipeline; 2], g1_gpu::Error> {
    let make = |fragment: &str, blend: Blend| {
        device.create_raster_pipeline(
            &GLASS_SHADER,
            "vs",
            fragment,
            RasterOptions {
                color_targets: vec![ColorTarget {
                    format,
                    blend: Some(blend),
                }],
                ..Default::default()
            },
        )
    };
    let erase = Blend {
        src: BlendFactor::Zero,
        dst: BlendFactor::OneMinusSrcAlpha,
    };
    Ok([make("cut", erase)?, make("pour", Blend::ADD)?])
}

#[allow(clippy::too_many_arguments)]
fn upload_images(
    device: &Device,
    srgb: bool,
    frame: u64,
    images: &mut HashMap<u64, (Texture, u64)>,
    steps: &[DrawStep],
    staging: &mut Option<g1_gpu::Buffer>,
    staging_capacity: &mut u64,
    commands: &mut g1_gpu::CommandList,
) -> Result<(), g1_gpu::Error> {
    let mut pending: Vec<(&Image, u64)> = Vec::new();
    let mut total = 0u64;
    for step in steps {
        let DrawStep::Batch(batch) = step else {
            continue;
        };
        let Some(image) = &batch.image else { continue };
        let id = image.id();
        if let Some(entry) = images.get_mut(&id) {
            entry.1 = frame;
            continue;
        }
        if pending.iter().any(|(img, _)| img.id() == id) {
            continue;
        }
        let offset = (total + 3) & !3;
        let len = if image.width() > 0 && image.height() > 0 {
            image.pixels().len() as u64
        } else {
            0
        };
        pending.push((image, offset));
        total = offset + len;
    }

    if !pending.is_empty() {
        let format = if srgb {
            Format::Rgba8Srgb
        } else {
            Format::Rgba8Unorm
        };
        let upload = if total > 0 {
            if total > *staging_capacity || staging.is_none() {
                *staging_capacity = total.max(64 * 1024).next_power_of_two();
                *staging = Some(device.create_buffer(BufferOptions {
                    size: *staging_capacity,
                    usage: BufferUsage::COPY_SRC,
                    location: MemoryLocation::Upload,
                })?);
            }
            staging.as_ref()
        } else {
            None
        };
        for (image, offset) in pending {
            let texture = device.create_texture(TextureOptions {
                width: image.width().max(1),
                height: image.height().max(1),
                format,
                ..Default::default()
            })?;
            if image.width() > 0 && image.height() > 0 {
                let buf = upload.expect("created above");
                buf.write(offset, image.pixels())?;
                commands.copy_buffer_to_texture(buf, offset, &texture, 0);
            }
            images.insert(image.id(), (texture, frame));
        }
    }
    let bytes = |texture: &Texture| u64::from(texture.width()) * u64::from(texture.height()) * 4;
    let unused = images.iter().filter(|(_, (_, used))| *used != frame);
    let unused = unused.map(|(id, (texture, used))| (*used, *id, bytes(texture)));
    for id in stale_images(frame, unused.collect()) {
        images.remove(&id);
    }
    Ok(())
}

/// Which of the images that `frame` doesn't show give up their texture, from the frame each was last
/// used in, its id and its size: the old ones, and the least recent beyond `IMAGE_BYTES`.
fn stale_images(frame: u64, mut unused: Vec<(u64, u64, u64)>) -> Vec<u64> {
    unused.sort_unstable_by_key(|image| std::cmp::Reverse(*image));
    let mut kept = 0;
    unused.retain(|(used, _, bytes)| {
        kept += bytes;
        frame.saturating_sub(*used) >= IMAGE_FRAMES || kept > IMAGE_BYTES
    });
    unused.into_iter().map(|(_, id, _)| id).collect()
}

fn atlas_texture(device: &Device, size: u32) -> Result<Texture, g1_gpu::Error> {
    device.create_texture(TextureOptions {
        width: size,
        height: size,
        format: Format::R8Unorm,
        usage: TextureUsage::SAMPLED | TextureUsage::COPY_DST,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Point, Size};
    use crate::text::Font;

    fn list(commands: Vec<DrawCommand>) -> DrawList {
        DrawList {
            size: Size::new(100.0, 100.0),
            scale: 2.0,
            time: 0.0,
            background: Color::BLACK,
            commands,
        }
    }

    fn rect(x: f32) -> DrawCommand {
        DrawCommand::Rect {
            rect: Rect::new(x, 0.0, 10.0, 10.0),
            clip: Rect::new(0.0, 0.0, 100.0, 100.0),
            color: Color::WHITE,
            corner_radius: 2.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        }
    }

    fn picture(image: &Image) -> DrawCommand {
        DrawCommand::Image {
            image: image.clone(),
            rect: Rect::new(0.0, 0.0, 4.0, 4.0),
            clip: Rect::new(0.0, 0.0, 100.0, 100.0),
            corner_radius: 0.0,
            opacity: 1.0,
        }
    }

    #[test]
    fn scales_rects_to_target_pixels() {
        let mut atlas = Atlas::new(64);
        let mut out = Instances::default();
        build(&list(vec![rect(5.0)]), &mut atlas, false, &mut out).expect("fits");
        assert_eq!(out.quads.len(), 1);
        assert_eq!(&out.quads[0][0..4], &[10.0, 0.0, 20.0, 20.0]);
        assert_eq!(out.quads[0][20], 4.0, "corner radius in pixels");
    }

    #[test]
    fn unused_images_go_when_they_are_old_or_too_many() {
        let half = IMAGE_BYTES / 2;
        assert!(stale_images(9, vec![(7, 1, half), (8, 2, half)]).is_empty());
        assert_eq!(
            stale_images(9, vec![(6, 1, half), (8, 3, half), (7, 2, half)]),
            [1]
        );
        assert_eq!(
            stale_images(IMAGE_FRAMES + 5, vec![(5, 1, 4), (6, 2, 4)]),
            [1]
        );
    }

    #[test]
    fn batches_break_only_between_different_images() {
        let a = Image::from_rgba(1, 1, vec![0; 4]);
        let b = Image::from_rgba(1, 1, vec![0; 4]);
        let mut atlas = Atlas::new(64);
        let mut out = Instances::default();
        let commands = vec![rect(0.0), picture(&a), rect(1.0), picture(&a), picture(&b)];
        build(&list(commands), &mut atlas, false, &mut out).expect("fits");
        let runs: Vec<(u32, u32)> = out
            .steps
            .iter()
            .filter_map(|s| match s {
                DrawStep::Batch(b) => Some((b.first, b.count)),
                DrawStep::Shader(_) => None,
                DrawStep::Blur(_) => None,
            })
            .collect();
        assert_eq!(runs, [(0, 4), (4, 1)]);
        match &out.steps[0] {
            DrawStep::Batch(b) => assert_eq!(b.image.as_ref(), Some(&a)),
            DrawStep::Shader(_) | DrawStep::Blur(_) => panic!("expected batch"),
        }
    }

    #[test]
    fn glyphs_sit_on_whole_pixels_and_spaces_are_skipped() {
        let font = crate::text::face(Font::REGULAR);
        let glyph = |c| DrawCommand::Glyph {
            font: Font::REGULAR,
            glyph: font.glyph_index(c),
            size: 14.0,
            origin: Point::new(10.3, 20.0),
            color: Color::WHITE,
            clip: Rect::new(0.0, 0.0, 100.0, 100.0),
        };
        let mut atlas = Atlas::new(256);
        let mut out = Instances::default();
        build(
            &list(vec![glyph('H'), glyph(' ')]),
            &mut atlas,
            true,
            &mut out,
        )
        .expect("fits");
        assert_eq!(out.quads.len(), 1);
        let x = out.quads[0][0];
        assert_eq!(x, x.round());
        assert_eq!(out.quads[0][22], GLYPH);
    }

    #[allow(clippy::print_stderr)]
    fn device() -> Option<Device> {
        match Device::open(g1_gpu::DeviceOptions {
            validation: true,
            ..Default::default()
        }) {
            Ok(device) => Some(device),
            Err(g1_gpu::Error::NoBackend { reason }) => {
                eprintln!("skipped: {reason}");
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_see_through_frame_holds_premultiplied_colors_and_their_alpha() {
        let Some(device) = device() else { return };
        let target = device
            .create_texture(TextureOptions {
                width: 16,
                height: 16,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let mut renderer =
            Renderer::new(&device, Format::Rgba8Unorm).unwrap_or_else(|e| panic!("{e}"));
        let half_white = Color::rgba(1.0, 1.0, 1.0, 0.5);
        let rect = |x: f32, width: f32| DrawCommand::Rect {
            rect: Rect::new(x, 0.0, width, 16.0),
            clip: Rect::new(0.0, 0.0, 16.0, 16.0),
            color: half_white,
            corner_radius: 0.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        };
        let list = DrawList {
            size: Size::new(16.0, 16.0),
            scale: 1.0,
            time: 0.0,
            background: Color::BLACK,
            commands: vec![
                rect(0.0, 8.0),
                rect(0.0, 4.0),
                DrawCommand::BackdropBlur {
                    rect: Rect::new(8.0, 0.0, 4.0, 16.0),
                    clip: Rect::new(0.0, 0.0, 16.0, 16.0),
                    corner_radius: 0.0,
                    blur: 4.0,
                    tint: half_white,
                    rim_color: Color::TRANSPARENT,
                },
            ],
        };
        renderer
            .draw(&list, &target, true)
            .unwrap_or_else(|e| panic!("{e}"));
        let mut pixels = vec![0; 16 * 16 * 4];
        target
            .read(0, &mut pixels)
            .unwrap_or_else(|e| panic!("{e}"));
        let at = |x: usize| pixels[(8 * 16 + x) * 4..][..4].to_vec();
        let near = |x: usize, value: u8| at(x).iter().all(|c| c.abs_diff(value) <= 1);
        assert!(near(2, 191), "two layers: {:?}", at(2));
        assert!(near(6, 128), "one layer: {:?}", at(6));
        assert!(near(10, 128), "a blur keeps its tint: {:?}", at(10));
        assert!(near(14, 0), "nothing: {:?}", at(14));
        assert!(device.validation_messages().is_empty());
    }

    #[test]
    fn draws_rects_text_and_images_on_a_vulkan_device() {
        let Some(device) = device() else { return };
        let target = device
            .create_texture(TextureOptions {
                width: 64,
                height: 64,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let mut renderer =
            Renderer::new(&device, Format::Rgba8Unorm).unwrap_or_else(|e| panic!("{e}"));
        let red = Image::from_rgba(1, 1, vec![255, 0, 0, 255]);
        let face = crate::text::face(Font::REGULAR);
        let full = Rect::new(0.0, 0.0, 64.0, 64.0);
        let list = DrawList {
            size: Size::new(64.0, 64.0),
            scale: 1.0,
            time: 0.0,
            background: Color::BLACK,
            commands: vec![
                DrawCommand::Rect {
                    rect: Rect::new(4.0, 4.0, 20.0, 20.0),
                    clip: full,
                    color: Color::WHITE,
                    corner_radius: 4.0,
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
                DrawCommand::Glyph {
                    font: Font::REGULAR,
                    glyph: face.glyph_index('M'),
                    size: 24.0,
                    origin: Point::new(4.0, 56.0),
                    color: Color::WHITE,
                    clip: full,
                },
                DrawCommand::Image {
                    image: red,
                    rect: Rect::new(40.0, 4.0, 20.0, 20.0),
                    clip: Rect::new(0.0, 0.0, 50.0, 64.0),
                    corner_radius: 0.0,
                    opacity: 1.0,
                },
                DrawCommand::PushClip {
                    rect: Rect::new(4.0, 30.0, 24.0, 24.0),
                    corner_radius: 12.0,
                },
                DrawCommand::Rect {
                    rect: Rect::new(4.0, 30.0, 24.0, 24.0),
                    clip: full,
                    color: Color::WHITE,
                    corner_radius: 0.0,
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
                DrawCommand::PopClip,
                DrawCommand::InsetShadow {
                    rect: Rect::new(34.0, 30.0, 24.0, 24.0),
                    clip: full,
                    color: Color::WHITE,
                    corner_radius: 0.0,
                    offset: Point::new(0.0, 4.0),
                    blur: 0.0,
                    spread: 0.0,
                },
            ],
        };
        renderer
            .draw(&list, &target, false)
            .unwrap_or_else(|e| panic!("{e}"));
        device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
        let mut pixels = vec![0u8; 64 * 64 * 4];
        target
            .read(0, &mut pixels)
            .unwrap_or_else(|e| panic!("{e}"));
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(14, 14), [255, 255, 255, 255], "inside the rect");
        assert_eq!(at(4, 4)[0], at(4, 4)[1], "a grey rounded corner");
        assert!(at(4, 4)[0] < 128, "the corner is cut off");
        assert_eq!(at(30, 14), [0, 0, 0, 255], "the background");
        assert_eq!(at(45, 14), [255, 0, 0, 255], "the image");
        assert_eq!(at(55, 14), [0, 0, 0, 255], "the image is clipped");
        assert_eq!(at(16, 42), [255, 255, 255, 255], "inside the round clip");
        assert_eq!(at(5, 31), [0, 0, 0, 255], "outside the round clip");
        assert_eq!(at(45, 31), [255, 255, 255, 255], "the inset shadow's edge");
        assert_eq!(at(45, 45), [0, 0, 0, 255], "the hole of the inset shadow");
        let ink = (36..56).flat_map(|y| (4..30).map(move |x| (x, y)));
        assert!(
            ink.filter(|&(x, y)| at(x, y)[0] > 200).count() > 20,
            "the glyph"
        );
        assert!(
            device.validation_messages().is_empty(),
            "{:?}",
            device.validation_messages()
        );
    }

    #[test]
    fn a_translucent_border_is_drawn_over_the_fill_around_corners_too() {
        let Some(device) = device() else { return };
        let target = device
            .create_texture(TextureOptions {
                width: 64,
                height: 64,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let mut renderer =
            Renderer::new(&device, Format::Rgba8Unorm).unwrap_or_else(|e| panic!("{e}"));
        let shape = Rect::new(10.0, 10.0, 40.0, 40.0);
        let radius = 12.0;
        let list = DrawList {
            size: Size::new(64.0, 64.0),
            scale: 1.0,
            time: 0.0,
            background: Color::BLACK,
            commands: vec![DrawCommand::Rect {
                rect: shape,
                clip: Rect::new(0.0, 0.0, 64.0, 64.0),
                color: Color::rgb(0.0, 0.0, 1.0),
                corner_radius: radius,
                border_width: 1.0,
                border_color: Color::WHITE.with_alpha(0.5),
            }],
        };
        renderer
            .draw(&list, &target, false)
            .unwrap_or_else(|e| panic!("{e}"));
        device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
        let mut pixels = vec![0u8; 64 * 64 * 4];
        target
            .read(0, &mut pixels)
            .unwrap_or_else(|e| panic!("{e}"));
        let distance = |x: f32, y: f32| {
            let half = 20.0;
            let qx = (x - 30.0).abs() - half + radius;
            let qy = (y - 30.0).abs() - half + radius;
            (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - radius
        };
        for y in 0..64 {
            for x in 0..64 {
                if distance(x as f32 + 0.5, y as f32 + 0.5) < -0.6 {
                    let blue = pixels[(y * 64 + x) * 4 + 2];
                    assert!(blue >= 250, "({x}, {y}) shows the background: blue {blue}");
                }
            }
        }
        assert!(device.validation_messages().is_empty());
    }

    g1_gpu::shader! {
        static TEST_CUSTOM_SHADER;

        struct CustomParams {
            viewport: vec2,
            size: vec2,
            rect: vec4,
            time: f32,
            corner_radius: f32,
            opacity: f32,
            srgb: f32,
            p0: vec4,
            p1: vec4,
        }

        #[push] static u: CustomParams;

        struct CustomOut {
            #[builtin(position)] pos: vec4,
            #[location(0)] uv: vec2,
        }

        #[vertex]
        fn vs() -> CustomOut {
            let i = vertex_index() % 6;
            let uv = vec2(
                select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
                select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
            );
            let p = u.rect.xy + u.rect.zw * uv;
            CustomOut {
                pos: vec4(p / u.viewport * 2.0 - vec2(1.0), 0.0, 1.0),
                uv: uv,
            }
        }

        #[fragment]
        fn fs(_v: CustomOut) -> vec4 {
            vec4(u.p0.x, u.p0.y, u.p0.z, 1.0)
        }
    }

    #[test]
    fn draws_a_custom_shader_on_a_vulkan_device() {
        let Some(device) = device() else { return };
        let target = device
            .create_texture(TextureOptions {
                width: 32,
                height: 32,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let mut renderer =
            Renderer::new(&device, Format::Rgba8Unorm).unwrap_or_else(|e| panic!("{e}"));
        let handle = Shader::register(&TEST_CUSTOM_SHADER, "vs", "fs");
        let list = DrawList {
            size: Size::new(32.0, 32.0),
            scale: 1.0,
            time: 1.5,
            background: Color::BLACK,
            commands: vec![DrawCommand::Shader {
                shader: handle,
                rect: Rect::new(4.0, 4.0, 20.0, 20.0),
                clip: Rect::new(0.0, 0.0, 16.0, 32.0),
                corner_radius: 0.0,
                opacity: 1.0,
                p0: [0.0, 1.0, 0.0, 0.0],
                p1: [0.0; 4],
            }],
        };
        renderer
            .draw(&list, &target, false)
            .unwrap_or_else(|e| panic!("{e}"));
        device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
        let mut pixels = vec![0u8; 32 * 32 * 4];
        target
            .read(0, &mut pixels)
            .unwrap_or_else(|e| panic!("{e}"));
        let at = |x: usize, y: usize| &pixels[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(at(10, 10), [0, 255, 0, 255], "inside shader rect");
        assert_eq!(at(20, 10), [0, 0, 0, 255], "clipped by scissor");
        assert_eq!(at(1, 1), [0, 0, 0, 255], "outside shader rect");
        assert!(device.validation_messages().is_empty());
    }

    #[test]
    fn glass_in_a_transparent_window_blurs_only_what_the_window_draws() {
        let area = Rect::new(20.0, 20.0, 40.0, 40.0);
        let full = Rect::new(0.0, 0.0, 100.0, 100.0);
        let fill = |rect: Rect, alpha: f32| DrawCommand::Rect {
            rect,
            clip: full,
            color: Color::rgba(1.0, 1.0, 1.0, alpha),
            corner_radius: 8.0,
            border_width: 1.0,
            border_color: Color::WHITE,
        };
        let detail = fill(Rect::new(30.0, 30.0, 4.0, 4.0), 1.0);
        let window = fill(full, 0.8);
        assert!(!covers_detail(&[], area));
        assert!(!covers_detail(std::slice::from_ref(&window), area));
        assert!(!covers_detail(
            &[window.clone(), fill(Rect::new(0.0, 0.0, 10.0, 10.0), 1.0)],
            area
        ));
        assert!(covers_detail(&[detail.clone(), window], area));
        // Hidden by an opaque box.
        assert!(!covers_detail(&[detail, fill(full, 1.0)], area));

        let Some(device) = device() else { return };
        let target = device
            .create_texture(TextureOptions {
                width: 64,
                height: 64,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let mut renderer =
            Renderer::new(&device, Format::Rgba8Unorm).unwrap_or_else(|e| panic!("{e}"));
        let clip = Rect::new(0.0, 0.0, 64.0, 64.0);
        let solid = |rect: Rect, color: Color| DrawCommand::Rect {
            rect,
            clip,
            color,
            corner_radius: 0.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        };
        let mut commands = vec![solid(clip, Color::rgba(0.0, 0.0, 1.0, 0.5))];
        // Stripes much finer than the blur.
        for i in 0..8 {
            let x = i as f32 * 8.0;
            commands.push(solid(
                Rect::new(x, 0.0, 4.0, 64.0),
                Color::rgb(1.0, 0.0, 0.0),
            ));
        }
        commands.push(DrawCommand::BackdropBlur {
            rect: Rect::new(8.0, 8.0, 48.0, 48.0),
            clip,
            corner_radius: 4.0,
            blur: 24.0,
            tint: Color::rgba(0.0, 0.0, 0.0, 0.2),
            rim_color: Color::TRANSPARENT,
        });
        let list = DrawList {
            size: Size::new(64.0, 64.0),
            scale: 1.0,
            time: 0.0,
            background: Color::BLACK,
            commands,
        };
        renderer
            .draw(&list, &target, true)
            .unwrap_or_else(|e| panic!("{e}"));
        device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
        let mut pixels = vec![0u8; 64 * 64 * 4];
        target
            .read(0, &mut pixels)
            .unwrap_or_else(|e| panic!("{e}"));
        let at = |x: usize| <[u8; 4]>::try_from(&pixels[(32 * 64 + x) * 4..][..4]).expect("four");
        let (on, off) = (at(34), at(38));
        for channel in 0..4 {
            let apart = on[channel].abs_diff(off[channel]);
            assert!(apart < 24, "stripes show through: {on:?} {off:?}");
        }
        // Half of it is opaque red and half see-through blue; the tint darkens and thickens it.
        assert!((180..=215).contains(&on[3]), "alpha {on:?}");
        assert!(on[..3].iter().all(|c| *c <= on[3]), "premultiplied {on:?}");
        assert_eq!(at(2), [255, 0, 0, 255], "outside the glass");
        assert!(
            device.validation_messages().is_empty(),
            "{:?}",
            device.validation_messages()
        );
    }

    #[test]
    fn draws_backdrop_blur_on_a_vulkan_device() {
        let Some(device) = device() else { return };
        let target = device
            .create_texture(TextureOptions {
                width: 64,
                height: 64,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let mut renderer =
            Renderer::new(&device, Format::Rgba8Unorm).unwrap_or_else(|e| panic!("{e}"));
        let full = Rect::new(0.0, 0.0, 64.0, 64.0);
        let list = DrawList {
            size: Size::new(64.0, 64.0),
            scale: 1.0,
            time: 0.0,
            background: Color::rgb(0.0, 0.0, 1.0),
            commands: vec![
                DrawCommand::Rect {
                    rect: Rect::new(0.0, 0.0, 32.0, 64.0),
                    clip: full,
                    color: Color::rgb(1.0, 0.0, 0.0),
                    corner_radius: 0.0,
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
                DrawCommand::BackdropBlur {
                    rect: Rect::new(16.0, 16.0, 32.0, 32.0),
                    clip: full,
                    corner_radius: 4.0,
                    blur: 16.0,
                    tint: Color::rgba(1.0, 1.0, 1.0, 0.2),
                    rim_color: Color::WHITE,
                },
            ],
        };
        renderer
            .draw(&list, &target, false)
            .unwrap_or_else(|e| panic!("{e}"));
        device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
        let mut pixels = vec![0u8; 64 * 64 * 4];
        target
            .read(0, &mut pixels)
            .unwrap_or_else(|e| panic!("{e}"));
        let mid = &pixels[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
        assert!(
            mid[0] > 40 && mid[2] > 40,
            "expected blurred red+blue mix, got {mid:?}"
        );
        assert!(
            device.validation_messages().is_empty(),
            "{:?}",
            device.validation_messages()
        );
    }
}
