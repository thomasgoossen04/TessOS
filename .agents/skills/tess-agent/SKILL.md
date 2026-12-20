---
name: tess-agent
description: Owner-reviewed package, shell and file tools with Strata. Use when using or changing anything in crates/agent.
---

# tess-agent

See [the agent guide](../../../docs/agent/index.md) for the CLI and VM test.

- `src/lib.rs` exports `Strata`, `CONFIG`, `Error`, `action` and `session` so both the `tess-agent`
  CLI and `tess-chat` widget share the same agent loop and settings format. Keep parsing and writing
  compatible with `tess-installer`.
- `src/main.rs` loads settings, applies CLI overrides, prompts through `/dev/tty` and rejects
  real sessions started as root.
- `src/session.rs` holds `Conversation` (multi-turn streaming via `chat_stream`, `StreamEvent`,
  `Cancel`) and single-shot `ask`, taking the root snapshot and validating tool arguments.
- `src/action.rs` previews and executes actions (`perform` for `/dev/tty` and `perform_with_password`
  for GUI masked sudo via `sudo -k -S`). Only Snapper and pacman use sudo. Bash runs through
  g1-proc with Landlock and no-new-privileges. Relative file tools use the session’s working
  directory and g1-fs atomic replacement. Simulation returns before approval and I/O.

The wizard writes `/etc/tessos/ai.conf`. CLI overrides apply to one request. History lives in memory. Keep the model outside the
privilege boundary. Validate each package as a single name, keep executable paths and options
fixed and ask the owner before each action. A failed snapshot must prevent the first request.
Keep the shell output cap, deadline and clean environment. Never retry without the Linux policy.
Review the full escaped replacement before writing. File and shell results reach the model.
Exercise the loop with g1's FakeServer and keep live model calls out of automated tests.

Run `cargo test -p tess-agent` and `cargo build -p tess-agent`. Use only `--simulate` on a
development host. Build the package with `cargo xtask repo` and install the resulting archive
with `sudo pacman -U` inside the VM. Keep runtime dependencies in `pkg/tess-agent/PKGBUILD`
and the installed package list in the installer's `src/plan.rs` in sync.
