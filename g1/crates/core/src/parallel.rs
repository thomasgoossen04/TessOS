//! Data-parallel loops on the job pool. Work is split into contiguous chunks (at most
//! `min(len, 4 × threads, 256)`), each chunk runs as one job, and per-chunk results come back in
//! chunk order, so reductions are deterministic for a given worker count. `parallel_for!` expands to
//! `parallel_chunks` and `parallel_chunks_mut`.

use std::ops::Range;

use crate::jobs::{scope, worker_count};

const MAX_CHUNKS: usize = 256;

fn split(range: Range<usize>) -> Vec<Range<usize>> {
    let len = range.end.saturating_sub(range.start);
    let count = len.min(4 * (worker_count() + 1)).min(MAX_CHUNKS);
    let mut chunks = Vec::with_capacity(count);
    let mut start = range.start;
    for i in 0..count {
        let size = len / count + usize::from(i < len % count);
        chunks.push(start..start + size);
        start += size;
    }
    chunks
}

/// Splits `range` into chunks, runs `f` on each chunk in parallel and returns the results in chunk
/// order. The building block for the other `parallel_*` functions and `parallel_for!`.
pub fn parallel_chunks<R, F>(range: Range<usize>, f: F) -> Vec<R>
where
    R: Send,
    F: Fn(Range<usize>) -> R + Sync,
{
    let chunks = split(range);
    let mut results: Vec<Option<R>> = chunks.iter().map(|_| None).collect();
    let f = &f;
    scope(|s| {
        for (slot, chunk) in results.iter_mut().zip(chunks) {
            s.spawn(move || *slot = Some(f(chunk)));
        }
    });
    results
        .into_iter()
        .map(|r| r.expect("every chunk stores its result before the scope ends"))
        .collect()
}

/// Splits `items` into chunks and runs `f(start, chunk)` on each in parallel, where `start` is the
/// index of the chunk's first item. Returns the results in chunk order.
pub fn parallel_chunks_mut<T, R, F>(items: &mut [T], f: F) -> Vec<R>
where
    T: Send,
    R: Send,
    F: Fn(usize, &mut [T]) -> R + Sync,
{
    let chunks = split(0..items.len());
    let mut results: Vec<Option<R>> = chunks.iter().map(|_| None).collect();
    let f = &f;
    scope(|s| {
        let mut rest = items;
        for (slot, chunk) in results.iter_mut().zip(chunks) {
            let (head, tail) = std::mem::take(&mut rest).split_at_mut(chunk.len());
            rest = tail;
            s.spawn(move || *slot = Some(f(chunk.start, head)));
        }
    });
    results
        .into_iter()
        .map(|r| r.expect("every chunk stores its result before the scope ends"))
        .collect()
}

/// Calls `f(i)` for every `i` in `range`, in parallel.
pub fn parallel_for_each<F>(range: Range<usize>, f: F)
where
    F: Fn(usize) + Sync,
{
    parallel_chunks(range, |chunk| chunk.for_each(&f));
}

/// Calls `f(index, item)` for every item, in parallel.
pub fn parallel_for_each_mut<T, F>(items: &mut [T], f: F)
where
    T: Send,
    F: Fn(usize, &mut T) + Sync,
{
    parallel_chunks_mut(items, |start, chunk| {
        for (offset, item) in chunk.iter_mut().enumerate() {
            f(start + offset, item);
        }
    });
}

/// Returns `f(item)` for every item, in parallel, in the order of `items`.
pub fn parallel_map<T, U, F>(items: &[T], f: F) -> Vec<U>
where
    T: Sync,
    U: Send,
    F: Fn(&T) -> U + Sync,
{
    let parts = parallel_chunks(0..items.len(), |chunk| {
        items[chunk].iter().map(&f).collect::<Vec<U>>()
    });
    let mut out = Vec::with_capacity(items.len());
    for part in parts {
        out.extend(part);
    }
    out
}

/// What `parallel_for!` expands to besides the `parallel_*` calls.
#[doc(hidden)]
pub mod reduce {
    /// The value each chunk of a `reduce(+: x)` or `reduce(*: x)` starts from.
    pub trait Identity {
        fn zero() -> Self;
        fn one() -> Self;
    }

    macro_rules! identity {
        ($($t:ty),*) => {$(
            impl Identity for $t {
                fn zero() -> Self { 0 as $t }
                fn one() -> Self { 1 as $t }
            }
        )*};
    }

    identity!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
    );

    impl Identity for bool {
        fn zero() -> Self {
            false
        }
        fn one() -> Self {
            true
        }
    }

    pub fn zero_like<T: Identity>(_: &T) -> T {
        T::zero()
    }

    pub fn one_like<T: Identity>(_: &T) -> T {
        T::one()
    }

    /// Returned by every chunk of a `parallel_for!` body, so that a `return` in the body is a type
    /// error instead of silently ending the chunk.
    pub struct ChunkEnd;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_covers_the_range_in_order() {
        for len in [0, 1, 7, 100, 10_000] {
            let chunks = split(5..5 + len);
            let mut next = 5;
            for chunk in &chunks {
                assert_eq!(chunk.start, next);
                assert!(!chunk.is_empty());
                next = chunk.end;
            }
            assert_eq!(next, 5 + len);
            assert!(chunks.len() <= MAX_CHUNKS);
        }
    }

    #[test]
    fn chunks_return_in_order() {
        let starts = parallel_chunks(0..1000, |chunk| chunk.start);
        assert!(starts.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn for_each_mut_visits_every_item_once_with_its_index() {
        let mut items = vec![0usize; 10_000];
        parallel_for_each_mut(&mut items, |i, item| *item += i);
        assert!(items.iter().enumerate().all(|(i, &x)| x == i));
    }

    #[test]
    fn map_keeps_the_order() {
        let items: Vec<u32> = (0..5000).collect();
        let doubled = parallel_map(&items, |x| x * 2);
        assert_eq!(doubled, items.iter().map(|x| x * 2).collect::<Vec<_>>());
    }

    #[test]
    fn empty_input_runs_nothing() {
        assert!(parallel_chunks(3..3, |_| -> u8 { panic!("ran a chunk") }).is_empty());
        parallel_for_each_mut(&mut [] as &mut [u8], |_, _| panic!("ran an item"));
    }
}
