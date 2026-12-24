//! A TrueType reader: the tables needed to map characters to glyphs, measure them and get their
//! outlines (`cmap`, `head`, `hhea`, `hmtx`, `maxp`, `loca`, `glyf`). Outlines come out as contours
//! of on- and off-curve points in font units, y up.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OutlinePoint {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) on_curve: bool,
}

/// Contours of a glyph: `ends[i]` is one past the last point of contour `i`.
#[derive(Default, Debug)]
pub(crate) struct Outline {
    pub(crate) points: Vec<OutlinePoint>,
    pub(crate) ends: Vec<usize>,
}

pub(crate) struct Face {
    data: &'static [u8],
    pub(crate) units_per_em: f32,
    pub(crate) fixed_pitch: bool,
    pub(crate) ascender: f32,
    pub(crate) descender: f32,
    num_glyphs: u16,
    num_h_metrics: u16,
    long_loca: bool,
    cmap: usize,
    cmap_format: u16,
    loca: usize,
    glyf: usize,
    hmtx: usize,
    /// The glyphs of ASCII, which most text is.
    ascii: [u16; 128],
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn i16_at(data: &[u8], at: usize) -> Option<i16> {
    u16_at(data, at).map(|v| v as i16)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn f2dot14(data: &[u8], at: usize) -> Option<f32> {
    i16_at(data, at).map(|v| f32::from(v) / 16384.0)
}

pub(super) fn find_table(data: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let count = usize::from(u16_at(data, 4)?);
    (0..count).find_map(|i| {
        let record = 12 + 16 * i;
        (data.get(record..record + 4)? == tag).then_some(())?;
        usize::try_from(u32_at(data, record + 8)?).ok()
    })
}

/// The best Unicode subtable: format 12 (full Unicode) over format 4 (BMP).
fn find_cmap(data: &[u8], cmap: usize) -> Option<(usize, u16)> {
    let count = usize::from(u16_at(data, cmap + 2)?);
    let mut best: Option<(usize, u16)> = None;
    for i in 0..count {
        let record = cmap + 4 + 8 * i;
        let platform = u16_at(data, record)?;
        let encoding = u16_at(data, record + 2)?;
        let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
        if !unicode {
            continue;
        }
        let table = cmap + usize::try_from(u32_at(data, record + 4)?).ok()?;
        let format = u16_at(data, table)?;
        let better = match best {
            None => format == 4 || format == 12,
            Some((_, current)) => format == 12 && current == 4,
        };
        if better {
            best = Some((table, format));
        }
    }
    best
}

impl Face {
    /// Reads a TrueType font. None when it lacks a table this reader needs (CFF fonts, for one).
    pub(crate) fn parse(data: &'static [u8]) -> Option<Face> {
        let head = find_table(data, b"head")?;
        let hhea = find_table(data, b"hhea")?;
        let maxp = find_table(data, b"maxp")?;
        let (cmap, cmap_format) = find_cmap(data, find_table(data, b"cmap")?)?;
        let mut face = Face {
            data,
            units_per_em: f32::from(u16_at(data, head + 18)?.max(1)),
            fixed_pitch: find_table(data, b"post")
                .and_then(|post| u32_at(data, post + 12))
                .is_some_and(|pitch| pitch != 0),
            long_loca: i16_at(data, head + 50)? == 1,
            ascender: f32::from(i16_at(data, hhea + 4)?),
            descender: f32::from(i16_at(data, hhea + 6)?),
            num_h_metrics: u16_at(data, hhea + 34)?.max(1),
            num_glyphs: u16_at(data, maxp + 4)?,
            cmap,
            cmap_format,
            loca: find_table(data, b"loca")?,
            glyf: find_table(data, b"glyf")?,
            hmtx: find_table(data, b"hmtx")?,
            ascii: [0; 128],
        };
        face.ascii = std::array::from_fn(|code| face.look_up(code as u32));
        Some(face)
    }

    /// The glyph for `c`, or 0 (the missing-glyph box) when the font has none.
    pub(crate) fn glyph_index(&self, c: char) -> u16 {
        let code = u32::from(c);
        match self.ascii.get(code as usize) {
            Some(&glyph) => glyph,
            None => self.look_up(code),
        }
    }

    fn look_up(&self, code: u32) -> u16 {
        let found = match self.cmap_format {
            4 => self.lookup_format4(code),
            _ => self.lookup_format12(code),
        };
        found.unwrap_or(0)
    }

    fn lookup_format4(&self, code: u32) -> Option<u16> {
        let data = self.data;
        let code = u16::try_from(code).ok()?;
        let table = self.cmap;
        let segments = usize::from(u16_at(data, table + 6)? / 2);
        let ends = table + 14;
        let starts = ends + 2 * segments + 2;
        let deltas = starts + 2 * segments;
        let offsets = deltas + 2 * segments;
        let (mut lo, mut hi) = (0, segments);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if u16_at(data, ends + 2 * mid)? < code {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let segment = lo;
        if segment >= segments || u16_at(data, starts + 2 * segment)? > code {
            return None;
        }
        let start = u16_at(data, starts + 2 * segment)?;
        let delta = u16_at(data, deltas + 2 * segment)?;
        let range_offset = u16_at(data, offsets + 2 * segment)?;
        if range_offset == 0 {
            return Some(code.wrapping_add(delta));
        }
        let at = offsets + 2 * segment + usize::from(range_offset) + 2 * usize::from(code - start);
        let glyph = u16_at(data, at)?;
        (glyph != 0).then(|| glyph.wrapping_add(delta))
    }

    fn lookup_format12(&self, code: u32) -> Option<u16> {
        let data = self.data;
        let groups = usize::try_from(u32_at(data, self.cmap + 12)?).ok()?;
        let (mut lo, mut hi) = (0, groups);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let group = self.cmap + 16 + 12 * mid;
            let start = u32_at(data, group)?;
            let end = u32_at(data, group + 4)?;
            if code < start {
                hi = mid;
            } else if code > end {
                lo = mid + 1;
            } else {
                let glyph = u32_at(data, group + 8)? + (code - start);
                return u16::try_from(glyph).ok();
            }
        }
        None
    }

    /// Horizontal advance of `glyph` in font units.
    pub(crate) fn advance(&self, glyph: u16) -> f32 {
        let index = glyph.min(self.num_h_metrics - 1);
        u16_at(self.data, self.hmtx + 4 * usize::from(index)).map_or(0.0, f32::from)
    }

    fn glyph_range(&self, glyph: u16) -> Option<(usize, usize)> {
        if glyph >= self.num_glyphs {
            return None;
        }
        let i = usize::from(glyph);
        let (start, end) = if self.long_loca {
            (
                usize::try_from(u32_at(self.data, self.loca + 4 * i)?).ok()?,
                usize::try_from(u32_at(self.data, self.loca + 4 * i + 4)?).ok()?,
            )
        } else {
            (
                2 * usize::from(u16_at(self.data, self.loca + 2 * i)?),
                2 * usize::from(u16_at(self.data, self.loca + 2 * i + 2)?),
            )
        };
        (end > start).then_some((self.glyf + start, self.glyf + end))
    }

    /// Top of a reference glyph above the baseline, in font units.
    pub(crate) fn glyph_top(&self, c: char) -> Option<f32> {
        let glyph = self.glyph_index(c);
        if glyph == 0 {
            return None;
        }
        let (start, end) = self.glyph_range(glyph)?;
        let top = i16_at(self.data.get(start..end)?, 8)?;
        (top > 0).then_some(f32::from(top))
    }

    /// Appends the contours of `glyph` to `out`. A glyph without contours (a space) adds none.
    pub(crate) fn outline(&self, glyph: u16, out: &mut Outline) {
        self.outline_transformed(glyph, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], out, 0);
    }

    fn outline_transformed(&self, glyph: u16, m: [f32; 6], out: &mut Outline, depth: u32) {
        if depth > 8 {
            return;
        }
        let Some((start, end)) = self.glyph_range(glyph) else {
            return;
        };
        let Some(contours) = i16_at(self.data, start) else {
            return;
        };
        let glyph_data = &self.data[start..end.min(self.data.len())];
        if contours >= 0 {
            let before = (out.points.len(), out.ends.len());
            if read_simple(glyph_data, contours as usize, m, out).is_none() {
                out.points.truncate(before.0);
                out.ends.truncate(before.1);
            }
        } else {
            self.read_composite(glyph_data, m, out, depth);
        }
    }

    fn read_composite(&self, data: &[u8], m: [f32; 6], out: &mut Outline, depth: u32) {
        const ARG_WORDS: u16 = 1;
        const ARGS_ARE_XY: u16 = 2;
        const HAVE_SCALE: u16 = 8;
        const MORE: u16 = 0x20;
        const XY_SCALE: u16 = 0x40;
        const TWO_BY_TWO: u16 = 0x80;
        let mut at = 10;
        loop {
            let Some((flags, child)) = u16_at(data, at).zip(u16_at(data, at + 2)) else {
                return;
            };
            at += 4;
            let (dx, dy) = if flags & ARG_WORDS != 0 {
                let args = i16_at(data, at).zip(i16_at(data, at + 2));
                at += 4;
                args.map_or((0.0, 0.0), |(x, y)| (f32::from(x), f32::from(y)))
            } else {
                let args = data.get(at).zip(data.get(at + 1));
                at += 2;
                args.map_or((0.0, 0.0), |(&x, &y)| {
                    (f32::from(x as i8), f32::from(y as i8))
                })
            };
            let (dx, dy) = if flags & ARGS_ARE_XY != 0 {
                (dx, dy)
            } else {
                (0.0, 0.0)
            };
            let mut c = [1.0, 0.0, 0.0, 1.0];
            if flags & HAVE_SCALE != 0 {
                let s = f2dot14(data, at).unwrap_or(1.0);
                c = [s, 0.0, 0.0, s];
                at += 2;
            } else if flags & XY_SCALE != 0 {
                c[0] = f2dot14(data, at).unwrap_or(1.0);
                c[3] = f2dot14(data, at + 2).unwrap_or(1.0);
                at += 4;
            } else if flags & TWO_BY_TWO != 0 {
                for (i, value) in c.iter_mut().enumerate() {
                    *value = f2dot14(data, at + 2 * i).unwrap_or(0.0);
                }
                at += 8;
            }
            let child_m = [
                m[0] * c[0] + m[2] * c[1],
                m[1] * c[0] + m[3] * c[1],
                m[0] * c[2] + m[2] * c[3],
                m[1] * c[2] + m[3] * c[3],
                m[0] * dx + m[2] * dy + m[4],
                m[1] * dx + m[3] * dy + m[5],
            ];
            self.outline_transformed(child, child_m, out, depth + 1);
            if flags & MORE == 0 {
                return;
            }
        }
    }
}

fn read_simple(data: &[u8], contours: usize, m: [f32; 6], out: &mut Outline) -> Option<()> {
    const ON_CURVE: u8 = 1;
    const X_SHORT: u8 = 2;
    const Y_SHORT: u8 = 4;
    const REPEAT: u8 = 8;
    const X_SAME_OR_POSITIVE: u8 = 16;
    const Y_SAME_OR_POSITIVE: u8 = 32;
    if contours == 0 {
        return Some(());
    }
    let mut ends = Vec::with_capacity(contours);
    for i in 0..contours {
        ends.push(usize::from(u16_at(data, 10 + 2 * i)?) + 1);
    }
    let count = *ends.last()?;
    let instructions = usize::from(u16_at(data, 10 + 2 * contours)?);
    let mut at = 12 + 2 * contours + instructions;
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let flag = *data.get(at)?;
        at += 1;
        flags.push(flag);
        if flag & REPEAT != 0 {
            let times = *data.get(at)?;
            at += 1;
            for _ in 0..times {
                flags.push(flag);
            }
        }
    }
    flags.truncate(count);
    let mut read_coords = |short: u8, same: u8| -> Option<Vec<f32>> {
        let mut values = Vec::with_capacity(count);
        let mut value = 0i32;
        for &flag in &flags {
            if flag & short != 0 {
                let delta = i32::from(*data.get(at)?);
                at += 1;
                value += if flag & same != 0 { delta } else { -delta };
            } else if flag & same == 0 {
                value += i32::from(i16_at(data, at)?);
                at += 2;
            }
            values.push(value as f32);
        }
        Some(values)
    };
    let xs = read_coords(X_SHORT, X_SAME_OR_POSITIVE)?;
    let ys = read_coords(Y_SHORT, Y_SAME_OR_POSITIVE)?;
    let base = out.points.len();
    for i in 0..count {
        let (x, y) = (xs[i], ys[i]);
        out.points.push(OutlinePoint {
            x: m[0] * x + m[2] * y + m[4],
            y: m[1] * x + m[3] * y + m[5],
            on_curve: flags[i] & ON_CURVE != 0,
        });
    }
    out.ends.extend(ends.iter().map(|end| base + end));
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inter() -> Face {
        Face::parse(include_bytes!("../../assets/Inter-Regular.ttf")).expect("Inter parses")
    }

    #[test]
    fn reads_the_metrics_of_inter() {
        let face = inter();
        assert_eq!(face.units_per_em, 2048.0);
        assert!(face.ascender > 0.0 && face.descender < 0.0);
    }

    #[test]
    fn maps_characters_to_distinct_glyphs() {
        let face = inter();
        let a = face.glyph_index('a');
        let b = face.glyph_index('b');
        assert!(a != 0 && b != 0 && a != b);
        assert_eq!(face.glyph_index('\u{10FFFD}'), 0);
    }

    #[test]
    fn wide_letters_advance_further_than_narrow_ones() {
        let face = inter();
        let m = face.advance(face.glyph_index('m'));
        let i = face.advance(face.glyph_index('i'));
        assert!(m > i && i > 0.0);
    }

    #[test]
    fn outlines_simple_and_composite_glyphs() {
        let face = inter();
        let mut o = Outline::default();
        face.outline(face.glyph_index('o'), &mut o);
        assert_eq!(o.ends.len(), 2, "an o has an outer and an inner contour");
        let mut e = Outline::default();
        face.outline(face.glyph_index('é'), &mut e);
        assert!(e.ends.len() >= 3, "é is e plus an accent");
        let mut space = Outline::default();
        face.outline(face.glyph_index(' '), &mut space);
        assert!(space.points.is_empty());
    }
}
