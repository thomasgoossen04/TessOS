//! The glyph atlas: rasterized glyphs packed into one single-channel bitmap in shelves (rows of
//! glyphs as tall as the tallest one in them). The renderer uploads the bitmap when it changed.

use g1_core::HashMap;

use crate::text::raster::{hint_vertical, rasterize};
use crate::text::ttf::Outline;
use crate::text::{Font, face};

/// A glyph at a size and horizontal offset in quarter pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub(crate) font: Font,
    pub(crate) glyph: u16,
    quarter_px: u32,
    phase: u8,
}

impl GlyphKey {
    /// Returns the cache key and the whole-pixel pen for its bitmap.
    pub(crate) fn positioned(font: Font, glyph: u16, size_px: f32, x: f32) -> (GlyphKey, f32) {
        let quarters = (x * 4.0).round() as i32;
        let key = GlyphKey {
            font,
            glyph,
            quarter_px: (size_px * 4.0).round().max(1.0) as u32,
            phase: quarters.rem_euclid(4) as u8,
        };
        (key, quarters.div_euclid(4) as f32)
    }
}

/// Where a glyph's bitmap is in the atlas, and its offset from the pen (`top` is up from the
/// baseline), in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Slot {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) left: i32,
    pub(crate) top: i32,
}

/// The atlas has no room for another glyph.
#[derive(Debug, PartialEq)]
pub(crate) struct Full;

pub(crate) const MAX_SIZE: u32 = 4096;

pub(crate) struct Atlas {
    pub(crate) size: u32,
    pub(crate) pixels: Vec<u8>,
    pub(crate) dirty: bool,
    glyphs: HashMap<GlyphKey, Option<Slot>>,
    shelf_x: u32,
    shelf_y: u32,
    shelf_height: u32,
    outline: Outline,
}

impl Atlas {
    pub(crate) fn new(size: u32) -> Atlas {
        Atlas {
            size,
            pixels: vec![0; (size * size) as usize],
            dirty: true,
            glyphs: HashMap::default(),
            shelf_x: 0,
            shelf_y: 0,
            shelf_height: 0,
            outline: Outline::default(),
        }
    }

    /// The glyph's slot, rasterizing it on first use; None for a glyph with nothing to draw.
    pub(crate) fn get(&mut self, key: GlyphKey) -> Result<Option<Slot>, Full> {
        if let Some(&slot) = self.glyphs.get(&key) {
            return Ok(slot);
        }
        let font = face(key.font);
        self.outline.points.clear();
        self.outline.ends.clear();
        font.outline(key.glyph, &mut self.outline);
        let px = key.quarter_px as f32 / 4.0;
        hint_vertical(&mut self.outline, font, px);
        let mut bitmap = rasterize(
            &self.outline,
            px / font.units_per_em,
            f32::from(key.phase) / 4.0,
        );
        if bitmap.width == 0 {
            self.glyphs.insert(key, None);
            return Ok(None);
        }
        let (x, y) = self.place(bitmap.width, bitmap.height).ok_or(Full)?;
        let boost = weight_boost(px, font.fixed_pitch);
        for pixel in &mut bitmap.pixels {
            *pixel = glyph_coverage(*pixel, boost);
        }
        for row in 0..bitmap.height {
            let src = (row * bitmap.width) as usize;
            let dst = ((y + row) * self.size + x) as usize;
            self.pixels[dst..dst + bitmap.width as usize]
                .copy_from_slice(&bitmap.pixels[src..src + bitmap.width as usize]);
        }
        self.dirty = true;
        let slot = Slot {
            x,
            y,
            width: bitmap.width,
            height: bitmap.height,
            left: bitmap.left,
            top: bitmap.top,
        };
        self.glyphs.insert(key, Some(slot));
        Ok(Some(slot))
    }

    fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width > self.size {
            return None;
        }
        if self.shelf_x + width > self.size {
            self.shelf_y += self.shelf_height;
            self.shelf_x = 0;
            self.shelf_height = 0;
        }
        if self.shelf_y + height > self.size {
            return None;
        }
        let at = (self.shelf_x, self.shelf_y);
        self.shelf_x += width;
        self.shelf_height = self.shelf_height.max(height);
        Some(at)
    }

    /// Empties the atlas, doubling it (up to `MAX_SIZE`) so the glyphs of one frame fit.
    pub(crate) fn reset_larger(&mut self) {
        *self = Atlas::new((self.size * 2).min(MAX_SIZE));
    }
}

fn weight_boost(px: f32, fixed_pitch: bool) -> f32 {
    let strength = if fixed_pitch { 0.52 } else { 0.36 };
    strength * ((24.0 - px) / 10.0).clamp(0.0, 1.0)
}

/// Increase contrast and give partially covered strokes more weight at small sizes.
fn glyph_coverage(pixel: u8, boost: f32) -> u8 {
    let c = f32::from(pixel) / 255.0;
    let smooth = c * c * (3.0 - 2.0 * c);
    let coverage = 0.75 * c + 0.25 * smooth + boost * c * (1.0 - c);
    (coverage * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char, px: f32) -> GlyphKey {
        GlyphKey::positioned(Font::REGULAR, face(Font::REGULAR).glyph_index(c), px, 0.0).0
    }

    #[test]
    fn rasterizes_a_glyph_once_and_reuses_its_slot() {
        let mut atlas = Atlas::new(256);
        let a = atlas.get(key('a', 14.0)).expect("fits").expect("visible");
        atlas.dirty = false;
        assert_eq!(atlas.get(key('a', 14.0)), Ok(Some(a)));
        assert!(!atlas.dirty);
        let b = atlas.get(key('b', 14.0)).expect("fits").expect("visible");
        assert!(b.x >= a.x + a.width || b.y >= a.y + a.height);
        assert!(atlas.dirty);
    }

    #[test]
    fn horizontal_offsets_wrap_and_share_slots_across_whole_pixels() {
        let at = |x| GlyphKey::positioned(Font::REGULAR, 1, 14.0, x);
        let (key, pen) = at(-0.3);
        assert_eq!((key.phase, pen), (3, -1.0));
        assert_eq!(at(10.75), (key, 10.0));
        assert_eq!(at(10.95), (at(0.0).0, 11.0));
        assert_ne!(key, at(0.0).0);
    }

    #[test]
    fn small_text_gains_weight_without_filling_empty_pixels() {
        let regular = weight_boost(12.0, false);
        let mono = weight_boost(12.0, true);
        assert!(glyph_coverage(128, regular) > 128);
        assert!(glyph_coverage(128, mono) > glyph_coverage(128, regular));
        assert!(weight_boost(18.0, true) < mono);
        for boost in [regular, mono] {
            assert_eq!(glyph_coverage(0, boost), 0);
            assert_eq!(glyph_coverage(255, boost), 255);
            for c in 1..=255 {
                assert!(glyph_coverage(c - 1, boost) <= glyph_coverage(c, boost));
            }
        }
    }

    #[test]
    fn sharpening_keeps_opposite_edges_balanced() {
        let sharpen_coverage = |c| glyph_coverage(c, weight_boost(24.0, true));
        assert_eq!([0, 128, 255].map(sharpen_coverage), [0, 128, 255]);
        assert!(sharpen_coverage(64) < 64);
        for c in 0..=127 {
            assert_eq!(sharpen_coverage(c) + sharpen_coverage(255 - c), 255);
        }
    }

    #[test]
    fn spaces_have_no_slot() {
        let mut atlas = Atlas::new(64);
        assert_eq!(atlas.get(key(' ', 14.0)), Ok(None));
    }

    #[test]
    fn reports_when_full_and_grows_on_reset() {
        let mut atlas = Atlas::new(32);
        let mut result = Ok(None);
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ".chars() {
            result = atlas.get(key(c, 24.0));
            if result.is_err() {
                break;
            }
        }
        assert_eq!(result, Err(Full));
        atlas.reset_larger();
        assert_eq!(atlas.size, 64);
        assert!(atlas.get(key('A', 24.0)).is_ok());
    }
}
