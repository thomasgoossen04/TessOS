//! JPEG: baseline and progressive, gray, color and CMYK, with any sampling and restart markers.

use super::{Pixels, area};

pub(super) const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Default, Clone)]
struct Huffman {
    /// By the next 16 bits: the symbol and the length of its code, 0 when there is none.
    table: Vec<(u8, u8)>,
}

impl Huffman {
    fn new(counts: &[u8], symbols: &[u8]) -> Huffman {
        let mut table = Vec::with_capacity(1 << 16);
        let mut symbols = symbols.iter();
        for (i, &count) in counts.iter().enumerate() {
            for _ in 0..count {
                let Some(&symbol) = symbols.next() else { break };
                let span = 1usize << (15 - i);
                let room = (1usize << 16) - table.len();
                table.extend(std::iter::repeat_n((symbol, i as u8 + 1), span.min(room)));
            }
        }
        table.resize(1 << 16, (0, 0));
        Huffman { table }
    }
}

struct Component {
    id: u8,
    /// Blocks per unit across and down.
    h: usize,
    v: usize,
    quantization: usize,
    /// Blocks in a row and in a column, whole units.
    columns: usize,
    rows: usize,
    coefficients: Vec<i16>,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u32,
    count: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 24 {
            let mut byte = 0;
            if let Some(&next) = self.data.get(self.at) {
                if next != 0xff {
                    byte = next;
                    self.at += 1;
                } else if self.data.get(self.at + 1) == Some(&0) {
                    byte = 0xff;
                    self.at += 2;
                }
            }
            self.held |= u32::from(byte) << (24 - self.count);
            self.count += 8;
        }
    }

    fn take(&mut self, count: u32) -> i32 {
        if count == 0 {
            return 0;
        }
        self.fill();
        let value = self.held >> (32 - count);
        self.held <<= count;
        self.count -= count;
        value as i32
    }

    fn symbol(&mut self, code: &Huffman) -> Option<u8> {
        self.fill();
        let (symbol, length) = *code.table.get((self.held >> 16) as usize)?;
        if length == 0 {
            return None;
        }
        self.held <<= length;
        self.count -= u32::from(length);
        Some(symbol)
    }

    /// A number of `size` bits whose first bit tells its sign.
    fn signed(&mut self, size: u32) -> i32 {
        let value = self.take(size);
        if size > 0 && value < 1 << (size - 1) {
            value - (1 << size) + 1
        } else {
            value
        }
    }

    /// Skips to just after the next restart marker, if that is what comes next.
    fn restart(&mut self) {
        (self.held, self.count) = (0, 0);
        while let Some(pair) = self.data.get(self.at..self.at + 2) {
            match pair {
                [0xff, 0xd0..=0xd7] => {
                    self.at += 2;
                    return;
                }
                [0xff, 1..=0xfe] => return,
                _ => self.at += 1,
            }
        }
    }
}

#[derive(Default)]
struct Scan {
    from: usize,
    to: usize,
    high: u32,
    low: u32,
    /// Blocks left that hold nothing in this band.
    skip: i32,
}

#[derive(Default)]
struct Decoder {
    width: usize,
    height: usize,
    progressive: bool,
    components: Vec<Component>,
    quantization: [Vec<i32>; 4],
    dc: [Huffman; 4],
    ac: [Huffman; 4],
    restart: usize,
    /// How Adobe's marker says colors are stored.
    transform: Option<u8>,
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Pixels> {
    let mut decoder = Decoder::default();
    let mut at = 2;
    while let Some(&[mark, kind]) = bytes.get(at..at + 2).and_then(|b| b.first_chunk::<2>()) {
        if mark != 0xff || matches!(kind, 0 | 0xff | 0xd0..=0xd7) {
            at += 1;
            continue;
        }
        if kind == 0xd9 {
            break;
        }
        let Some(length) = bytes.get(at + 2..at + 4) else {
            break;
        };
        let length = usize::from(u16::from_be_bytes([length[0], length[1]])).max(2);
        let end = (at + 2 + length).min(bytes.len());
        let segment = bytes.get(at + 4..end).unwrap_or(&[]);
        at = end;
        match kind {
            0xc0..=0xc2 => decoder.frame(segment, kind == 0xc2)?,
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return None,
            0xc4 => decoder.huffman(segment),
            0xdb => decoder.quantization(segment),
            0xdd => {
                decoder.restart =
                    usize::from(u16::from_be_bytes([*segment.first()?, *segment.get(1)?]))
            }
            0xee if segment.starts_with(b"Adobe") => decoder.transform = segment.get(11).copied(),
            0xda => {
                let mut bits = Bits {
                    data: bytes,
                    at,
                    held: 0,
                    count: 0,
                };
                // A damaged scan leaves what was read of it.
                let _ = decoder.scan(segment, &mut bits);
            }
            _ => {}
        }
    }
    decoder.pixels()
}

impl Decoder {
    fn frame(&mut self, data: &[u8], progressive: bool) -> Option<()> {
        if !self.components.is_empty() || *data.first()? != 8 {
            return None;
        }
        self.progressive = progressive;
        self.height = usize::from(u16::from_be_bytes([*data.get(1)?, *data.get(2)?]));
        self.width = usize::from(u16::from_be_bytes([*data.get(3)?, *data.get(4)?]));
        area(self.width, self.height)?;
        let parts = data.get(6..)?.as_chunks::<3>().0;
        let count = usize::from(data[5]);
        if !matches!(count, 1 | 3 | 4) || parts.len() < count {
            return None;
        }
        for part in &parts[..count] {
            let (h, v) = (usize::from(part[1] >> 4), usize::from(part[1] & 15));
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
                return None;
            }
            self.components.push(Component {
                id: part[0],
                h,
                v,
                quantization: usize::from(part[2] & 3),
                columns: 0,
                rows: 0,
                coefficients: Vec::new(),
            });
        }
        let (across, down) = self.units();
        for c in &mut self.components {
            (c.columns, c.rows) = (across * c.h, down * c.v);
            c.coefficients = vec![0; c.columns * c.rows * 64];
        }
        Some(())
    }

    fn most(&self) -> (usize, usize) {
        let most = |f: fn(&Component) -> usize| self.components.iter().map(f).max().unwrap_or(1);
        (most(|c| c.h), most(|c| c.v))
    }

    fn units(&self) -> (usize, usize) {
        let (h, v) = self.most();
        (self.width.div_ceil(8 * h), self.height.div_ceil(8 * v))
    }

    fn huffman(&mut self, mut data: &[u8]) {
        while data.len() > 17 {
            let (kind, counts) = (data[0], &data[1..17]);
            let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
            let symbols = &data[17..(17 + total).min(data.len())];
            let code = Huffman::new(counts, symbols);
            let slot = usize::from(kind & 3);
            if kind >> 4 == 0 {
                self.dc[slot] = code;
            } else {
                self.ac[slot] = code;
            }
            data = data.get(17 + total..).unwrap_or(&[]);
        }
    }

    fn quantization(&mut self, mut data: &[u8]) {
        while let Some((&kind, rest)) = data.split_first() {
            let wide = kind >> 4 != 0;
            let length = if wide { 128 } else { 64 };
            let Some(values) = rest.get(..length) else {
                return;
            };
            let value = |i: usize| match wide {
                true => i32::from(u16::from_be_bytes([values[2 * i], values[2 * i + 1]])),
                false => i32::from(values[i]),
            };
            self.quantization[usize::from(kind & 3)] = (0..64).map(value).collect();
            data = &rest[length..];
        }
    }

    fn scan(&mut self, data: &[u8], bits: &mut Bits) -> Option<()> {
        let count = usize::from(*data.first()?);
        let mut parts: Vec<(usize, usize, usize)> = Vec::new();
        for i in 0..count {
            let (id, tables) = (*data.get(1 + 2 * i)?, *data.get(2 + 2 * i)?);
            let index = self.components.iter().position(|c| c.id == id)?;
            parts.push((index, usize::from(tables >> 4 & 3), usize::from(tables & 3)));
        }
        let rest = data.get(1 + 2 * count..)?;
        let mut scan = Scan {
            from: 0,
            to: 63,
            ..Scan::default()
        };
        if self.progressive {
            scan.from = usize::from(*rest.first()?).min(63);
            scan.to = usize::from(*rest.get(1)?).min(63);
            scan.high = u32::from(*rest.get(2)? >> 4);
            scan.low = u32::from(*rest.get(2)? & 15).min(13);
        }
        let (most_h, most_v) = self.most();
        let (across, down) = match parts.as_slice() {
            &[(only, _, _)] => {
                let c = &self.components[only];
                (
                    (self.width * c.h).div_ceil(8 * most_h),
                    (self.height * c.v).div_ceil(8 * most_v),
                )
            }
            _ => self.units(),
        };
        let mut last = [0i32; 4];
        for unit in 0..across * down {
            if self.restart > 0 && unit > 0 && unit % self.restart == 0 {
                bits.restart();
                last = [0; 4];
                scan.skip = 0;
            }
            let (ux, uy) = (unit % across, unit / across);
            for &(index, dc, ac) in &parts {
                let component = &mut self.components[index];
                let (h, v) = if parts.len() == 1 {
                    (1, 1)
                } else {
                    (component.h, component.v)
                };
                for by in 0..v {
                    for bx in 0..h {
                        let at = ((uy * v + by) * component.columns + ux * h + bx) * 64;
                        let block = component.coefficients.get_mut(at..at + 64)?;
                        let (dc, ac) = (&self.dc[dc], &self.ac[ac]);
                        if self.progressive {
                            scan.progressive(bits, block, dc, ac, &mut last[index])?;
                        } else {
                            baseline(bits, block, dc, ac, &mut last[index])?;
                        }
                    }
                }
            }
        }
        Some(())
    }

    fn pixels(mut self) -> Option<Pixels> {
        if self.components.is_empty() {
            return None;
        }
        let (most_h, most_v) = self.most();
        let quantization = &self.quantization;
        let planes = g1_core::parallel_map(&self.components, |c| {
            plane(c, &quantization[c.quantization])
        });
        let mut rgba = vec![255; self.width * self.height * 4];
        let sampled: Vec<(usize, usize, usize)> = self
            .components
            .iter()
            .map(|c| (c.h, c.v, c.columns * 8))
            .collect();
        self.components.clear();
        let (width, transform) = (self.width, self.transform);
        let mut rows: Vec<&mut [u8]> = rgba.chunks_exact_mut(width * 4).collect();
        g1_core::parallel_for_each_mut(&mut rows, |y, row| {
            for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut v = [0u8; 4];
                for (i, &(ch, cv, stride)) in sampled.iter().enumerate() {
                    v[i] = if ch == most_h && cv == most_v {
                        planes[i][y * stride + x]
                    } else {
                        smooth(&planes[i], stride, (x, ch, most_h), (y, cv, most_v))
                    };
                }
                let [r, g, b] = match (sampled.len(), transform) {
                    (1, _) => [v[0]; 3],
                    (3, Some(0)) => [v[0], v[1], v[2]],
                    (3, _) => from_ycc(v[0], v[1], v[2]),
                    (_, kind) => {
                        let ink = if kind == Some(2) {
                            from_ycc(v[0], v[1], v[2])
                        } else {
                            [v[0], v[1], v[2]]
                        };
                        ink.map(|c| (u16::from(c) * u16::from(v[3]) / 255) as u8)
                    }
                };
                *out = [r, g, b, 255];
            }
        });
        Some(Pixels {
            width: self.width,
            height: self.height,
            rgba,
        })
    }
}

/// The value of a plane with fewer samples than pixels, between its four nearest samples.
fn smooth(
    plane: &[u8],
    stride: usize,
    (x, h, most_h): (usize, usize, usize),
    (y, v, most_v): (usize, usize, usize),
) -> u8 {
    let rows = plane.len() / stride;
    // Positions are in 256ths of a sample, measured between the centers of samples.
    let place = |at: usize, n: usize, most: usize, limit: usize| {
        let at = ((2 * at + 1) * n * 128 / most).saturating_sub(128);
        let whole = (at >> 8).min(limit - 1);
        (whole, (whole + 1).min(limit - 1), (at & 255) as u32)
    };
    let (x0, x1, fx) = place(x, h, most_h, stride);
    let (y0, y1, fy) = place(y, v, most_v, rows);
    let at = |x: usize, y: usize| u32::from(plane[y * stride + x]);
    let top = at(x0, y0) * (256 - fx) + at(x1, y0) * fx;
    let bottom = at(x0, y1) * (256 - fx) + at(x1, y1) * fx;
    ((top * (256 - fy) + bottom * fy + (1 << 15)) >> 16) as u8
}

fn from_ycc(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let (y, cb, cr) = (f32::from(y), f32::from(cb) - 128.0, f32::from(cr) - 128.0);
    [
        y + 1.402 * cr,
        y - 0.344_136 * cb - 0.714_136 * cr,
        y + 1.772 * cb,
    ]
    .map(|v| (v + 0.5) as u8)
}

fn baseline(
    bits: &mut Bits,
    block: &mut [i16],
    dc: &Huffman,
    ac: &Huffman,
    last: &mut i32,
) -> Option<()> {
    let size = u32::from(bits.symbol(dc)?).min(15);
    *last = last.wrapping_add(bits.signed(size));
    block[0] = *last as i16;
    let mut k = 1;
    while k < 64 {
        let symbol = bits.symbol(ac)?;
        let (run, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
        if size == 0 {
            if run != 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += run;
        let value = bits.signed(size) as i16;
        *block.get_mut(*ZIGZAG.get(k)?)? = value;
        k += 1;
    }
    Some(())
}

impl Scan {
    fn progressive(
        &mut self,
        bits: &mut Bits,
        block: &mut [i16],
        dc: &Huffman,
        ac: &Huffman,
        last: &mut i32,
    ) -> Option<()> {
        match (self.from, self.high) {
            (0, 0) => {
                let size = u32::from(bits.symbol(dc)?).min(15);
                *last = last.wrapping_add(bits.signed(size));
                block[0] = (*last << self.low) as i16;
            }
            (0, _) => block[0] |= (bits.take(1) << self.low) as i16,
            (_, 0) => return self.first(bits, block, ac),
            _ => return self.refine(bits, block, ac),
        }
        Some(())
    }

    fn first(&mut self, bits: &mut Bits, block: &mut [i16], ac: &Huffman) -> Option<()> {
        if self.skip > 0 {
            self.skip -= 1;
            return Some(());
        }
        let mut k = self.from;
        while k <= self.to {
            let symbol = bits.symbol(ac)?;
            let (run, size) = (u32::from(symbol >> 4), u32::from(symbol & 15));
            if size == 0 {
                if run < 15 {
                    self.skip = (1 << run) - 1 + bits.take(run);
                    break;
                }
                k += 16;
                continue;
            }
            k += run as usize;
            let value = bits.signed(size) << self.low;
            block[*ZIGZAG.get(k)?] = value as i16;
            k += 1;
        }
        Some(())
    }

    fn refine(&mut self, bits: &mut Bits, block: &mut [i16], ac: &Huffman) -> Option<()> {
        let bit = 1i16 << self.low;
        let sharpen = |bits: &mut Bits, value: &mut i16| {
            if bits.take(1) == 1 && *value & bit == 0 {
                *value = value.wrapping_add(if *value > 0 { bit } else { -bit });
            }
        };
        let mut k = self.from;
        if self.skip == 0 {
            while k <= self.to {
                let symbol = bits.symbol(ac)?;
                let (mut run, size) = (i32::from(symbol >> 4), symbol & 15);
                let mut value = 0;
                if size == 0 {
                    if run < 15 {
                        self.skip = (1 << run) + bits.take(run as u32);
                        break;
                    }
                } else {
                    value = if bits.take(1) == 1 { bit } else { -bit };
                }
                while k <= self.to {
                    let at = &mut block[ZIGZAG[k]];
                    k += 1;
                    if *at != 0 {
                        sharpen(bits, at);
                    } else {
                        if run == 0 {
                            *at = value;
                            break;
                        }
                        run -= 1;
                    }
                }
            }
        }
        if self.skip > 0 {
            while k <= self.to {
                let at = &mut block[ZIGZAG[k]];
                if *at != 0 {
                    sharpen(bits, at);
                }
                k += 1;
            }
            self.skip -= 1;
        }
        Some(())
    }
}

/// The samples of a component, 8 by 8 for each block.
fn plane(component: &Component, quantization: &[i32]) -> Vec<u8> {
    let stride = component.columns * 8;
    let mut out = vec![0; stride * component.rows * 8];
    let mut factors = [0f32; 64];
    for (i, &value) in quantization.iter().enumerate() {
        factors[ZIGZAG[i]] = value as f32;
    }
    let cosines = cosines();
    for (i, block) in component
        .coefficients
        .as_chunks::<64>()
        .0
        .iter()
        .enumerate()
    {
        let (bx, by) = (i % component.columns, i / component.columns);
        let samples = inverse(block, &factors, &cosines);
        for (y, row) in samples.as_chunks::<8>().0.iter().enumerate() {
            let at = (by * 8 + y) * stride + bx * 8;
            for (to, sample) in out[at..at + 8].iter_mut().zip(row) {
                *to = (sample + 128.5) as u8;
            }
        }
    }
    out
}

/// `[x][u]`: how much frequency `u` adds at `x`.
fn cosines() -> [[f32; 8]; 8] {
    std::array::from_fn(|x| {
        std::array::from_fn(|u| {
            let scale = if u == 0 { 0.125f32.sqrt() } else { 0.5 };
            scale * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos()
        })
    })
}

fn inverse(block: &[i16; 64], factors: &[f32; 64], cosines: &[[f32; 8]; 8]) -> [f32; 64] {
    let mut out = [0f32; 64];
    if block[1..].iter().all(|&c| c == 0) {
        out.fill(f32::from(block[0]) * factors[0] / 8.0);
        return out;
    }
    let mut half = [0f32; 64];
    for v in 0..8 {
        let row: [f32; 8] =
            std::array::from_fn(|u| f32::from(block[v * 8 + u]) * factors[v * 8 + u]);
        if row == [0.0; 8] {
            continue;
        }
        for x in 0..8 {
            half[v * 8 + x] = (0..8).map(|u| row[u] * cosines[x][u]).sum();
        }
    }
    for y in 0..8 {
        for v in 0..8 {
            let factor = cosines[y][v];
            for x in 0..8 {
                out[y * 8 + x] += half[v * 8 + x] * factor;
            }
        }
    }
    out
}
