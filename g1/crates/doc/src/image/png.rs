//! PNG: every color type and depth, transparency and interlacing.

use super::inflate::zlib;
use super::{Pixels, area};

struct Header {
    width: usize,
    height: usize,
    depth: usize,
    color: u8,
}

impl Header {
    fn channels(&self) -> usize {
        match self.color {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }

    fn row_bytes(&self, width: usize) -> usize {
        (width * self.channels() * self.depth).div_ceil(8)
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Pixels> {
    let u32_at = |at: usize| -> Option<usize> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    let header = Header {
        width: u32_at(16)?,
        height: u32_at(20)?,
        depth: usize::from(*bytes.get(24)?),
        color: *bytes.get(25)?,
    };
    let interlaced = *bytes.get(28)? == 1;
    let pixels = area(header.width, header.height)?;
    let known = match header.color {
        0 => matches!(header.depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(header.depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(header.depth, 8 | 16),
        _ => false,
    };
    if !known {
        return None;
    }

    let (mut palette, mut clear, mut packed): (&[u8], &[u8], Vec<u8>) = (&[], &[], Vec::new());
    let mut at = 8;
    while let Some(length) = u32_at(at) {
        let start = at + 8;
        let data = bytes.get(start..)?;
        let data = &data[..length.min(data.len())];
        match &bytes[at + 4..start] {
            b"PLTE" => palette = data,
            b"tRNS" => clear = data,
            b"IDAT" => packed.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        at = start.checked_add(length)?.checked_add(4)?;
        if bytes.len() < at + 8 {
            break;
        }
    }

    let passes: Vec<[usize; 4]> = if interlaced {
        vec![
            [0, 0, 8, 8],
            [4, 0, 8, 8],
            [0, 4, 4, 8],
            [2, 0, 4, 4],
            [0, 2, 2, 4],
            [1, 0, 2, 2],
            [0, 1, 1, 2],
        ]
    } else {
        vec![[0, 0, 1, 1]]
    };
    let size = |[x, y, dx, dy]: [usize; 4]| {
        (
            header.width.saturating_sub(x).div_ceil(dx),
            header.height.saturating_sub(y).div_ceil(dy),
        )
    };
    let total = passes
        .iter()
        .map(|&pass| match size(pass) {
            (0, _) => 0,
            (w, h) => (header.row_bytes(w) + 1) * h,
        })
        .sum();
    let mut data = zlib(&packed, total);
    if data.is_empty() {
        return None;
    }
    data.resize(total, 0);

    let mut rgba = vec![0; pixels * 4];
    let mut rest = data.as_mut_slice();
    for pass in passes {
        let (w, h) = size(pass);
        if w == 0 {
            continue;
        }
        let row_bytes = header.row_bytes(w);
        let step = (header.channels() * header.depth).div_ceil(8);
        let mut above = vec![0; row_bytes];
        for y in 0..h {
            let (row, after) = std::mem::take(&mut rest).split_at_mut(row_bytes + 1);
            rest = after;
            let (filter, row) = row.split_first_mut()?;
            unfilter(*filter, row, &above, step);
            above.copy_from_slice(row);
            for x in 0..w {
                let [px, py, dx, dy] = pass;
                let to = ((py + y * dy) * header.width + px + x * dx) * 4;
                rgba[to..to + 4].copy_from_slice(&pixel(&header, row, x, palette, clear));
            }
        }
    }
    Some(Pixels {
        width: header.width,
        height: header.height,
        rgba,
    })
}

fn unfilter(filter: u8, row: &mut [u8], above: &[u8], step: usize) {
    for i in 0..row.len() {
        let left = if i >= step { row[i - step] } else { 0 };
        let up = above[i];
        let corner = if i >= step { above[i - step] } else { 0 };
        let guess = match filter {
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => {
                let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
                let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                if pa <= pb && pa <= pc {
                    left
                } else if pb <= pc {
                    up
                } else {
                    corner
                }
            }
            _ => 0,
        };
        row[i] = row[i].wrapping_add(guess);
    }
}

fn pixel(header: &Header, row: &[u8], x: usize, palette: &[u8], clear: &[u8]) -> [u8; 4] {
    let channels = header.channels();
    let sample = |c: usize| -> u16 {
        let i = x * channels + c;
        match header.depth {
            16 => u16::from_be_bytes([row[2 * i], row[2 * i + 1]]),
            8 => u16::from(row[i]),
            depth => {
                let bit = i * depth;
                let shift = 8 - depth - bit % 8;
                u16::from(row[bit / 8] >> shift) & ((1 << depth) - 1)
            }
        }
    };
    let byte = |value: u16| match header.depth {
        16 => (value >> 8) as u8,
        8 => value as u8,
        depth => (value * 255 / ((1 << depth) - 1)) as u8,
    };
    let clear_at = |c: usize| {
        let pair = clear.get(2 * c..2 * c + 2)?;
        Some(u16::from_be_bytes([pair[0], pair[1]]))
    };
    match header.color {
        0 => {
            let value = sample(0);
            let alpha = if clear_at(0) == Some(value) { 0 } else { 255 };
            let gray = byte(value);
            [gray, gray, gray, alpha]
        }
        2 => {
            let rgb = [sample(0), sample(1), sample(2)];
            let is_clear = (0..3).all(|c| clear_at(c) == Some(rgb[c]));
            let alpha = if is_clear { 0 } else { 255 };
            [byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), alpha]
        }
        3 => {
            let i = usize::from(sample(0));
            let color = palette.get(3 * i..3 * i + 3).unwrap_or(&[0, 0, 0]);
            let alpha = clear.get(i).copied().unwrap_or(255);
            [color[0], color[1], color[2], alpha]
        }
        4 => {
            let gray = byte(sample(0));
            [gray, gray, gray, byte(sample(1))]
        }
        _ => [0, 1, 2, 3].map(|c| byte(sample(c))),
    }
}
