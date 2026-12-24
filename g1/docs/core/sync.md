# Mutex and RwLock

`g1::Mutex` and `g1::RwLock` are std's locks without *poisoning*. std marks a lock as poisoned when
a thread panics while holding it, so every `lock()` returns a `Result` that nearly every program
handles with `.unwrap()`. g1's `lock()`, `read()` and `write()` return the guard directly:

```rust
use g1_core::Mutex;

let log = Mutex::new(Vec::new());
g1_core::scope(|s| {
    s.spawn(|| log.lock().push("from a job"));
    log.lock().push("from the caller");
});
assert_eq!(log.into_inner().len(), 2);
```

A panic while a lock is held leaves the data as the panicking code left it, the same as any other
data that code was changing. If half-finished updates matter, keep them out of the shared data until
they are complete; the lock can't repair them either way.

| `Mutex<T>` | `RwLock<T>` | |
|------------|-------------|-|
| `lock()` | `read()`, `write()` | block until the lock is available |
| `try_lock()` | `try_read()`, `try_write()` | `None` if another thread holds it right now |
| `get_mut()` | `get_mut()` | the value through `&mut self`, without locking |
| `into_inner()` | `into_inner()` | the value, consuming the lock |

The guards are std's `MutexGuard`, `RwLockReadGuard` and `RwLockWriteGuard`, re-exported by g1, so
they work with std's `Condvar`.

Before reaching for a lock in parallel code, see whether the work can be split instead: give each
job its own part of the data ([`parallel_for!`](parallel-for.md) with `&mut` items) or combine
per-job results at the end (`reduce`). Both are faster than a shared lock and can't deadlock.
