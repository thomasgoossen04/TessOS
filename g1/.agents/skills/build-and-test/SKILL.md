---
name: build-and-test
description: How to build, test and check g1 - the checks that fit a change, when the heavy full cargo xtask check is worth it, type-checking for other platforms, measuring compile time with cargo xtask timings. Use before building or testing a change and before every commit.
---

# Build, test, check

Requires Rust 1.100 or newer via rustup (edition 2024; `rust-version` in the workspace `Cargo.toml`). Everything runs through `cargo xtask`, a
plain Rust tool in `xtask/` (alias in `.cargo/config.toml`), so it works the same on every OS.

| Command | What it does |
|---------|--------------|
| `cargo xtask check` | The full check, only for large edits (see below): `cargo fmt --check`, clippy with `-D warnings`, `cargo test` (all with `--workspace --all-features`), clippy for each other platform target, the dependency audit, the version check and the skill check |
| `cargo xtask check --quick` | The same for the host only; still the whole workspace |
| `cargo xtask versions` | Only the version check: a crate changed since the last push must have a new version (see `versioning`) |
| `cargo xtask skills` | Only the skill check: every building block `g1-<block>` has `.agents/skills/g1-<block>/SKILL.md` (see `writing-docs`) |
| `cargo xtask deps` | Only the dependency audit: every external crate in the tree (all platforms, all features) must be in `deps.allow`; `syn`/`quote`/`proc-macro2` never; members take dependencies only as `{ workspace = true }` |
| `cargo xtask web <example>` | Builds an example for the browser and serves it on this machine (`--no-serve` only builds); see `docs/ui/web.md` |
| `cargo xtask timings` | A clean, timed build of the whole workspace in `target/xtask-timings`, with cargo's HTML report of where the time goes |

`cargo g1` runs the lookup tool in `tool/` (see the `g1-tool` skill).

Run `cargo fmt --all` to fix formatting. Plain `cargo build`, `cargo test -p g1-core` and so on work
as usual while you iterate.

## What to check before a commit

The full check builds everything for every platform and is heavy on the computer. Run only what the
change can break:

| Change | Run |
|--------|-----|
| Docs, skills | Nothing; `cargo test -p <crate> --doc --all-features` when Rust code in `docs/` changed, `cargo xtask skills` when a block or skill was added, renamed or removed |
| One or a few blocks | `cargo fmt --all --check`, `cargo xtask versions`, and `cargo clippy -p <crate> --all-targets --all-features -- -D warnings` and `cargo test -p <crate> --all-features` for each changed crate and its example |
| The API or behaviour of a block that others use | The same, also for the blocks that use what changed |
| A `sys/` module or a `#[cfg]` for a platform | The same, and that clippy with `--target <target>` for each platform the change concerns |
| Dependencies | The row that fits, and `cargo xtask deps` |
| A large edit: a new block, a redesign, or changes across many blocks | `cargo xtask check`, once, before the last commit |

Don't run the full check to be safe, and don't rebuild it out of its parts. When a small change seems
to need it, ask the human. Say in your report what you ran.

## Other platforms

The full check type-checks every crate for `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc` and
`aarch64-apple-darwin` with `cargo clippy --target`. That needs only `rustup target add <target>`, no
linker or SDK: the check tells you the command if a target is missing. It proves that code *compiles*
everywhere (every `sys/` backend, every `#[cfg]`); it doesn't run tests there. Tests run on the host
only, so keep platform-independent logic out of `sys/` where the host tests cover it, and say in your
report when a change to a backend could only be type-checked.

It also type-checks the blocks that work in a web page for `wasm32-unknown-unknown`: `WEB_PACKAGES` in
`xtask/src/main.rs`. Add a block there when it starts to work in the browser.

If a crate gets a dependency with a C build script that can't cross-compile, tell the human instead
of removing a target from the check.

## Compile time

Compile time is a feature of g1. When a change adds a block, a macro, a generic API or a dependency,
compare `cargo xtask timings` before and after, and mention noticeable growth in the commit message.
The HTML report shows which crates and which part (frontend, codegen) cost the most;
`cargo build --timings` and `cargo rustc -- -Zself-profile` (nightly) dig deeper when needed.

## Visual output

Never take screenshots or capture the screen to check visual work (windows, rendering, UI). Verify
what you can with tests and the check, finish the task, and then, at the end and not in the middle
of the work, ask the human to look at it: say what to run and what they should see.

## Tests

- Unit tests: `#[cfg(test)] mod tests` at the bottom of the file they test.
- Rust code blocks in doc comments and in `docs/` pages are doc tests and run with `cargo test`
  (see `writing-docs` for wiring a page in).
- Cross-crate and macro usage tests: the crate's `tests/` directory; examples in `examples/`.
- Tests are deterministic and quick, and they leave nothing behind: write temporary files under
  `std::env::temp_dir()` in a directory unique to the test, and remove it.
