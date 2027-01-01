//! Writes baseline JPEG: color at half the size of the brightness, and the code tables of the standard.

use g1_ui::Image;

use super::jpeg::ZIGZAG;

const BRIGHTNESS: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const COLOR: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// How many codes there are of each length, and the symbols in order.
type Codes = ([u8; 16], &'static [u8]);

const DC_BRIGHTNESS: Codes = (
    [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
);
const DC_COLOR: Codes = (
    [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
);
const AC_BRIGHTNESS: Codes = (
    [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d],
    &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52,
        0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45,
        0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
        0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83,
        0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
        0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3,
        0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
        0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);
const AC_COLOR: Codes = (
    [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
    &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
        0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33,
        0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18,
        0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44,
        0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
        0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97,
        0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
        0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
        0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
        0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);

/// The code of each symbol and its length.
fn table((counts, symbols): Codes) -> [(u16, u32); 256] {
    let mut table = [(0, 0); 256];
    let mut symbols = symbols.iter();
    let mut code = 0u16;
    for (length, &count) in counts.iter().enumerate() {
        for &symbol in symbols.by_ref().take(usize::from(count)) {
            table[usize::from(symbol)] = (code, length as u32 + 1);
            code += 1;
        }
        code <<= 1;
    }
    table
}

struct Writer {
    out: Vec<u8>,
    held: u32,
    count: u32,
}

impl Writer {
    fn bits(&mut self, value: u32, count: u32) {
        self.held = (self.held << count) | (value & ((1 << count) - 1));
        self.count += count;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.held >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
    }

    /// A number after its code, whose low half says how many bits the number has.
    fn number(&mut self, codes: &[(u16, u32); 256], zeros: u32, value: i32) {
        let size = 32 - value.unsigned_abs().leading_zeros();
        let (code, length) = codes[(zeros << 4 | size) as usize];
        self.bits(u32::from(code), length);
        self.bits((if value < 0 { value - 1 } else { value }) as u32, size);
    }

    fn segment(&mut self, kind: u8, data: &[u8]) {
        self.out.extend([0xff, kind]);
        self.out.extend((data.len() as u16 + 2).to_be_bytes());
        self.out.extend(data);
    }
}

/// One kind of channel: what its numbers are divided by and its codes.
struct Channel {
    steps: [f32; 64],
    dc: [(u16, u32); 256],
    ac: [(u16, u32); 256],
}

fn block(
    out: &mut Writer,
    channel: &Channel,
    waves: &[[f32; 8]; 8],
    block: &[f32; 64],
    last: &mut i32,
) {
    let mut rows = [0.0f32; 64];
    for y in 0..8 {
        for (u, wave) in waves.iter().enumerate() {
            rows[y * 8 + u] = (0..8).map(|x| block[y * 8 + x] * wave[x]).sum();
        }
    }
    let mut values = [0i32; 64];
    for (i, value) in values.iter_mut().enumerate() {
        let at = ZIGZAG[i];
        let wave = &waves[at / 8];
        let sum: f32 = (0..8).map(|y| rows[y * 8 + at % 8] * wave[y]).sum();
        *value = (sum / channel.steps[at]).round() as i32;
    }
    out.number(&channel.dc, 0, values[0] - *last);
    *last = values[0];
    let mut zeros = 0;
    for &value in &values[1..] {
        if value == 0 {
            zeros += 1;
            continue;
        }
        while zeros > 15 {
            let (code, length) = channel.ac[0xf0];
            out.bits(u32::from(code), length);
            zeros -= 16;
        }
        out.number(&channel.ac, zeros, value.clamp(-1023, 1023));
        zeros = 0;
    }
    if zeros > 0 {
        let (code, length) = channel.ac[0];
        out.bits(u32::from(code), length);
    }
}

/// `image` as a JPEG file, over white where it is transparent. `quality` goes from 1 to 100, and 85
/// shows no traces. None when a side is 0 or larger than the 65535 the format allows.
pub fn encode_jpeg(image: &Image, quality: u8) -> Option<Vec<u8>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let sides = [u16::try_from(height).ok()?, u16::try_from(width).ok()?];
    if sides.contains(&0) {
        return None;
    }
    let quality = i32::from(quality.clamp(1, 100));
    let scale = if quality < 50 {
        5000 / quality
    } else {
        200 - 2 * quality
    };
    let steps = |table: [u8; 64]| {
        table.map(|step| ((i32::from(step) * scale + 50) / 100).clamp(1, 255) as u8)
    };
    let (brightness, color) = (steps(BRIGHTNESS), steps(COLOR));

    let mut out = Writer {
        out: vec![0xff, 0xd8],
        held: 0,
        count: 0,
    };
    out.segment(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for (id, steps) in [(0, &brightness), (1, &color)] {
        let mut data = vec![id];
        data.extend(ZIGZAG.map(|at| steps[at]));
        out.segment(0xdb, &data);
    }
    let mut frame = vec![8];
    sides
        .iter()
        .for_each(|side| frame.extend(side.to_be_bytes()));
    frame.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    out.segment(0xc0, &frame);
    for (id, codes) in [
        (0x00, DC_BRIGHTNESS),
        (0x10, AC_BRIGHTNESS),
        (0x01, DC_COLOR),
        (0x11, AC_COLOR),
    ] {
        let mut data = vec![id];
        data.extend(codes.0);
        data.extend(codes.1);
        out.segment(0xc4, &data);
    }
    out.segment(0xda, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let channel = |steps: [u8; 64], dc, ac| Channel {
        steps: steps.map(f32::from),
        dc: table(dc),
        ac: table(ac),
    };
    let brightness = channel(brightness, DC_BRIGHTNESS, AC_BRIGHTNESS);
    let color = channel(color, DC_COLOR, AC_COLOR);
    let waves: [[f32; 8]; 8] = std::array::from_fn(|u| {
        let size = if u == 0 { 0.125f32.sqrt() } else { 0.5 };
        let step = std::f32::consts::PI / 16.0;
        std::array::from_fn(|x| size * ((2 * x + 1) as f32 * u as f32 * step).cos())
    });
    let pixels = image.pixels();
    let mut last = [0; 3];
    for top in (0..height).step_by(16) {
        for left in (0..width).step_by(16) {
            let mut light = [[0.0f32; 64]; 4];
            let mut tint = [[0.0f32; 64]; 2];
            for y in 0..16 {
                for x in 0..16 {
                    let at = (top + y).min(height - 1) * width + (left + x).min(width - 1);
                    let alpha = f32::from(pixels[at * 4 + 3]) / 255.0;
                    let [r, g, b] = std::array::from_fn(|c| {
                        f32::from(pixels[at * 4 + c]) * alpha + 255.0 * (1.0 - alpha)
                    });
                    let value = 0.299 * r + 0.587 * g + 0.114 * b;
                    light[y / 8 * 2 + x / 8][y % 8 * 8 + x % 8] = value - 128.0;
                    let small = y / 2 * 8 + x / 2;
                    tint[0][small] += (b - value) * 0.564 / 4.0;
                    tint[1][small] += (r - value) * 0.713 / 4.0;
                }
            }
            for part in &light {
                block(&mut out, &brightness, &waves, part, &mut last[0]);
            }
            for (part, last) in tint.iter().zip(&mut last[1..]) {
                block(&mut out, &color, &waves, part, last);
            }
        }
    }
    out.bits(0x7f, 7);
    out.out.extend([0xff, 0xd9]);
    Some(out.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode_image;

    fn picture(width: u32, height: u32) -> Image {
        let pixels = (0..width * height).flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let wave = ((x as f32 * 0.21).sin() * (y as f32 * 0.13).cos() * 90.0 + 128.0) as u8;
            [wave, (x * 255 / width) as u8, (y * 255 / height) as u8, 255]
        });
        Image::from_rgba(width, height, pixels.collect())
    }

    #[test]
    fn a_written_picture_reads_back_nearly_the_same() {
        for (width, height) in [(64, 48), (97, 35), (1, 1)] {
            let image = picture(width, height);
            let bytes = encode_jpeg(&image, 92).expect("a file");
            let back = decode_image(&bytes).expect("a picture");
            assert_eq!((back.width(), back.height()), (width, height));
            let apart = image.pixels().iter().zip(back.pixels());
            let apart: u64 = apart.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
            let mean = apart as f64 / image.pixels().len() as f64;
            assert!(mean < 4.0, "{width}x{height}: {mean}");
        }
    }

    #[test]
    fn a_lower_quality_is_smaller_and_impossible_sizes_are_refused() {
        let image = picture(200, 200);
        let size = |quality| encode_jpeg(&image, quality).expect("a file").len();
        assert!(size(30) < size(85) && size(85) < size(100));
        assert!(encode_jpeg(&Image::from_rgba(0, 4, Vec::new()), 85).is_none());
        let clear = Image::from_rgba(8, 8, vec![0; 256]);
        let white = decode_image(&encode_jpeg(&clear, 90).expect("a file")).expect("a picture");
        assert!(white.pixels().iter().all(|&value| value > 250));
    }
}
