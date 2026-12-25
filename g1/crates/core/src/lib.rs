//! The foundation of g1: building blocks that make everyday Rust easier and faster to write and to
//! compile. Depends on nothing outside std; its proc macros live in `g1-core-macros`, which uses only
//! the compiler's `proc_macro`. Re-exported at the root of the `g1` crate. See `docs/core/`.

mod arena;
mod bitflags;
mod error;
mod hash;
mod jobs;
mod parallel;
mod pool;
mod program;
mod rng;
mod sync;
mod time;

pub use arena::Arena;
pub use hash::{FastHasher, FastState, HashMap, HashSet};
pub use jobs::{Job, Scope, ScopedJob, join, scope, set_worker_count, spawn, worker_count};
pub use parallel::{
    parallel_chunks, parallel_chunks_mut, parallel_for_each, parallel_for_each_mut, parallel_map,
};
pub use pool::{Handle, Pool};
pub use program::current_exe;
pub use rng::{RangeValue, Rng};
pub use sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
pub use time::Stopwatch;

#[doc(hidden)]
pub use g1_core_macros as __macros;
#[doc(hidden)]
pub use parallel::reduce as __reduce;
#[doc(hidden)]
pub use time::report as __report_time;

/// Runs a loop body in parallel on the job pool. See `docs/core/parallel-for.md`.
///
/// ```
/// let mut speeds = vec![1.0f32; 1000];
/// let mut total = 0.0;
/// g1_core::parallel_for!(v in &mut speeds reduce(+: total) {
///     *v *= 2.0;
///     total += *v;
/// });
/// assert_eq!(total, 2000.0);
/// ```
///
/// `break` and `return` can't leave the body, since every chunk runs as its own job:
///
/// ```compile_fail
/// g1_core::parallel_for!(i in 0..10 { if i == 5 { break; } });
/// ```
///
/// ```compile_fail
/// g1_core::parallel_for!(i in 0..10 { if i == 5 { return; } });
/// ```
///
/// The body may only write to the loop variable and `reduce` variables:
///
/// ```compile_fail
/// let mut count = 0;
/// g1_core::parallel_for!(i in 0..10 { count += i; });
/// ```
///
/// An index binding needs a slice:
///
/// ```compile_fail
/// g1_core::parallel_for!(i, x in 0..10 { });
/// ```
///
/// Unknown reductions are rejected:
///
/// ```compile_fail
/// let mut n = 0;
/// g1_core::parallel_for!(i in 0..10usize reduce(-: n) { n -= i; });
/// ```
#[macro_export]
macro_rules! parallel_for {
    ($($tokens:tt)*) => { $crate::__macros::parallel_for!($crate; $($tokens)*) };
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/jobs.md")]
struct DocsJobs;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/parallel-for.md")]
struct DocsParallelFor;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/pool.md")]
struct DocsPool;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/arena.md")]
struct DocsArena;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/random.md")]
struct DocsRandom;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/hashing.md")]
struct DocsHashing;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/sync.md")]
struct DocsSync;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/timing.md")]
struct DocsTiming;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/errors.md")]
struct DocsErrors;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/program.md")]
struct DocsProgram;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/bitflags.md")]
struct DocsBitflags;
