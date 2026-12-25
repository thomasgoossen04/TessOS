---
name: g1-core
description: Working with g1-core (and its proc-macro crate g1-core-macros) - what it provides (parallel_for!, scope/spawn/join, Pool/Handle, Arena, Rng, HashMap/HashSet, Mutex/RwLock, Stopwatch/time!, error!, bitflags!), which item replaces which crate or hand-written code, how each is built, the invariants it relies on and the pitfalls when changing it. Use when writing code that could use g1-core, and before changing anything in crates/core or crates/core-macros.
---

# g1-core

The foundation every other block builds on: small, broadly useful things that replace common crates
or boilerplate, with no dependencies outside std. Users reach everything at the root of `g1`
(`g1::parallel_for!`, `g1::Pool`). How each part works for users is in `docs/core/`; this skill is
about using it from g1 code and changing it.

## What's in it

| Item | For | File | Docs |
|------|-----|------|------|
| `parallel_for!` | loops over ranges and slices on every core, with `reduce` | `core-macros/src/parallel_for.rs`, `core/src/lib.rs` | `parallel-for.md` |
| `parallel_for_each(_mut)`, `parallel_map`, `parallel_chunks(_mut)` | the same as plain functions; what the macro expands to | `core/src/parallel.rs` | `parallel-for.md` |
| `scope`, `spawn`, `join`, `Job`, `ScopedJob`, `worker_count`, `set_worker_count` | separate tasks on the job pool | `core/src/jobs.rs` | `jobs.md` |
| `Pool<T>`, `Handle<T>` | objects that refer to each other | `core/src/pool.rs` | `pool.md` |
| `Arena` | data freed all at once | `core/src/arena.rs` | `arena.md` |
| `Rng`, `RangeValue` | seedable, fast random numbers | `core/src/rng.rs` | `random.md` |
| `HashMap`, `HashSet`, `FastState`, `FastHasher` | std maps with a fast hasher | `core/src/hash.rs` | `hashing.md` |
| `Mutex`, `RwLock` (+ std guards) | locks without poisoning | `core/src/sync.rs` | `sync.md` |
| `Stopwatch`, `time!` | measuring code | `core/src/time.rs` | `timing.md` |
| `error!` | error enums with messages, `From` and `source` | `core/src/error.rs` | `errors.md` |
| `bitflags!` | named bit flags | `core/src/bitflags.rs` | `bitflags.md` |
| `current_exe` | starting the program again after an update replaced its file | `core/src/program.rs` | `program.md` |

## Use it instead of

| Instead of | Use |
|------------|-----|
| `rayon`, hand-rolled thread pools, `std::thread::scope` for data work | `parallel_for!`, `parallel_map`, `scope`, `spawn`, `join` |
| `slotmap`, `Rc<RefCell<..>>` graphs, raw indices into a `Vec` that shrinks | `Pool<T>` and `Handle<T>` |
| `bumpalo`, `typed-arena`, many small `Box`es freed together | `Arena` |
| `rand`, `fastrand` | `Rng` |
| `rustc-hash`, `ahash`, `fxhash`, std's SipHash for trusted keys | `g1_core::HashMap` / `HashSet`, created with `::default()` |
| `parking_lot`, `std::sync::Mutex` + `.lock().unwrap()` | `g1_core::Mutex` / `RwLock` |
| `thiserror`, hand-written `Display`/`Error`/`From` | `error!` |
| `bitflags` | `bitflags!` |
| `std::env::current_exe` to start the program again | `current_exe` |
| `Instant::now()` + `eprintln!` | `Stopwatch`, `time!` |

Inside g1's own crates, depend on `g1-core` and use these; don't add the crates above.

## How it's built

- **Layout.** One file per topic, all re-exported flat from `lib.rs`. Every `docs/core/*.md` page is
  included in `lib.rs` as a `#[cfg(doctest)]` struct, so its examples run as tests.
- **Hidden items macros expand to.** `__macros` (the `g1-core-macros` crate), `__reduce`
  (`parallel::reduce`: `Identity`, `zero_like`, `one_like`, `ChunkEnd`) and `__report_time` are
  `#[doc(hidden)] pub` because generated code names them through `$crate`. Renaming one means
  changing the code that generates it.
- **Job pool** (`jobs.rs`). One `OnceLock<Workers>`: a `Mutex<VecDeque<Task>>` plus one `Condvar`,
  started on first use. Workers and waiting threads both pop from the queue; a waiter checks its
  condition *under the queue lock* and every finished job calls `notify_finished` (lock, then
  `notify_all`), so no wakeup is lost. With zero workers, `submit` runs the task inline.
- **Scope soundness.** `Scope::spawn` transmutes a `'scope` task to `'static`. That is sound only
  because (1) `scope` waits until `pending == 0` before returning, also when its closure panicked
  (`catch_unwind`, then wait, then resume), and (2) a task touches nothing it borrowed after its
  `fetch_sub` on `pending`, having already dropped its `Arc` to the job state. Every task body runs
  under `catch_unwind`, so a worker never unwinds. Keep all three properties in any change.
- **Panics.** A detached job's payload goes to its `Job` and resumes on `wait`. A scoped job's payload
  goes to the scope (the first one wins); `ScopedJob::wait` resumes with a private marker, and
  `scope` then resumes the job's original payload.
- **Chunking** (`parallel.rs`). `split` makes `min(len, 4 × (workers + 1), 256)` contiguous chunks;
  every chunk is one scoped job writing its result into its own slot, so results come back in chunk
  order. That order is what makes `reduce` deterministic for a given worker count.
- **`parallel_for!`** (`core-macros`). A `macro_rules!` front-end in `lib.rs` passes `$crate;` to a
  hand-written proc macro (see `writing-macros`). It parses `[index,] pattern in source
  [reduce(...)] { body }`; a source with a top-level `..` is a range, `&mut ...` a mutable slice,
  anything else a shared slice. Code is generated as a string with placeholders (`__g1_crate`,
  `__g1_pat`, `__g1_expr`, `__g1_body`, `__g1_index`, `__g1_v0`...), parsed, and the user's original
  tokens are substituted in. `check_body` rejects `break`/`return` that would leave the body, and
  every chunk closure returns `ChunkEnd` so a `return` it misses is still a type error.
- **`Arena`.** Blocks from `std::alloc`, aligned to 16, at least 4 KiB and doubling; a bump pointer
  aligned with `align_offset`; `reset` merges all blocks into one of their total size. Values must
  not need `Drop` (an inline `const` assert), which is what makes never running destructors sound.
- **`Rng`** is wyrand; `the_sequence_is_fixed_across_versions_and_platforms` pins its output, which
  users rely on for replays and procedural generation. Changing the algorithm or the way ranges,
  floats or `shuffle` consume numbers breaks seeded output: raise it with the human first.
- **`FastHasher`** is the multiply-rotate scheme of rustc's FxHash. Hash values are deterministic but
  not promised to users, so the scheme may change for better quality or speed.
- **`error!` and `bitflags!`** are `macro_rules!`. `error!` munches variants into three lists
  (declarations, display arms, wrapped sources) and emits everything in its last rule; a struct
  variant whose only field is `source` is detected in a separate `@classify` step.

## Changing it

- **Hygiene in macros.** Identifiers that come from strings in the proc macro, or are created in one
  `macro_rules!` expansion, can't see the user's variables, and the user's code can't see them. So
  anything the user's code must refer to is the user's own token: `parallel_for!` splices the
  reduction variables and the index (`__g1_v0`, `__g1_index`), and `error!` binds the user's field
  tokens in display arms so `{field}` in a message resolves. Only `__g1_`-prefixed glue may come
  from strings or from the macro itself.
- **`compile_fail` tests pass on any error.** After adding or changing one, compile the case in a
  scratch crate in a temp directory (with `g1-core` as a path dependency) and check that the
  message is the intended one.
- **Post-monomorphization checks.** The `Arena` `Drop` assert fires at `cargo build`/`cargo test`, not
  at `cargo check`; test such checks with a `compile_fail` doc test, which does a full build.
- **Generated items and lints.** Items that `bitflags!` generates use the caller's `$vis`, because
  the workspace's `unreachable_pub` lint fires on `pub` items of a private type. Generated `match`
  and `if let` chains avoid `_ =>` arms that trigger clippy in the caller's crate.
- **Testing parallel code.** Run `cargo test -p g1-core` several times and with `G1_WORKERS=0` and
  `G1_WORKERS=1`; a race or a lost wakeup shows up as a hang or a flaky failure. Usage tests for
  `parallel_for!` live in `crates/core/tests/parallel_for.rs`, and code generation is unit-tested in
  `core-macros` without the compiler. If a nightly toolchain with Miri is available, run
  `cargo +nightly miri test -p g1-core` after touching `unsafe` code (`jobs.rs`, `arena.rs`).
- **Adding an item.** It belongs here if it is small, broadly useful, std-only and replaces a common
  crate or boilerplate. Add the file, re-export it from `lib.rs`, write its `docs/core/` page, list
  the page in `docs/core/index.md`, include it as a doctest in `lib.rs`, and add it to both tables in
  this skill. A change to a macro's syntax updates the macro's docs page and the `compile_fail`
  tests on it.
