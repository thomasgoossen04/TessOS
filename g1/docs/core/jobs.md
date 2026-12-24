# Jobs: scope, spawn and join

The job pool runs work on every core without async, without a runtime to set up and without
`Arc`-wrapping your data. This page covers starting jobs by hand; for loops over data, use
[`parallel_for!`](parallel-for.md), which builds on the same pool.

## The pool

There is one pool per process, started the first time it is needed. It has one worker thread less
than the machine has cores, because the thread that starts or waits for work always helps: while a
thread waits for a job, it runs other queued jobs. That is also why waiting inside a job, or starting
a scope inside a job, never deadlocks.

- `G1_WORKERS=n` (environment variable) sets the number of workers.
- `g1::set_worker_count(n)` does the same from code, and wins over the variable. Call it before any
  parallel work; it panics once the pool is running.
- With `0` workers every job runs inline on the thread that starts it. Programs must give the same
  results that way (apart from the order in which jobs run), which makes it the first thing to try
  when parallel code misbehaves.
- `g1::worker_count()` returns the number of workers.

## `scope`: jobs that borrow

`scope` runs a closure that can start jobs with `s.spawn(...)`. The jobs may borrow anything that
outlives the scope, mutably too, and `scope` returns only after all of them have finished:

```rust
let mut pixels = vec![0u8; 1024];
let (top, bottom) = pixels.split_at_mut(512);
let checksum = g1_core::scope(|s| {
    s.spawn(|| top.fill(1));
    let job = s.spawn(|| { bottom.fill(2); bottom.len() });
    job.wait()
});
assert_eq!(checksum, 512);
assert_eq!(pixels[0] + pixels[1023], 3);
```

`s.spawn` returns a `ScopedJob`: `wait()` blocks until the job is done and gives its result,
`is_done()` checks without blocking. Jobs you don't wait for are waited for at the end of the scope.
The borrow checker does the race checking: two jobs can't both borrow the same data mutably.

## `spawn`: jobs that outlive the caller

`g1::spawn` starts a job that owns everything it uses (`'static`), and returns a `Job<T>` with the
same `wait()` and `is_done()`. The job runs whether or not anyone waits for it.

```rust
let job = g1_core::spawn(|| (1..=10u64).product::<u64>());
assert_eq!(job.wait(), 3_628_800);
```

## `join`

`g1::join(a, b)` runs two closures, possibly at the same time, and returns both results. It is the
shortest way to split a recursive algorithm in two:

```rust
fn sum(xs: &[u64]) -> u64 {
    if xs.len() < 1000 {
        return xs.iter().sum();
    }
    let (left, right) = xs.split_at(xs.len() / 2);
    let (a, b) = g1_core::join(|| sum(left), || sum(right));
    a + b
}
let data: Vec<u64> = (0..100_000).collect();
assert_eq!(sum(&data), 4_999_950_000);
```

## Panics

A panic in a job is caught and passed on, so it never kills a worker:

- `Job::wait` continues the job's panic on the waiting thread.
- In a scope, the panic continues out of `scope` once every job has finished, whether or not the job
  was waited for. `ScopedJob::wait` on a panicked job panics as well, so code after it doesn't run.
