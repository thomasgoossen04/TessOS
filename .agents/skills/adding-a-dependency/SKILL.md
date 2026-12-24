---
name: adding-a-dependency
description: The TessOS dependency policy for Rust crates - g1 first, external crates only with the human's approval, deps.allow and [workspace.dependencies], measuring a crate's cost. Use whenever code seems to need a crate from crates.io.
---

# Adding a dependency

TessOS apps are rebuilt on the user's machine, often by an AI after it edits them. Every crate in
the tree adds to that build time and to what has to ship offline, so the default answer is **no**:
use g1, or write it here.

## Policy

TessOS follows g1's rules (`cargo g1 skill adding-a-dependency`): external crates
only for what shouldn't be reinvented (cryptography, thin OS or graphics bindings, huge proven
algorithms); never async runtimes, `serde`, `syn`/`quote`/`proc-macro2`, `anyhow`/`thiserror` or
convenience frameworks. If the need is general-purpose, it probably belongs in g1: see
"When g1 is missing something" in `using-g1`.

Crates g1 already uses are allowed through `g1/deps.allow`. TessOS's own `deps.allow` lists
only what TessOS adds.

## Procedure

1. **Check that you really need it**: std, g1, the wishlist.
2. **Measure** in a scratch project outside the repo: `cargo tree -e normal,build` (count the
   crates) and a clean `cargo build --timings` (note the time). Note any `build.rs` or proc macros,
   and any C library it links (which becomes an Arch package dependency).
3. **Ask the human**: what it is for, why not write it, the crate count, the build time, the
   alternative you rejected. Wait for an explicit yes.
4. **Add it** once approved: to `[workspace.dependencies]` with `default-features = false` and only
   the features needed; in the app as `name = { workspace = true }`; to `deps.allow`, the crate and
   everything it pulls in that g1 doesn't, under a comment naming it and the approval date.
5. Run `cargo xtask check`; its dependency audit fails until the lists cover the whole tree.

Crates below a `[member]` line in `deps.allow` are allowed in that member's tree only, for a crate
whose dependencies nothing else should get.

A crate for g1 itself follows `cargo g1 skill adding-a-dependency` and goes in `g1/deps.allow`.

## Arch packages

A package an app needs at runtime or build time goes in the app's PKGBUILD `depends`/`makedepends`,
and a package added to the ISO or the base install goes in the iso profile's package list. Name each
new one to the human in your report; keep the base small, since minimal by default is the point.
