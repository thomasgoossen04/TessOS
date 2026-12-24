//! `Rng`: a small, fast random number generator (wyrand). Not for cryptography. The same seed gives
//! the same sequence on every platform. Ranges use Lemire's multiply-and-reject method, so every
//! value in a range is equally likely.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::ops::Range;

/// A random number generator: fast, small (8 bytes) and seedable.
///
/// ```
/// let mut rng = g1_core::Rng::new(42);
/// let roll = rng.range(1..7);
/// assert!((1..7).contains(&roll));
/// assert_eq!(g1_core::Rng::new(42).range(1..7), roll);
/// ```
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// A generator that produces the same sequence for the same `seed`, everywhere.
    pub fn new(seed: u64) -> Rng {
        Rng { state: seed }
    }

    /// A generator seeded differently on every call, from the OS's randomness.
    pub fn from_entropy() -> Rng {
        let mut hasher = RandomState::new().build_hasher();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        hasher.write_u128(nanos);
        Rng::new(hasher.finish())
    }

    pub fn u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0xa076_1d64_78bd_642f);
        let t = u128::from(self.state) * u128::from(self.state ^ 0xe703_7ed1_a0b4_28db);
        (t >> 64) as u64 ^ t as u64
    }

    pub fn u32(&mut self) -> u32 {
        (self.u64() >> 32) as u32
    }

    /// In `[0, 1)`.
    pub fn f64(&mut self) -> f64 {
        (self.u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// In `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        (self.u64() >> 40) as f32 * (1.0 / (1u32 << 24) as f32)
    }

    pub fn bool(&mut self) -> bool {
        self.u64() >> 63 == 1
    }

    /// A value in `range` (end excluded). Works for every integer type up to 64 bits and for
    /// floats. Panics if the range is empty.
    pub fn range<T: RangeValue>(&mut self, range: Range<T>) -> T {
        T::sample(self, range)
    }

    /// A random item of `items`, or `None` if it is empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            return None;
        }
        items.get(self.below(items.len() as u64) as usize)
    }

    /// Puts `items` in a random order (Fisher–Yates).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }

    fn below(&mut self, n: u64) -> u64 {
        let mut m = u128::from(self.u64()) * u128::from(n);
        if (m as u64) < n {
            let threshold = n.wrapping_neg() % n;
            while (m as u64) < threshold {
                m = u128::from(self.u64()) * u128::from(n);
            }
        }
        (m >> 64) as u64
    }
}

/// A type [`Rng::range`] can produce: integers up to 64 bits, `f32` and `f64`.
pub trait RangeValue: Copy + PartialOrd {
    #[doc(hidden)]
    fn sample(rng: &mut Rng, range: Range<Self>) -> Self;
}

macro_rules! int_range {
    ($($t:ty => $u:ty),*) => {$(
        impl RangeValue for $t {
            fn sample(rng: &mut Rng, range: Range<Self>) -> Self {
                assert!(range.start < range.end, "Rng::range called with an empty range");
                let span = range.end.wrapping_sub(range.start) as $u as u64;
                range.start.wrapping_add(rng.below(span) as $t)
            }
        }
    )*};
}

int_range!(
    u8 => u8, u16 => u16, u32 => u32, u64 => u64, usize => usize,
    i8 => u8, i16 => u16, i32 => u32, i64 => u64, isize => usize
);

macro_rules! float_range {
    ($($t:ident),*) => {$(
        impl RangeValue for $t {
            fn sample(rng: &mut Rng, range: Range<Self>) -> Self {
                assert!(range.start < range.end, "Rng::range called with an empty range");
                let value = range.start + (range.end - range.start) * rng.$t();
                if value < range.end { value } else { range.start }
            }
        }
    )*};
}

float_range!(f32, f64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_sequence() {
        let a: Vec<u64> = (0..10).scan(Rng::new(7), |r, _| Some(r.u64())).collect();
        let b: Vec<u64> = (0..10).scan(Rng::new(7), |r, _| Some(r.u64())).collect();
        assert_eq!(a, b);
        assert_ne!(a[0], a[1]);
    }

    #[test]
    fn the_sequence_is_fixed_across_versions_and_platforms() {
        let mut rng = Rng::new(1);
        assert_eq!(
            [rng.u64(), rng.u64(), rng.u64()],
            [
                0xcdef_1695_e1f8_ed2c,
                0x61d6_d24b_1c9a_ad40,
                0x8cf8_80c2_2eeb_fadf
            ]
        );
    }

    #[test]
    fn ranges_stay_in_bounds_and_hit_every_value() {
        let mut rng = Rng::new(3);
        let mut seen = [false; 10];
        for _ in 0..1000 {
            let v = rng.range(-5i8..5);
            assert!((-5..5).contains(&v));
            seen[(v + 5) as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn full_width_ranges_work() {
        let mut rng = Rng::new(4);
        let v = rng.range(i64::MIN..i64::MAX);
        assert!(v < i64::MAX);
        let f = rng.range(-1.0f32..1.0);
        assert!((-1.0..1.0).contains(&f));
    }

    #[test]
    fn floats_are_in_the_unit_interval() {
        let mut rng = Rng::new(5);
        for _ in 0..1000 {
            assert!((0.0..1.0).contains(&rng.f64()));
            assert!((0.0..1.0).contains(&rng.f32()));
        }
    }

    #[test]
    fn shuffle_keeps_every_item() {
        let mut items: Vec<u32> = (0..100).collect();
        Rng::new(6).shuffle(&mut items);
        assert_ne!(items, (0..100).collect::<Vec<_>>());
        items.sort();
        assert_eq!(items, (0..100).collect::<Vec<_>>());
    }

    #[test]
    fn pick_returns_none_only_for_empty_slices() {
        let mut rng = Rng::new(8);
        assert_eq!(rng.pick::<u8>(&[]), None);
        assert_eq!(rng.pick(&[9]), Some(&9));
    }

    #[test]
    #[should_panic(expected = "empty range")]
    fn an_empty_range_panics() {
        Rng::new(0).range(3u32..3);
    }
}
