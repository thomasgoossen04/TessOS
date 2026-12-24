//! `HashMap` and `HashSet` with a fast, non-cryptographic hasher (the multiply-rotate scheme of
//! rustc's FxHash). std's default SipHash resists collision attacks from untrusted keys, at several
//! times the cost per key; most maps never see untrusted keys.

use std::hash::{BuildHasher, Hasher};

/// A std `HashMap` using [`FastHasher`]. Create one with `HashMap::default()`.
pub type HashMap<K, V> = std::collections::HashMap<K, V, FastState>;

/// A std `HashSet` using [`FastHasher`]. Create one with `HashSet::default()`.
pub type HashSet<T> = std::collections::HashSet<T, FastState>;

/// Builds [`FastHasher`]s. Every hasher starts from the same state, so hashes are the same on
/// every run and platform of the same pointer width.
#[derive(Clone, Copy, Default, Debug)]
pub struct FastState;

impl BuildHasher for FastState {
    type Hasher = FastHasher;

    fn build_hasher(&self) -> FastHasher {
        FastHasher::default()
    }
}

/// A fast hasher for keys that don't come from untrusted input.
#[derive(Clone, Copy, Default, Debug)]
pub struct FastHasher {
    hash: u64,
}

const K: u64 = 0xf135_7aea_2e62_a9c5;

impl FastHasher {
    fn add(&mut self, word: u64) {
        self.hash = self.hash.wrapping_add(word).wrapping_mul(K);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for chunk in chunks {
            self.add(u64::from_le_bytes(*chunk));
        }
        if !rest.is_empty() {
            let mut last = [0u8; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(last));
        }
        self.add(bytes.len() as u64);
    }

    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    fn write_u128(&mut self, i: u128) {
        self.add(i as u64);
        self.add((i >> 64) as u64);
    }

    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    fn finish(&self) -> u64 {
        self.hash.rotate_left(26)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(value: impl std::hash::Hash) -> u64 {
        FastState.hash_one(value)
    }

    #[test]
    fn maps_work_with_default() {
        let mut map: HashMap<&str, u32> = HashMap::default();
        map.insert("a", 1);
        map.insert("b", 2);
        assert_eq!(map["b"], 2);
        let set: HashSet<u32> = (0..100).collect();
        assert!(set.contains(&42));
    }

    #[test]
    fn equal_values_hash_equally() {
        assert_eq!(hash("hello"), hash(String::from("hello")));
        assert_eq!(hash((1u32, 2u8)), hash((1u32, 2u8)));
    }

    #[test]
    fn similar_values_hash_differently() {
        assert_ne!(hash("ab"), hash("ba"));
        assert_ne!(hash([0u8; 7].as_slice()), hash([0u8; 8].as_slice()));
        assert_ne!(hash(1u64), hash(2u64));
    }

    #[test]
    fn sequential_keys_spread_over_the_low_bits() {
        let buckets: HashSet<u64> = (0..1024u64).map(|i| hash(i) & 1023).collect();
        assert!(
            buckets.len() > 600,
            "only {} of 1024 buckets used",
            buckets.len()
        );
    }
}
