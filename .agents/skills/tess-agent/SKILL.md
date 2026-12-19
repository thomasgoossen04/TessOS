---
name: tess-agent
description: Owner-reviewed package installs with a local model. Use when using or changing anything in crates/agent.
---

# tess-agent

See [the agent guide](../../../docs/agent/index.md) for the CLI and VM test.

- `src/main.rs` parses the request and server address, prompts through `/dev/tty` and runs
  fixed commands through sudo. Simulation returns before opening the terminal or running sudo.
- `src/session.rs` takes the root snapshot, runs the bounded g1-llm conversation and validates
  tool arguments. The command callback lets tests record each action without running it.

Configuration comes from arguments. History lives in memory. Keep the model outside the
privilege boundary. Validate each package as a single name, keep executable paths and options
fixed and ask the owner before each command. A failed snapshot must prevent the first request.
Exercise the loop with g1's FakeServer and keep live model calls out of automated tests.

Run `cargo test -p tess-agent` and `cargo build -p tess-agent`. Use only `--simulate` on a
development host. Build the package with `cargo xtask repo` and install the resulting archive
with `sudo pacman -U` inside the VM. Keep runtime dependencies in `pkg/tess-agent/PKGBUILD`
and the installed package list in the installer's `src/plan.rs` in sync.
