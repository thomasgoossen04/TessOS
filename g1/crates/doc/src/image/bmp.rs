//! BMP: uncompressed, with a palette or 16, 24 or 32 bits a pixel.

use super::{Pixels, area};

pub(crate) fn decode(bytes: &[u8]) -> Option<Pixels> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let start = u32_at(10)? as usize;
    let header = u32_at(14)? as usize;
    if header < 40 {
        return None;
    }
    let (width, signed_height) = (u32_at(18)? as usize, u32_at(22)? as i32);
    let height = signed_height.unsigned_abs() as usize;
    let depth = usize::from(*bytes.get(28)?);
    let compression = u32_at(30)?;
    if !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) || !matches!(compression, 0 | 3) {
        return None;
    }
    let mut rgba = vec![255; area(width, height)? * 4];
    let palette = 14 + header;
    let stride = (width * depth).div_ceil(32) * 4;
    let mut any_alpha = false;
    for y in 0..height {
        let line = if signed_height > 0 { height - 1 - y } else { y };
        let Some(row) = bytes.get(start + line * stride..start + (line + 1) * stride) else {
            continue;
        };
        for x in 0..width {
            let bgra: [u8; 4] = match depth {
                32 => [row[4 * x], row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]],
                24 => [row[3 * x], row[3 * x + 1], row[3 * x + 2], 255],
                16 => {
                    let value = u16::from_le_bytes([row[2 * x], row[2 * x + 1]]);
                    let five = |shift: u16| ((value >> shift & 31) * 255 / 31) as u8;
                    [five(0), five(5), five(10), 255]
                }
                _ => {
                    let bit = x * depth;
                    let shift = 8 - depth - bit % 8;
                    let index = usize::from(row[bit / 8] >> shift) & ((1 << depth) - 1);
                    let at = palette + 4 * index;
                    let color = bytes.get(at..at + 3)?;
                    [color[0], color[1], color[2], 255]
                }
            };
            any_alpha |= bgra[3] != 0;
            let to = (y * width + x) * 4;
            rgba[to..to + 4].copy_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
        }
    }
    if !any_alpha {
        rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    }
    Some(Pixels {
        width,
        height,
        rgba,
    })
}
