---
name: writing-g1
description: The rules for writing Rust in the g1 repo - small APIs, plain data, owned values over lifetimes, error enums, no async, one API for every platform, compile-time-friendly generics, docs and tests. Use before writing, changing or reviewing any code in g1.
---

# Writing g1 code

g1 exists for two reasons: **fast compile times** and **simple code**. Every rule below serves one of
them. When two options are equally simple, pick the one that compiles faster; when they compile
equally fast, pick the one a reader understands without looking anything up.

## How to judge an API (or a feature)

1. Can a reader tell what a call does without opening its source?
2. Is there exactly one obvious way to do it? A second way makes every user learn both.
3. Does it behave the same on Linux, macOS and Windows?
4. Does it remove something people write all the time? Convenience earns its place by being used
   constantly, not by being clever once.
5. What does it cost to compile: in dependencies, in generic instantiations, in macro expansion?

## Small, plain APIs

- `pub` is a promise. Make items `pub` because callers need them, not by default. Use `pub(crate)`
  freely inside a crate.
- Keep module paths flat: users write `g1::gpu::Buffer`, not `g1::gpu::resources::buffer::Buffer`.
  Re-export from the crate root.
- Keep lifetime and generic parameters out of public signatures unless they are the point of the API
  (a container's `T`, a short-lived view or iterator).
- No typestate, no builder chains that are generic over their state, no towers of traits. A plain
  struct of options with `..Default::default()` replaces most builders:

```rust
let window = Window::open(WindowOptions {
    title: "demo".into(),
    size: (1280, 720),
    ..Default::default()
})?;
```

## Data is plain structs

- Fields with no invariants are `pub`. Add getters only when there is an invariant to protect.
- `Default` is a valid, empty state. Then most types need no constructor, and a forgotten field is
  harmless. Write `new` (or `open`, `create`) only when a value acquires resources or has invariants
  that the default does not meet.
- A value that is one of several kinds is an `enum` with data, not a kind field next to fields that
  only sometimes mean something. Don't write `_ =>` when matching your own enums: adding a variant should
  then fail to compile everywhere it has to be handled.
- Give indices, ids and units a newtype (`pub struct EntityId(pub u32);`) so they can't be mixed up.
- Data-oriented by default: keep things of the same kind together in `Vec`s/slices and process them
  in batches (`update_all(&mut particles)`), which is also what `parallel_for!` parallelizes.

## Ownership without lifetime pain

- Structs own their data. A struct with a lifetime parameter is a short-lived view, never something
  users store.
- Objects that refer to each other store handles (indices into a pool, with a generation check), not
  references, and never `Rc<RefCell<..>>` graphs.
- Data that lives for one frame, request or phase goes in an arena and is freed all at once.
- Return values by value. Take `&[T]` and `&str` for input. For hot paths that produce data, let the
  caller pass the buffer (`fn encode(&self, out: &mut Vec<u8>)`) so it can be reused.
- Use what `g1-core` provides for these (`Pool`/`Handle`, `Arena`) instead of writing your own.

## Use g1-core instead of the usual crates

Before reaching for a crate like `rayon`, `slotmap`, `rand`, `thiserror` or `bitflags`, or writing a
helper, check `g1-core`: `cargo g1 search <words>` finds an item by what it does or by the crate it
replaces, and the `g1-core` skill lists them all.

## Errors are values, bugs are panics

- Each crate (or large module) has one small `Error` enum naming what went wrong in its own terms,
  declared with `g1_core::error!`, which writes `Display`, `Debug`, `std::error::Error` and `From`.
  No `anyhow`, no `thiserror`. See `docs/core/errors.md`.
- A variant with one field named `source` wraps another error (`io::Error` → `fs::Error`): it gets a
  `From` impl, so `?` works, and is returned by `Error::source()`.
- Messages are lower case without a trailing period, and say what failed in the caller's terms.
- A broken invariant is a bug: `assert!` / `debug_assert!` / `panic!`. Don't return an error the
  caller cannot meaningfully handle.
- In library code, `unwrap()` is not allowed; `expect("why this cannot fail")` only where failure is
  impossible by construction.

```rust
g1_core::error! {
    /// What can go wrong while loading a config.
    pub enum Error {
        /// The file does not exist or can't be read.
        Io { source: std::io::Error } => "can't read config: {source}",
        /// The file was read but isn't a valid config; `line` is 1-based.
        Syntax { line: u32 } => "config syntax error on line {line}",
    }
}
```

## Traits, generics and closures

- Implement the std traits that make sense (`Debug`, `Clone`, `Copy`, `PartialEq`, `Default`,
  `Display`, `From`, `Drop`). Derive only what is used: every derive costs compile time.
- Write your own trait for an **open** set of implementations (renderers, sinks, plugins). For a closed
  set, use an enum.
- Generics are for containers and algorithms over types known at compile time. Every instantiation is
  compiled again, so keep generic functions thin: a small generic shell that calls a non-generic
  inner function, which is compiled only once.

```rust
pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<u8>, Error> {
    read_file_inner(path.as_ref())
}

fn read_file_inner(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(Error::Io)
}
```

- Prefer `&dyn Trait` / `fn` pointers on cold paths where monomorphization buys nothing.
- Closures are fine. A callback that is *stored* in a struct is a `fn` pointer or `Box<dyn Fn..>`,
  not a generic parameter that infects the struct's type.

## Concurrency

No async, no runtime. Parallel work uses `g1-core`: `parallel_for!` for loops over data, `scope`
and `spawn` for separate tasks (`docs/core/parallel-for.md`, `docs/core/jobs.md`); plain threads and
channels only for long-lived threads such as an I/O loop. Share as little mutable state as possible:
give each job its own part of the data and combine the results at the end (`reduce`). Library code
that runs in parallel works the same with `G1_WORKERS=0`, apart from the order of side effects.

## One API on every platform

- Public types and functions are identical on Linux, macOS and Windows. Code that differs per
  platform lives in the crate's `sys/` module (`sys/mod.rs` picks `sys/linux.rs`, `sys/windows.rs`,
  `sys/macos.rs`, ...), behind one internal interface. `#[cfg(target_os)]` appears nowhere else.
- Platform-specific control is an optional field in an options struct. Those fields exist on every
  platform and are ignored where they don't apply, so user code never needs `#[cfg]`:

```rust
#[derive(Default)]
pub struct WindowOptions {
    pub title: String,
    pub size: (u32, u32),
    /// Only used on macOS; ignored elsewhere.
    pub macos: MacOptions,
    /// Only used on Windows; ignored elsewhere.
    pub windows: WindowsOptions,
}
```

- Use `std::path`, never hard-coded `/` or `\`. Never assume a case-sensitive filesystem, `\n` line
  endings or a Unix signal.
- `cargo xtask check` type-checks every crate for all three platforms. Code that only builds on yours
  isn't done.

## Macros

Allowed and encouraged where they remove real friction (`parallel_for!`, shaders in Rust). Read
`writing-macros` before writing one.

## Unsafe

Allowed where it is needed (FFI, OS and GPU APIs, measured hot paths). Keep each `unsafe` block as
small as possible, put a `// SAFETY:` comment above it saying why it is sound, and wrap it in a safe
API: users of g1 never write `unsafe` to use a block.

## Functions

- Short functions that each do one thing. If a function needs a comment for each section, the sections
  are functions.
- Handle errors and special cases first and return early; the main path then reads straight down.
- A plain loop beats a clever iterator chain when the chain needs a moment to decode.

## Naming

Standard Rust naming (`snake_case`, `PascalCase`, `SCREAMING_SNAKE_CASE`) and std's vocabulary:
`new`/`open`/`with_capacity` make, `Drop`/`close` release, `get`/`get_mut`, `is_*`/`has_*`
queries, `try_*` attempts that may fail right now, `as_*` cheap views, `to_*` conversions that may
allocate, `into_*` conversions that consume. Name things after what they are in the domain, not after
patterns (`Manager`, `Helper`, `Impl`).

## Docs, comments and tests

- Comments and docs follow `writing-docs`: never about current state, a `//!` overview at the top of
  each file, `///` on items only when the name and signature don't say enough, no other comments
  except `// SAFETY:`. Longer explanations go in `docs/<crate>/`.
- Unit tests go next to the code in `#[cfg(test)] mod tests` at the bottom of the file. Test behaviour
  through the public API, one thing per test, with a name that says what should hold.
- Integration tests across blocks go in the crate's `tests/` directory, or in `examples/` when they
  are also something to show.
