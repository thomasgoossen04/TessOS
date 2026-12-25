//! Writes PNG files, compressing only the runs of a rendered picture.

const PIXEL: usize = 3;

/// Bits from the lowest up, as deflate wants them.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.held |= u64::from(value) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// A symbol in the code that every reader knows, whose bits go from the highest down.
    fn symbol(&mut self, symbol: u32) {
        let (code, count) = match symbol {
            0..144 => (0x30 + symbol, 8),
            144..256 => (0x190 + symbol - 144, 9),
            256..280 => (symbol - 256, 7),
            _ => (0xC0 + symbol - 280, 8),
        };
        self.put(code.reverse_bits() >> (32 - count), count);
    }

    /// Repeats the last byte 258 times.
    fn long_run(&mut self) {
        self.symbol(285);
        self.put(0, 5);
    }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.put(0b011, 3);
    let mut at = 0;
    while at < data.len() {
        let byte = data[at];
        let run = data[at..].iter().take_while(|b| **b == byte).count();
        bits.symbol(u32::from(byte));
        let mut left = run - 1;
        while left >= 258 {
            bits.long_run();
            left -= 258;
        }
        // Lengths 3 to 10 have a symbol each.
        while left >= 3 {
            let length = left.min(10);
            bits.symbol(254 + length as u32);
            bits.put(0, 5);
            left -= length;
        }
        for _ in 0..left {
            bits.symbol(u32::from(byte));
        }
        at += run;
    }
    bits.symbol(256);
    bits.put(0, 7);
    bits.out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let mut crc = u32::MAX;
    for byte in &out[start..] {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = crc >> 1 ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    out.extend((!crc).to_be_bytes());
}

/// `pixels` are RGBA, of which the alpha is left out.
pub(crate) fn encode(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    let mut rows = Vec::with_capacity((width * PIXEL + 1) * height);
    for row in pixels.chunks_exact(width * 4) {
        // The difference from the pixel to the left, which is zero where the picture is flat.
        rows.push(1);
        let mut before = [0u8; PIXEL];
        for pixel in row.as_chunks::<4>().0 {
            for i in 0..PIXEL {
                rows.push(pixel[i].wrapping_sub(before[i]));
                before[i] = pixel[i];
            }
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &rows {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    let mut data = vec![0x78, 0x01];
    data.extend(deflate(&rows));
    data.extend((b << 16 | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_reads_back_the_same() {
        let (width, height) = (700, 9);
        let pixel = |i: usize| match i / width {
            0..3 => [40, 41, 42, 255],
            3..6 => [i as u8, (i * 7) as u8, (i / 3) as u8, 255],
            _ => [(i / 11 % 5 * 60) as u8, 200, 0, 255],
        };
        let pixels: Vec<u8> = (0..width * height).flat_map(pixel).collect();
        let png = encode(width, height, &pixels);
        let read = g1::doc::decode_image(&png).expect("a picture");
        assert_eq!((read.width(), read.height()), (700, 9));
        assert_eq!(read.pixels(), pixels);
        assert!(png.len() < pixels.len() / 2);
    }
}
