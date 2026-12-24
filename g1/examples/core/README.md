# `g1-core` example

`g1-core` is the zero-dependency foundation of `g1`. It replaces common everyday crates (`rayon`,
`slotmap`, `bumpalo`, `rand`, `rustc-hash`, `parking_lot`, `thiserror`, `bitflags`) with small,
fast-compiling primitives re-exported directly at the root of `g1`.

## What this example demonstrates

- `Rng` for fast, deterministic random numbers
- `parallel_for!` with `reduce` for data-parallel loops across worker threads
- `join` for running two tasks in parallel
- `Pool` and generational `Handle` for safe slot-based storage
- `Arena` for temporary bump allocation with `reset`
- `HashMap` (fast hasher for trusted keys) and `Mutex` (unpoisoned lock)
- `bitflags!` and `error!` macros
- `Stopwatch` and `time!` for quick timing

## Running

```sh
cargo run -p example-core
```

For full documentation, see [docs/core/index.md](../../docs/core/index.md).
