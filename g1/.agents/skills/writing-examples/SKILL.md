---
name: writing-examples
description: How runnable example projects in examples/ are structured, written, and kept current - one small Cargo project per building block (examples/<block>/), package naming, README.md, using the umbrella g1 crate, and verifying with cargo run and cargo xtask check. Use when adding a new building block or creating/updating an example in examples/.
---

# Writing examples

Every building block in `g1` has a small, runnable Cargo project under `examples/<block>/` that
shows how a user uses the block through the umbrella `g1` crate. Examples live inside the root
workspace (`members = ["crates/*", "examples/*", "tool", "xtask"]`) so `cargo xtask check` formats,
lints, and cross-checks them alongside the library crates without creating separate `target/`
directories or lockfiles.

## Layout

```
examples/<block>/
├── Cargo.toml
├── README.md
└── src/
    └── main.rs
```

- Name the folder after the block (without the `g1-` prefix), e.g. `examples/core/`,
  `examples/http/`.
- Multi-block showcase examples may live under a descriptive folder name such as
  `examples/web-app/` when combining several blocks.
- Examples are not published and are not versioned: set `version = "0.0.0"` and
  `publish.workspace = true`.

## Cargo.toml

```toml
[package]
name = "example-<block>"
version = "0.0.0"
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
g1 = { workspace = true, features = ["<block>"] }

[lints]
workspace = true
```

- For `core`, omit `features` (`g1 = { workspace = true }`) since `g1-core` is always enabled at
  the root of `g1`.
- Depend on `g1` from `[workspace.dependencies]`, never on `g1-<block>` directly, so the example
  exercises the exact public paths and default macro crate paths a downstream user sees.
- Do not add external dependencies to an example without following `adding-a-dependency`.

## Writing `src/main.rs`

- Start with a one-line `//!` module doc explaining what the example showcases.
- Add `#![allow(clippy::print_stdout)]` (and `clippy::print_stderr` if needed) when printing
  output, since the workspace lints warn on them.
- Keep it short, plain, and readable (follow `writing-g1`). Cover the block's main features in one
  cohesive program rather than a wall of trivial snippets.
- Make the example self-contained and exit cleanly with status 0 when possible (for instance,
  spawn a local server on `127.0.0.1:0`, call it with the client, print the responses, and shut it
  down). Do not bind a fixed port that can collide or leave background processes running.
- For interactive or visual blocks (windowing, GPU), run normally and let the user close the
  window; never take screenshots (see `build-and-test`).
- No `unwrap()` — use `?` or `expect("why")` so clippy passes with `-D warnings`.

## Writing `README.md`

Each example includes a short `README.md` covering:

1. A `#` title and 2–3 sentences explaining what the block is and what it replaces or solves.
2. A short bullet list of what the example demonstrates.
3. The command to run it: `cargo run -p example-<block>`.
4. A relative link to the block's documentation (`../../docs/<block>/index.md`).

Follow `writing-docs`: describe what the block and example are, never status, history, or plans.

## Keeping examples current

- Create `examples/<block>/` whenever adding a new building block (see `new-building-block`).
- When changing a block's public API or adding a notable feature, update its example (and
  `README.md`) in the same commit.

## Verification

1. Run the example: `cargo run -p example-<block>`.
2. Run `cargo xtask check` (checks formatting, clippy with `-D warnings` across Linux/Windows/macOS,
   tests, and the dependency audit).
