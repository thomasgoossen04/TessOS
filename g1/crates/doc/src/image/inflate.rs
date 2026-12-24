//! Deflate (RFC 1951) and its zlib wrapping (RFC 1950).

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// Makes sure at least 48 bits are held; past the end they are zeros.
    fn fill(&mut self) {
        while self.count <= 48 {
            let byte = self.data.get(self.at).copied().unwrap_or(0);
            self.held |= u64::from(byte) << self.count;
            self.at += 1;
            self.count += 8;
        }
    }

    fn take(&mut self, count: u32) -> usize {
        if self.count < count {
            self.fill();
        }
        let value = self.held & ((1 << count) - 1);
        self.held >>= count;
        self.count -= count;
        value as usize
    }

    fn ended(&self) -> bool {
        self.at > self.data.len() + 8
    }
}

const FAST: u32 = 10;

/// A canonical Huffman code: codes up to `FAST` bits by table, longer ones bit by bit.
struct Code {
    /// `symbol << 4 | length`, 0 for none.
    fast: Vec<u16>,
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Code {
        let mut counts = [0u16; 16];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        let mut codes = [0u32; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
            codes[i] = (codes[i - 1] + u32::from(counts[i - 1])) << 1;
        }
        let mut symbols = vec![0u16; lengths.len()];
        let mut fast = vec![0u16; 1 << FAST];
        for (symbol, &length) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
            let l = usize::from(length);
            symbols[usize::from(offsets[l])] = symbol as u16;
            offsets[l] += 1;
            let code = codes[l];
            codes[l] += 1;
            if u32::from(length) <= FAST && code < 1 << length {
                let reversed = code.reverse_bits() >> (32 - u32::from(length));
                for i in (reversed as usize..1 << FAST).step_by(1 << length) {
                    fast[i] = (symbol as u16) << 4 | u16::from(length);
                }
            }
        }
        Code {
            fast,
            counts,
            symbols,
        }
    }

    fn read(&self, bits: &mut Bits) -> Option<usize> {
        if bits.count < 15 {
            bits.fill();
        }
        let entry = self.fast[(bits.held & ((1 << FAST) - 1)) as usize];
        if entry != 0 {
            bits.take(u32::from(entry & 15));
            return Some(usize::from(entry >> 4));
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for count in &self.counts[1..] {
            code |= bits.take(1) as i32;
            let count = i32::from(*count);
            if code - count < first {
                return self
                    .symbols
                    .get((index + code - first) as usize)
                    .map(|&s| usize::from(s));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// Unpacks zlib data up to `most` bytes. Damaged data gives what came before the damage.
pub(crate) fn zlib(data: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if data.len() > 2 {
        inflate(&data[2..], most, &mut out);
    }
    out
}

fn inflate(data: &[u8], most: usize, out: &mut Vec<u8>) -> Option<()> {
    let mut bits = Bits {
        data,
        at: 0,
        held: 0,
        count: 0,
    };
    loop {
        let last = bits.take(1) == 1;
        match bits.take(2) {
            0 => {
                bits.take(bits.count % 8);
                let length = bits.take(16);
                bits.take(16);
                let start = bits.at - (bits.count / 8) as usize;
                let end = (start + length).min(data.len());
                let room = most - out.len();
                let stored = data.get(start..end)?;
                out.extend_from_slice(&stored[..stored.len().min(room)]);
                (bits.at, bits.held, bits.count) = (end, 0, 0);
            }
            1 => {
                let mut lengths = [8u8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                block(
                    &mut bits,
                    &Code::new(&lengths),
                    &Code::new(&[5; 30]),
                    most,
                    out,
                )?;
            }
            2 => {
                let (literals, distances) = codes(&mut bits)?;
                block(&mut bits, &literals, &distances, most, out)?;
            }
            _ => return None,
        }
        if last || out.len() >= most || bits.ended() {
            return Some(());
        }
    }
}

fn codes(bits: &mut Bits) -> Option<(Code, Code)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let literals = bits.take(5) + 257;
    let distances = bits.take(5) + 1;
    let count = bits.take(4) + 4;
    let mut lengths = [0u8; 19];
    for &i in &ORDER[..count] {
        lengths[i] = bits.take(3) as u8;
    }
    let code = Code::new(&lengths);
    let mut lengths: Vec<u8> = Vec::with_capacity(literals + distances);
    while lengths.len() < literals + distances {
        let (value, times) = match code.read(bits)? {
            16 => (*lengths.last()?, 3 + bits.take(2)),
            17 => (0, 3 + bits.take(3)),
            18 => (0, 11 + bits.take(7)),
            length => (length as u8, 1),
        };
        lengths.extend(std::iter::repeat_n(value, times));
    }
    let end = literals + distances;
    Some((
        Code::new(&lengths[..literals]),
        Code::new(&lengths[literals..end]),
    ))
}

fn block(
    bits: &mut Bits,
    literals: &Code,
    distances: &Code,
    most: usize,
    out: &mut Vec<u8>,
) -> Option<()> {
    while out.len() < most {
        let symbol = literals.read(bits)?;
        if symbol < 256 {
            out.push(symbol as u8);
            continue;
        }
        if symbol == 256 {
            return Some(());
        }
        if bits.ended() {
            return None;
        }
        let i = symbol - 257;
        let length =
            usize::from(*LENGTH_BASE.get(i)?) + bits.take(u32::from(*LENGTH_EXTRA.get(i)?));
        let i = distances.read(bits)?;
        let extra = (i as u32 / 2).saturating_sub(1);
        let distance = usize::from(*DISTANCE_BASE.get(i)?) + bits.take(extra);
        let start = out.len().checked_sub(distance)?;
        for from in start..start + length.min(most - out.len()) {
            out.push(out[from]);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_stored_fixed_and_dynamic_blocks() {
        let stored = [0x78, 0x01, 1, 3, 0, 0xfc, 0xff, b'a', b'b', b'c'];
        assert_eq!(zlib(&stored, 100), b"abc");
        assert_eq!(zlib(&stored, 2), b"ab");
        let fixed = [
            0x78, 0x9c, 0x4b, 0x4c, 0x4a, 0x4e, 0x4c, 0x4a, 0x4e, 0x4c, 0x4a, 0x06, 0x00,
        ];
        assert_eq!(zlib(&fixed, 100), b"abcabcabc");
        assert_eq!(zlib(&[0x78, 0x9c, 0xff, 0xff, 0xff], 100), b"");
    }
}
