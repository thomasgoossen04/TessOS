---
name: new-building-block
description: Checklist for adding a new building block (crate) to g1 - crates/<block> layout, Cargo.toml template, sys/ module for platform code, wiring it into the umbrella g1 crate as a feature, docs, its skill and tests. Use when starting a new crate or splitting one off.
---

# Adding a building block

A building block is one crate that solves one area (`gpu`, `fs`, `net`, ...). Before you make one,
check that it doesn't belong in `g1-core` (small, broadly useful things do) or in an existing block.
Agree on the block's purpose and its rough public API with the human before writing much code.

## Layout

```
crates/<block>/
├── Cargo.toml
└── src/
    ├── lib.rs            # //! crate docs, the public API (re-exported flat), tests
    ├── <topic>.rs        # one file per topic, named for what it is about
    └── sys/              # only if the block touches the OS or a platform API
        ├── mod.rs        # picks the backend; the one place with #[cfg(target_os)]
        ├── linux.rs
        ├── macos.rs
        └── windows.rs
crates/<block>-macros/    # only if the block needs proc macros (see writing-macros)
```

`sys/mod.rs` gives the rest of the crate a single internal interface (functions or a struct with the
same signatures on every platform), so platform differences never leak out of `sys/`:

```rust
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux as platform;
// ... the same for "macos" and "windows"
```

## Cargo.toml

```toml
[package]
name = "g1-<block>"
description = "<one sentence: what the block is for>"
version = "0.1.0"
edition.workspace = true
license.workspace = true
publish.workspace = true

[features]
default = []

[dependencies]
g1-core = { workspace = true }

[lints]
workspace = true
```

Every dependency is `{ workspace = true }`. External ones need approval first (`adding-a-dependency`).
Platform-only dependencies go under `[target.'cfg(windows)'.dependencies]` etc.

## Wiring it up

1. Add the crate to `[workspace.dependencies]` in the root `Cargo.toml`:
   `g1-<block> = { path = "crates/<block>" }`.
2. In `crates/g1/Cargo.toml`: `g1-<block> = { workspace = true, optional = true }` and the feature
   `<block> = ["dep:g1-<block>"]`. Never add it to `default`: the umbrella's default is only core.
3. In `crates/g1/src/lib.rs`: `#[cfg(feature = "<block>")] pub use g1_<block> as <block>;`
4. Add a row for the block to the layout list in `AGENTS.md` only if agents need to know something
   special about it; otherwise the crate's `//!` docs are enough.

## Versions

A new crate starts at `0.1.0` and stays `0.x` until the human declares the block done, at which
point it becomes `1.0.0` (see `versioning`). Adding a block to the umbrella is a change to `g1`, so
bump `g1` as well.

## Done means

- `docs/<block>/index.md` says what the block is, why it exists and how to use it, and
  `docs/index.md` lists it (see `writing-docs`). `lib.rs` has a short `//!` overview pointing there.
- `.agents/skills/g1-<block>/SKILL.md` exists and covers the block and its `-macros` crate (see
  "Crate skills" in `writing-docs`); `cargo xtask check` fails without it.
- `examples/<block>/` exists with a runnable showcase and `README.md` (see `writing-examples`).
- The API follows `writing-g1`; doc comments only where needed.
- Tests next to the code; at least one example of real use (doc test, `tests/` or `examples/`).
- `cargo xtask check` passes, including the other platform targets.
- `cargo xtask timings` shows what the block adds to a clean build; mention it in the commit.
