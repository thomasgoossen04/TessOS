---
name: adding-a-dependency
description: The g1 dependency policy - std only by default, external crates only for things we should not reinvent (crypto, SIMD, low-level OS/graphics bindings), human approval required, deps.allow and [workspace.dependencies], measuring a crate's cost. Use whenever code seems to need a crate from crates.io.
---

# Adding a dependency

g1's first goal is fast compile times, and the dependency tree is where most build time goes. The
default answer to "should we add a crate?" is **no: write it ourselves**, even when that is more work.

## What is allowed

A crate is acceptable only when reinventing it would be wrong or unreasonable:

- **Cryptography** (algorithms where a home-made version is a security risk).
- **SIMD and other low-level CPU wrappers** where std doesn't provide them.
- **Low-level platform and graphics bindings**: `windows-sys`, Vulkan/Metal/Direct3D/OpenGL bindings,
  and other thin FFI layers onto OS APIs.
- Possibly specialized algorithms that are huge and well-proven (compression, shader translation),
  decided case by case.

Never acceptable: async runtimes (`tokio`, ...), `syn`/`quote`/`proc-macro2`, `serde`, `anyhow`/`thiserror`,
logging/CLI/utility frameworks, `lazy_static`/`once_cell` (std has `LazyLock`/`OnceLock`), `libc` for
what std already offers, and anything pulled in for convenience.

Prefer, in this order: a crate with no dependencies of its own; a bindings crate with no build script;
a crate whose default features you can switch off.

## Procedure

1. **Check that you really need it.** Look in std and `g1-core`; consider writing the part you need.
2. **Measure.** In a scratch project outside the repo, add the crate with the features you need and run
   `cargo tree -e normal,build --target all` (count the crates) and `cargo build --timings` from a clean
   state (note the time). Note whether it has a `build.rs` or proc macros.
3. **Ask the human.** Say what the crate is for, why we shouldn't write it, the transitive crate count,
   the clean build time, and the alternative you rejected. Wait for an explicit yes.
4. **Add it** once approved:
   - to `[workspace.dependencies]` in the root `Cargo.toml`, with `default-features = false` and only
     the features needed;
   - in the crate that uses it, as `name = { workspace = true }`, optional behind a feature if only
     part of the block needs it, and platform-gated
     (`[target.'cfg(windows)'.dependencies]`) when only one platform uses it;
   - to `deps.allow`: the crate **and every crate it pulls in**, each line `name  # reason`, grouped
     under a comment naming the direct dependency and the date it was approved.
5. Run `cargo xtask check`; its dependency audit fails until `deps.allow` covers the whole tree.

## Upgrading or removing

An upgrade that pulls in new transitive crates needs approval like a new dependency. When you remove a
dependency, remove its lines from `deps.allow` too (the audit reports allowed entries that are no
longer used).
