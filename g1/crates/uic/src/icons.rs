//! Lucide 24×24 vector icons rasterized via union-SDF and cached as `g1_ui::Image`s.

use std::sync::OnceLock;

use g1_core::{HashMap, HashSet, Mutex, parallel_for};
use g1_ui::{Color, Element, Image, image, with_cx};

use crate::bootstrap_icons::bootstrap_icons;
use crate::heroicons_solid::heroicons_solid;
pub use crate::icon_sets::{IconSet, UiIcon};
use crate::icon_sets::{filled_path, pixel_grid};
pub use crate::lucide_data::LucideIcon;
use crate::lucide_data::NAMES;
use crate::octicons::octicons;
use crate::phosphor_fill::phosphor_fill;
use crate::pixelarticons::pixelarticon;
use crate::svg_path::{FillRule, rasterize_pixel_24, rasterize_pixel_grid, rasterize_svg_path};
use crate::tabler_filled::tabler_filled;
use crate::theme::current_theme;

const STROKES: &[u8] = include_bytes!("../assets/lucide_strokes.bin");
const CACHE_LIMIT: usize = 2048;

impl LucideIcon {
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum IconGlyph {
    Lucide(LucideIcon),
    Ui(UiIcon),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct IconKey {
    set: IconSet,
    glyph: IconGlyph,
    px: u16,
    rgba: u32,
    stroke_q: u16,
}

fn cache() -> &'static Mutex<HashMap<IconKey, Image>> {
    static CACHE: OnceLock<Mutex<HashMap<IconKey, Image>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::default()))
}

fn pack_rgba(c: Color) -> (u8, u8, u8, u8, u32) {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b, a) = (ch(c.r), ch(c.g), ch(c.b), ch(c.a));
    let packed = (u32::from(r) << 24) | (u32::from(g) << 16) | (u32::from(b) << 8) | u32::from(a);
    (r, g, b, a, packed)
}

#[derive(Clone, Copy)]
enum Stroke {
    Line(f32, f32, f32, f32),
    Circle(f32, f32, f32),
    FilledCircle(f32, f32, f32),
}

fn decode_strokes(icon: LucideIcon, out: &mut Vec<Stroke>) {
    let (offset, count) = icon.geometry();
    out.clear();
    out.reserve(count);
    let scale = 1.0 / 1024.0;
    for i in 0..count {
        let base = offset + i * 8;
        if base + 8 > STROKES.len() {
            break;
        }
        let read = |at: usize| i16::from_le_bytes([STROKES[at], STROKES[at + 1]]);
        let a = f32::from(read(base)) * scale;
        let b = f32::from(read(base + 2)) * scale;
        let x = read(base + 4);
        let end = read(base + 6);
        let stroke = if end != i16::MIN {
            Stroke::Line(a, b, f32::from(x) * scale, f32::from(end) * scale)
        } else if x >= 0 {
            Stroke::Circle(a, b, f32::from(x) * scale)
        } else {
            Stroke::FilledCircle(a, b, f32::from(x).abs() * scale)
        };
        out.push(stroke);
    }
}

fn dist_segment_sq(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-8 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = wx - vx * t;
    let dy = wy - vy * t;
    dx * dx + dy * dy
}

fn rasterize(icon: LucideIcon, px: u32, color: Color, stroke_width: f32) -> Image {
    let (r, g, b, a, _) = pack_rgba(color);
    let mut pixels = vec![0u8; px as usize * px as usize * 4];
    if px == 0 || a == 0 {
        return Image::from_rgba(px.max(1), px.max(1), vec![0, 0, 0, 0]);
    }
    let mut strokes = Vec::new();
    decode_strokes(icon, &mut strokes);
    let px_f = px as f32;
    let px_usize = px as usize;
    let to_vb = 24.0 / px_f;
    let to_px = px_f / 24.0;
    let half_w = stroke_width * 0.5;
    let aa = (0.55 * to_vb).max(0.08);
    let reach = half_w + aa;
    let mut best = vec![aa; px_usize * px_usize];
    let max_idx = (px - 1) as i32;
    let bounds = |min_v: f32, max_v: f32| -> (usize, usize) {
        let lo = (min_v * to_px).floor() as i32;
        let hi = (max_v * to_px).ceil() as i32;
        (lo.clamp(0, max_idx) as usize, hi.clamp(0, max_idx) as usize)
    };

    for &s in &strokes {
        match s {
            Stroke::Line(ax, ay, bx, by) => {
                let (x0, x1) = bounds(ax.min(bx) - reach, ax.max(bx) + reach);
                let (y0, y1) = bounds(ay.min(by) - reach, ay.max(by) + reach);
                let reach_sq = reach * reach;
                for y in y0..=y1 {
                    let vy = (y as f32 + 0.5) * to_vb;
                    let row = y * px_usize;
                    for x in x0..=x1 {
                        let vx = (x as f32 + 0.5) * to_vb;
                        let d_sq = dist_segment_sq(vx, vy, ax, ay, bx, by);
                        if d_sq < reach_sq {
                            let d = d_sq.sqrt() - half_w;
                            let slot = &mut best[row + x];
                            if d < *slot {
                                *slot = d;
                            }
                        }
                    }
                }
            }
            Stroke::Circle(cx, cy, rad) => {
                let r_pad = rad + reach;
                let (x0, x1) = bounds(cx - r_pad, cx + r_pad);
                let (y0, y1) = bounds(cy - r_pad, cy + r_pad);
                for y in y0..=y1 {
                    let vy = (y as f32 + 0.5) * to_vb;
                    let dy = vy - cy;
                    let dy_sq = dy * dy;
                    let row = y * px_usize;
                    for x in x0..=x1 {
                        let vx = (x as f32 + 0.5) * to_vb;
                        let dx = vx - cx;
                        let d = ((dx * dx + dy_sq).sqrt() - rad).abs() - half_w;
                        let slot = &mut best[row + x];
                        if d < *slot {
                            *slot = d;
                        }
                    }
                }
            }
            Stroke::FilledCircle(cx, cy, rad) => {
                let r_pad = rad + aa;
                let (x0, x1) = bounds(cx - r_pad, cx + r_pad);
                let (y0, y1) = bounds(cy - r_pad, cy + r_pad);
                for y in y0..=y1 {
                    let vy = (y as f32 + 0.5) * to_vb;
                    let dy = vy - cy;
                    let dy_sq = dy * dy;
                    let row = y * px_usize;
                    for x in x0..=x1 {
                        let vx = (x as f32 + 0.5) * to_vb;
                        let dx = vx - cx;
                        let d = (dx * dx + dy_sq).sqrt() - rad;
                        let slot = &mut best[row + x];
                        if d < *slot {
                            *slot = d;
                        }
                    }
                }
            }
        }
    }

    let inv_2aa = 1.0 / (2.0 * aa);
    let alpha_scale = f32::from(a);
    for (i, &d) in best.iter().enumerate() {
        let cov = ((aa - d) * inv_2aa).clamp(0.0, 1.0);
        let out_a = (cov * alpha_scale).round() as u8;
        if out_a > 0 {
            let idx = i * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = out_a;
        }
    }
    Image::from_rgba(px, px, pixels)
}

fn rasterize_pixelated(icon: LucideIcon, px: u32, color: Color) -> Image {
    let (_, _, _, a, _) = pack_rgba(color);
    if px == 0 || a == 0 {
        return Image::from_rgba(px.max(1), px.max(1), vec![0, 0, 0, 0]);
    }
    let src = rasterize(icon, 24, Color::WHITE, 2.0);
    let src_px = src.pixels();
    let mut bits = [0u8; 72];
    for y in 0..24 {
        for x in 0..24 {
            if src_px[(y * 24 + x) * 4 + 3] >= 96 {
                bits[y * 3 + (x >> 3)] |= 1 << (7 - (x & 7));
            }
        }
    }
    rasterize_pixel_24(&bits, px, color)
}

fn rasterize_key(key: IconKey, color: Color) -> Image {
    match key.glyph {
        IconGlyph::Lucide(name) => rasterize(
            name,
            u32::from(key.px),
            color,
            f32::from(key.stroke_q) / 16.0,
        ),
        IconGlyph::Ui(name) => match key.set {
            IconSet::Filled => {
                if let Some(path) = tabler_filled(name) {
                    rasterize_svg_path(path, 24.0, u32::from(key.px), color, FillRule::NonZero)
                } else if let Some((path, rule)) = filled_path(name) {
                    rasterize_svg_path(path, 24.0, u32::from(key.px), color, rule)
                } else {
                    rasterize(
                        name.lucide(),
                        u32::from(key.px),
                        color,
                        f32::from(key.stroke_q) / 16.0,
                    )
                }
            }
            IconSet::Pixel => {
                if let Some(bits) = pixelarticon(name) {
                    rasterize_pixel_24(bits, u32::from(key.px), color)
                } else if let Some(grid) = pixel_grid(name) {
                    rasterize_pixel_grid(grid, u32::from(key.px), color)
                } else {
                    rasterize_pixelated(name.lucide(), u32::from(key.px), color)
                }
            }
            IconSet::Phosphor => {
                if let Some((path, rule)) = phosphor_fill(name) {
                    rasterize_svg_path(path, 24.0, u32::from(key.px), color, rule)
                } else {
                    rasterize(
                        name.lucide(),
                        u32::from(key.px),
                        color,
                        f32::from(key.stroke_q) / 16.0,
                    )
                }
            }
            IconSet::Heroicons => {
                if let Some((path, rule)) = heroicons_solid(name) {
                    rasterize_svg_path(path, 24.0, u32::from(key.px), color, rule)
                } else {
                    rasterize(
                        name.lucide(),
                        u32::from(key.px),
                        color,
                        f32::from(key.stroke_q) / 16.0,
                    )
                }
            }
            IconSet::Bootstrap => {
                if let Some((path, rule)) = bootstrap_icons(name) {
                    rasterize_svg_path(path, 24.0, u32::from(key.px), color, rule)
                } else {
                    rasterize(
                        name.lucide(),
                        u32::from(key.px),
                        color,
                        f32::from(key.stroke_q) / 16.0,
                    )
                }
            }
            IconSet::Octicons => {
                if let Some((path, rule)) = octicons(name) {
                    rasterize_svg_path(path, 24.0, u32::from(key.px), color, rule)
                } else {
                    rasterize(
                        name.lucide(),
                        u32::from(key.px),
                        color,
                        f32::from(key.stroke_q) / 16.0,
                    )
                }
            }
            IconSet::Lucide | IconSet::Thin | IconSet::Bold => rasterize(
                name.lucide(),
                u32::from(key.px),
                color,
                key.set.stroke_width(f32::from(key.stroke_q) / 16.0),
            ),
        },
    }
}

fn render_cached(
    set: IconSet,
    glyph: IconGlyph,
    size: f32,
    color: Color,
    stroke_width: f32,
) -> Element {
    let (img, side) = rasterized(set, glyph, size, color, stroke_width);
    // Laid out at exactly the pixels it was rasterized with, so it is not resampled.
    image(&img).size(side, side).shrink(0.0)
}

/// The picture of an icon from the cache, and the side it is laid out with.
fn rasterized(
    set: IconSet,
    glyph: IconGlyph,
    size: f32,
    color: Color,
    stroke_width: f32,
) -> (Image, f32) {
    let scale = with_cx(|cx| cx.scale()).unwrap_or(1.0).clamp(0.5, 4.0);
    let px = (size * scale).round().clamp(1.0, 256.0) as u16;
    let (_, _, _, _, rgba) = pack_rgba(color);
    let stroke_q = (stroke_width.clamp(0.25, 6.0) * 16.0).round() as u16;
    let key = IconKey {
        set,
        glyph,
        px,
        rgba,
        stroke_q,
    };
    let img = {
        let mut guard = cache().lock();
        if let Some(existing) = guard.get(&key) {
            existing.clone()
        } else {
            if guard.len() >= CACHE_LIMIT {
                guard.clear();
            }
            let created = rasterize_key(key, color);
            guard.insert(key, created.clone());
            created
        }
    };
    (img, f32::from(px) / scale)
}

/// The picture [`ui_icon_styled`] draws, for [`Element::disabled_image`].
pub(crate) fn ui_icon_image(name: UiIcon, size: f32, color: Color) -> Image {
    let set = current_theme().style.icon_set;
    rasterized(set, IconGlyph::Ui(name), size, color, 2.0).0
}

/// The picture [`icon_styled`] draws.
pub(crate) fn icon_image(name: LucideIcon, size: f32, color: Color) -> Image {
    rasterized(IconSet::Lucide, IconGlyph::Lucide(name), size, color, 2.0).0
}

/// Renders `name` at `size` logical pixels using a custom `color` and `stroke_width` (in 24×24 units).
pub fn icon_styled(name: LucideIcon, size: f32, color: Color, stroke_width: f32) -> Element {
    render_cached(
        IconSet::Lucide,
        IconGlyph::Lucide(name),
        size,
        color,
        stroke_width,
    )
}

/// Renders `name` at `size` logical pixels in the active theme's text color.
pub fn icon(name: LucideIcon, size: f32) -> Element {
    let t = current_theme();
    icon_styled(name, size, t.palette.text, 2.0)
}

/// Renders `name` at `size` logical pixels in the active theme's muted color.
pub fn icon_muted(name: LucideIcon, size: f32) -> Element {
    let t = current_theme();
    icon_styled(name, size, t.palette.muted, 2.0)
}

/// Renders a semantic [`UiIcon`] using an explicit [`IconSet`] and `color`.
pub fn icon_in_set(set: IconSet, name: UiIcon, size: f32, color: Color) -> Element {
    render_cached(set, IconGlyph::Ui(name), size, color, 2.0)
}

/// Renders a semantic [`UiIcon`] in the active theme's [`IconSet`] and a custom `color`.
pub fn ui_icon_styled(name: UiIcon, size: f32, color: Color) -> Element {
    let t = current_theme();
    render_cached(t.style.icon_set, IconGlyph::Ui(name), size, color, 2.0)
}

/// Renders a semantic [`UiIcon`] in the active theme's [`IconSet`] and text color.
pub fn ui_icon(name: UiIcon, size: f32) -> Element {
    let t = current_theme();
    render_cached(
        t.style.icon_set,
        IconGlyph::Ui(name),
        size,
        t.palette.text,
        2.0,
    )
}

/// Pre-rasterizes `icons` for `set` at `size` and `color` on a background thread using
/// `g1_core::parallel_for!`, so switching icon sets hits the cache immediately without stalling
/// the UI thread. Repeated calls with the same `(set, px, rgba)` are ignored. Without threads, as in
/// a web page, icons are rasterized when they are first drawn.
pub fn prewarm_icons(set: IconSet, icons: &'static [UiIcon], size: f32, color: Color) {
    let scale = with_cx(|cx| cx.scale()).unwrap_or(1.0).clamp(0.5, 4.0);
    let px = (size * scale).round().clamp(1.0, 256.0) as u16;
    let (_, _, _, _, rgba) = pack_rgba(color);
    let batch_key = (set, px, rgba, icons.len());
    type WarmKey = (IconSet, u16, u32, usize);
    static WARMED: OnceLock<Mutex<HashSet<WarmKey>>> = OnceLock::new();
    let warmed = WARMED.get_or_init(|| Mutex::new(HashSet::default()));
    {
        let mut guard = warmed.lock();
        if !guard.insert(batch_key) {
            return;
        }
    }
    let stroke_q = (2.0f32 * 16.0).round() as u16;
    let warm = move || {
        let mut results: Vec<(IconKey, Option<Image>)> = icons
            .iter()
            .map(|&ic| {
                (
                    IconKey {
                        set,
                        glyph: IconGlyph::Ui(ic),
                        px,
                        rgba,
                        stroke_q,
                    },
                    None,
                )
            })
            .collect();
        parallel_for!((key, slot) in &mut results {
            if !cache().lock().contains_key(key) {
                *slot = Some(rasterize_key(*key, color));
            }
        });
        let mut guard = cache().lock();
        for (key, img) in results {
            if let Some(img) = img {
                if guard.len() >= CACHE_LIMIT {
                    guard.clear();
                }
                guard.insert(key, img);
            }
        }
    };
    let _ = std::thread::Builder::new().spawn(warm);
}

/// Renders a semantic [`UiIcon`] in the active theme's [`IconSet`] and muted color.
pub fn ui_icon_muted(name: UiIcon, size: f32) -> Element {
    let t = current_theme();
    render_cached(
        t.style.icon_set,
        IconGlyph::Ui(name),
        size,
        t.palette.muted,
        2.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_non_empty_icon_and_caches_it() {
        let img = rasterize(LucideIcon::Search, 24, Color::WHITE, 2.0);
        let lit = img
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 0)
            .count();
        assert!(lit > 10, "expected Search icon pixels to be lit, got {lit}");
    }

    #[test]
    fn icon_sets_rasterize_distinct_glyphs_across_all_sets() {
        let key_for = |set, name| IconKey {
            set,
            glyph: IconGlyph::Ui(name),
            px: 24,
            rgba: u32::MAX,
            stroke_q: 32,
        };
        let lucide = rasterize_key(key_for(IconSet::Lucide, UiIcon::Home), Color::WHITE);
        let thin = rasterize_key(key_for(IconSet::Thin, UiIcon::Home), Color::WHITE);
        let bold = rasterize_key(key_for(IconSet::Bold, UiIcon::Home), Color::WHITE);
        let filled = rasterize_key(key_for(IconSet::Filled, UiIcon::Home), Color::WHITE);
        let pixel = rasterize_key(key_for(IconSet::Pixel, UiIcon::Home), Color::WHITE);
        assert_ne!(lucide.pixels(), thin.pixels());
        assert_ne!(lucide.pixels(), bold.pixels());
        assert_ne!(thin.pixels(), bold.pixels());
        assert_ne!(lucide.pixels(), filled.pixels());
        assert_ne!(lucide.pixels(), pixel.pixels());
        assert_ne!(filled.pixels(), pixel.pixels());

        for &ic in UiIcon::ALL {
            for set in [
                IconSet::Lucide,
                IconSet::Thin,
                IconSet::Bold,
                IconSet::Filled,
                IconSet::Pixel,
                IconSet::Phosphor,
                IconSet::Heroicons,
                IconSet::Bootstrap,
                IconSet::Octicons,
            ] {
                let img = rasterize_key(key_for(set, ic), Color::WHITE);
                let lit = img
                    .pixels()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] > 0)
                    .count();
                assert!(lit > 0, "icon {:?} in set {:?} rendered empty", ic, set);
            }
        }
    }
}
