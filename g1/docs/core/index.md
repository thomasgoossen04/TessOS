# g1-core

`g1-core` holds the things nearly every Rust program needs and would otherwise pull in heavy crates
or boilerplate for: parallel loops, jobs, arenas, handles and similar building blocks. It depends on
nothing outside std, so it adds almost nothing to a build. Its proc macros live in `g1-core-macros`,
which uses only the compiler's own `proc_macro` crate; users never depend on it directly.

Every item of `g1-core` is re-exported at the root of the `g1` crate, so users write
`g1::parallel_for!` rather than `g1::core::parallel_for!`.

- [parallel-for.md](parallel-for.md): `parallel_for!` and the `parallel_*` functions: loops on every core.
- [jobs.md](jobs.md): the job pool, `scope`, `spawn` and `join`.
- [pool.md](pool.md): `Pool<T>` and `Handle<T>`: objects that refer to each other without references.
- [arena.md](arena.md): `Arena`, a bump allocator for data that is freed all at once.
- [random.md](random.md): `Rng`, a small, fast, seedable random number generator.
- [hashing.md](hashing.md): `HashMap` and `HashSet` with a fast hasher.
- [sync.md](sync.md): `Mutex` and `RwLock` without lock poisoning.
- [timing.md](timing.md): `Stopwatch` and `time!`, for measuring how long code takes.
- [errors.md](errors.md): `error!`, which declares an error enum with its messages.
- [bitflags.md](bitflags.md): `bitflags!`, named bit flags with set operations.
- [program.md](program.md): `current_exe`, for starting the program again after an update replaced it.
