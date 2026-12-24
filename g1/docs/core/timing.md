# Timing code

`Stopwatch` measures elapsed time; `time!` wraps an expression and prints how long it took.

```rust
use g1_core::Stopwatch;

let mut watch = Stopwatch::start();
let data: Vec<u64> = (0..10_000).collect();
let build_time = watch.lap();
let total = g1_core::time!("sum", data.iter().sum::<u64>());
let sum_time = watch.lap();
assert_eq!(total, 49_995_000);
assert!(build_time.as_secs() < 60 && sum_time.as_secs() < 60);
```

- `Stopwatch::start()` starts measuring. `elapsed()` gives a `Duration`, `elapsed_ms()` the same as
  an `f64` in milliseconds, and `lap()` returns the time so far and starts over.
- `time!(label, expr)` evaluates `expr`, prints `label: 1.234 ms` to stderr and returns the value of
  `expr`, so it can wrap any expression in place: `let mesh = time!("load mesh", load(path)?);`.

Both use `std::time::Instant`, which is monotonic on every platform: it never goes backwards when the
system clock is changed. Measure release builds; debug builds can be many times slower.
