//! GIF: the first frame.

use super::{Pixels, area};

pub(crate) fn decode(bytes: &[u8]) -> Option<Pixels> {
    let u16_at = |at: usize| {
        Some(usize::from(u16::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
        ])))
    };
    let (width, height) = (u16_at(6)?, u16_at(8)?);
    let pixels = area(width, height)?;
    let table = |flags: u8, at: usize| -> (&[u8], usize) {
        if flags & 0x80 == 0 {
            return (&[], at);
        }
        let length = 3 << ((flags & 7) + 1);
        let end = (at + length).min(bytes.len());
        (bytes.get(at..end).unwrap_or(&[]), at + length)
    };
    let (global, mut at) = table(*bytes.get(10)?, 13);
    let mut clear = None;
    loop {
        match *bytes.get(at)? {
            0x21 => {
                if *bytes.get(at + 1)? == 0xf9 && bytes.get(at + 3)? & 1 == 1 {
                    clear = Some(*bytes.get(at + 6)?);
                }
                at += 2;
                while let Some(&length) = bytes.get(at) {
                    at += 1 + usize::from(length);
                    if length == 0 {
                        break;
                    }
                }
            }
            0x2c => break,
            _ => return None,
        }
    }
    let (left, top) = (u16_at(at + 1)?, u16_at(at + 3)?);
    let (w, h) = (u16_at(at + 5)?, u16_at(at + 7)?);
    let frame = area(w, h)?;
    let flags = *bytes.get(at + 9)?;
    let (local, mut at) = table(flags, at + 10);
    let palette = if local.is_empty() { global } else { local };
    let code_size = u32::from(*bytes.get(at)?);
    at += 1;
    let mut data = Vec::new();
    while let Some(&length) = bytes.get(at).filter(|&&l| l > 0) {
        let end = (at + 1 + usize::from(length)).min(bytes.len());
        data.extend_from_slice(&bytes[at + 1..end]);
        at = end;
    }
    let indices = unpack(&data, code_size, frame)?;

    let mut rgba = vec![0; pixels * 4];
    let rows: Vec<usize> = if flags & 0x40 != 0 {
        let pass = |from: usize, step: usize| (from..h).step_by(step);
        pass(0, 8)
            .chain(pass(4, 8))
            .chain(pass(2, 4))
            .chain(pass(1, 2))
            .collect()
    } else {
        (0..h).collect()
    };
    for (line, y) in indices.chunks(w).zip(rows) {
        for (x, &index) in line.iter().enumerate() {
            let (x, y) = (left + x, top + y);
            let i = 3 * usize::from(index);
            if x < width
                && y < height
                && clear != Some(index)
                && let Some(color) = palette.get(i..i + 3)
            {
                let to = (y * width + x) * 4;
                rgba[to..to + 3].copy_from_slice(color);
                rgba[to + 3] = 255;
            }
        }
    }
    Some(Pixels {
        width,
        height,
        rgba,
    })
}

/// LZW with codes that grow from `size + 1` to 12 bits.
fn unpack(data: &[u8], size: u32, count: usize) -> Option<Vec<u8>> {
    if !(1..=11).contains(&size) {
        return None;
    }
    let reset = 1usize << size;
    let mut out: Vec<u8> = Vec::with_capacity(count);
    // Each entry is a stretch of the output: where it starts and how long it is.
    let mut entries: Vec<(usize, usize)> = Vec::new();
    let mut width = size + 1;
    let (mut held, mut bits) = (0u32, 0);
    let mut previous: Option<(usize, usize)> = None;
    for &byte in data {
        held |= u32::from(byte) << bits;
        bits += 8;
        while bits >= width {
            let code = (held & ((1 << width) - 1)) as usize;
            held >>= width;
            bits -= width;
            if code == reset {
                entries.clear();
                width = size + 1;
                previous = None;
                continue;
            }
            if code == reset + 1 || out.len() >= count {
                out.truncate(count);
                return Some(out);
            }
            let start = out.len();
            if code < reset {
                out.push(code as u8);
            } else {
                let (from, length) = match entries.get(code - reset - 2) {
                    Some(&entry) => entry,
                    None => previous.map(|(from, length)| (from, length + 1))?,
                };
                for i in from..from + length {
                    out.push(out[i]);
                }
            }
            if let Some((from, length)) = previous
                && reset + 2 + entries.len() < 4096
            {
                entries.push((from, length + 1));
            }
            previous = Some((start, out.len() - start));
            if reset + 2 + entries.len() + 1 > 1 << width && width < 12 {
                width += 1;
            }
        }
    }
    out.truncate(count);
    Some(out)
}
