//! RFC 7541 HPACK header compression (static/dynamic tables and Huffman decoding).

use std::collections::VecDeque;
use std::sync::OnceLock;

use crate::Error;

const DEFAULT_MAX_TABLE_SIZE: usize = 4096;
const ENTRY_OVERHEAD: usize = 32;

const STATIC_TABLE: &[(&str, &str); 61] = &[
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

pub(crate) struct Decoder {
    dynamic: VecDeque<(String, String)>,
    size: usize,
    max_size: usize,
    allowed_max_size: usize,
}

impl Decoder {
    pub(crate) fn new(max_size: usize) -> Self {
        Self {
            dynamic: VecDeque::new(),
            size: 0,
            max_size,
            allowed_max_size: max_size,
        }
    }

    pub(crate) fn set_allowed_max_size(&mut self, max_size: usize) {
        self.allowed_max_size = max_size;
        if self.max_size > max_size {
            self.max_size = max_size;
            self.evict();
        }
    }

    pub(crate) fn decode(&mut self, mut input: &[u8]) -> Result<Vec<(String, String)>, Error> {
        let mut out = Vec::new();
        let mut saw_header = false;
        while !input.is_empty() {
            let first = input[0];
            if first & 0x80 != 0 {
                saw_header = true;
                let (index, rest) = decode_int(input, 7)?;
                input = rest;
                out.push(self.get_index(index)?);
            } else if first & 0x40 != 0 {
                saw_header = true;
                let (index, rest) = decode_int(input, 6)?;
                let (name, rest) = self.read_name(index, rest)?;
                let (value, rest) = decode_string(rest)?;
                input = rest;
                self.insert(name.clone(), value.clone());
                out.push((name, value));
            } else if first & 0x20 != 0 {
                if saw_header {
                    return Err(Error::malformed(
                        "hpack dynamic table size update after header",
                    ));
                }
                let (new_max, rest) = decode_int(input, 5)?;
                input = rest;
                if new_max > self.allowed_max_size {
                    return Err(Error::malformed("hpack dynamic table size exceeds limit"));
                }
                self.max_size = new_max;
                self.evict();
            } else {
                saw_header = true;
                let (index, rest) = decode_int(input, 4)?;
                let (name, rest) = self.read_name(index, rest)?;
                let (value, rest) = decode_string(rest)?;
                input = rest;
                out.push((name, value));
            }
        }
        Ok(out)
    }

    fn read_name<'a>(&self, index: usize, input: &'a [u8]) -> Result<(String, &'a [u8]), Error> {
        if index == 0 {
            decode_string(input)
        } else {
            let (name, _) = self.get_index(index)?;
            Ok((name, input))
        }
    }

    fn get_index(&self, index: usize) -> Result<(String, String), Error> {
        if index == 0 {
            return Err(Error::malformed("hpack index 0 is invalid"));
        }
        if index <= STATIC_TABLE.len() {
            let (k, v) = STATIC_TABLE[index - 1];
            return Ok((k.to_string(), v.to_string()));
        }
        let dyn_idx = index - STATIC_TABLE.len() - 1;
        self.dynamic
            .get(dyn_idx)
            .cloned()
            .ok_or_else(|| Error::malformed(format!("hpack index {index} out of bounds")))
    }

    fn insert(&mut self, name: String, value: String) {
        let entry_size = name.len() + value.len() + ENTRY_OVERHEAD;
        if entry_size > self.max_size {
            self.dynamic.clear();
            self.size = 0;
            return;
        }
        self.size += entry_size;
        self.dynamic.push_front((name, value));
        self.evict();
    }

    fn evict(&mut self) {
        while self.size > self.max_size {
            let Some((k, v)) = self.dynamic.pop_back() else {
                self.size = 0;
                break;
            };
            self.size -= k.len() + v.len() + ENTRY_OVERHEAD;
        }
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_TABLE_SIZE)
    }
}

/// Encodes headers using the RFC 7541 static table and literal without indexing.
pub(crate) fn encode<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in headers {
        if let Some(exact) = STATIC_TABLE
            .iter()
            .position(|&(k, v)| k == name && v == value)
        {
            encode_int(&mut out, exact + 1, 7, 0x80);
        } else if let Some(name_idx) = STATIC_TABLE.iter().position(|&(k, _)| k == name) {
            encode_int(&mut out, name_idx + 1, 4, 0x00);
            encode_string(&mut out, value);
        } else {
            out.push(0x00);
            encode_string(&mut out, name);
            encode_string(&mut out, value);
        }
    }
    out
}

pub(crate) fn decode_int(input: &[u8], prefix_bits: u8) -> Result<(usize, &[u8]), Error> {
    let (&first, mut rest) = input
        .split_first()
        .ok_or_else(|| Error::malformed("truncated hpack integer"))?;
    let mask = ((1u16 << prefix_bits) - 1) as u8;
    let mut value = (first & mask) as usize;
    if value < mask as usize {
        return Ok((value, rest));
    }
    let mut shift = 0u32;
    loop {
        let (&b, next) = rest
            .split_first()
            .ok_or_else(|| Error::malformed("truncated hpack integer"))?;
        rest = next;
        let add = ((b & 0x7f) as usize)
            .checked_shl(shift)
            .ok_or_else(|| Error::malformed("hpack integer overflow"))?;
        value = value
            .checked_add(add)
            .ok_or_else(|| Error::malformed("hpack integer overflow"))?;
        if b & 0x80 == 0 {
            return Ok((value, rest));
        }
        shift += 7;
        if shift > 28 {
            return Err(Error::malformed("hpack integer overflow"));
        }
    }
}

pub(crate) fn encode_int(out: &mut Vec<u8>, mut value: usize, prefix_bits: u8, prefix_mask: u8) {
    let max_prefix = ((1u16 << prefix_bits) - 1) as usize;
    if value < max_prefix {
        out.push(prefix_mask | (value as u8));
        return;
    }
    out.push(prefix_mask | (max_prefix as u8));
    value -= max_prefix;
    while value >= 128 {
        out.push(((value & 0x7f) as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn decode_string(input: &[u8]) -> Result<(String, &[u8]), Error> {
    let &first = input
        .first()
        .ok_or_else(|| Error::malformed("truncated hpack string"))?;
    let huffman = first & 0x80 != 0;
    let (len, rest) = decode_int(input, 7)?;
    if rest.len() < len {
        return Err(Error::malformed("truncated hpack string data"));
    }
    let (raw, tail) = rest.split_at(len);
    let bytes = if huffman {
        huffman_decode(raw)?
    } else {
        raw.to_vec()
    };
    Ok((String::from_utf8(bytes)?, tail))
}

fn encode_string(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    encode_int(out, bytes.len(), 7, 0x00);
    out.extend_from_slice(bytes);
}

#[derive(Clone, Copy)]
struct TrieNode {
    children: [u16; 2],
    symbol: i16,
}

const HUFFMAN_LENGTHS: [u8; 257] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28,
    28, 28, 28, 28, 28, 28, 28, 28, 6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6, 5, 5,
    5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15, 6, 12, 10, 13, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6, 15, 5, 6, 5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6,
    6, 5, 6, 7, 6, 5, 5, 6, 7, 7, 7, 7, 7, 15, 11, 14, 13, 28, 20, 22, 20, 20, 22, 22, 22, 23, 22,
    23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24, 22,
    21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20,
    22, 22, 22, 23, 22, 22, 23, 26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19,
    21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26, 28, 27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22,
    22, 25, 25, 24, 24, 26, 23, 26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26, 30,
];

fn huffman_trie() -> &'static [TrieNode] {
    static TRIE: OnceLock<Vec<TrieNode>> = OnceLock::new();
    TRIE.get_or_init(|| {
        let mut nodes = vec![TrieNode {
            children: [0, 0],
            symbol: -1,
        }];
        let mut code = 0u32;
        for bit_len in 1u8..=30 {
            for (sym, &len) in HUFFMAN_LENGTHS.iter().enumerate() {
                if len != bit_len {
                    continue;
                }
                let mut cur = 0usize;
                for shift in (0..bit_len).rev() {
                    let bit = ((code >> shift) & 1) as usize;
                    let next = nodes[cur].children[bit] as usize;
                    if next == 0 {
                        let idx = nodes.len() as u16;
                        nodes.push(TrieNode {
                            children: [0, 0],
                            symbol: -1,
                        });
                        nodes[cur].children[bit] = idx;
                        cur = idx as usize;
                    } else {
                        cur = next;
                    }
                }
                nodes[cur].symbol = sym as i16;
                code += 1;
            }
            code <<= 1;
        }
        nodes
    })
}

pub(crate) fn huffman_decode(input: &[u8]) -> Result<Vec<u8>, Error> {
    let trie = huffman_trie();
    let mut out = Vec::with_capacity(input.len() * 2);
    let mut cur = 0usize;
    let mut pending_bits = 0u8;
    let mut pending_all_ones = true;
    for &byte in input {
        for shift in (0..8).rev() {
            let bit = ((byte >> shift) & 1) as usize;
            let next = trie[cur].children[bit] as usize;
            if next == 0 {
                return Err(Error::malformed("invalid huffman code"));
            }
            pending_bits += 1;
            pending_all_ones &= bit == 1;
            cur = next;
            let sym = trie[cur].symbol;
            if sym >= 0 {
                if sym == 256 {
                    return Err(Error::malformed("unexpected huffman EOS symbol"));
                }
                out.push(sym as u8);
                cur = 0;
                pending_bits = 0;
                pending_all_ones = true;
            }
        }
    }
    if pending_bits > 0 && (pending_bits > 7 || !pending_all_ones) {
        return Err(Error::malformed("invalid huffman padding"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{Decoder, HUFFMAN_LENGTHS, encode, huffman_decode};

    #[test]
    fn huffman_table_satisfies_kraft_inequality() {
        let sum: u64 = HUFFMAN_LENGTHS.iter().map(|&l| 1u64 << (30 - l)).sum();
        assert_eq!(sum, 1u64 << 30);
    }

    #[test]
    fn decodes_rfc7541_huffman_examples() {
        let www = [
            0xf1, 0xe3, 0xc2, 0xe5, 0xf2, 0x3a, 0x6b, 0xa0, 0xab, 0x90, 0xf4, 0xff,
        ];
        assert_eq!(
            huffman_decode(&www).expect("decode www"),
            b"www.example.com"
        );
        let no_cache = [0xa8, 0xeb, 0x10, 0x64, 0x9c, 0xbf];
        assert_eq!(
            huffman_decode(&no_cache).expect("decode no-cache"),
            b"no-cache"
        );
    }

    #[test]
    fn decodes_rfc7541_c41_header_block() {
        let block = [
            0x82, 0x86, 0x84, 0x41, 0x8c, 0xf1, 0xe3, 0xc2, 0xe5, 0xf2, 0x3a, 0x6b, 0xa0, 0xab,
            0x90, 0xf4, 0xff,
        ];
        let mut decoder = Decoder::default();
        let headers = decoder.decode(&block).expect("decode c41");
        assert_eq!(
            headers,
            vec![
                (":method".into(), "GET".into()),
                (":scheme".into(), "http".into()),
                (":path".into(), "/".into()),
                (":authority".into(), "www.example.com".into()),
            ]
        );
    }

    #[test]
    fn roundtrips_encode_decode() {
        let mut decoder = Decoder::default();
        let encoded = encode([
            (":method", "POST"),
            (":path", "/items"),
            ("content-type", "application/json"),
            ("x-custom", "abc"),
        ]);
        let decoded = decoder.decode(&encoded).expect("decode");
        assert_eq!(
            decoded,
            vec![
                (":method".into(), "POST".into()),
                (":path".into(), "/items".into()),
                ("content-type".into(), "application/json".into()),
                ("x-custom".into(), "abc".into()),
            ]
        );
    }
}
