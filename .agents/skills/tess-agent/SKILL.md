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
  `Cancel`) and single-shot `ask`, validating tool arguments. A failed turn is dropped from the
  conversation. Calls have no total limit, since the owner approves them; `IDLE_CALLS` ends a turn
  whose model repeats one call or only reads guides.
- `guides/tessos.md` is the system prompt: how to operate TessOS. When an app gains a command or a
  setting an owner would ask for, or a docs topic is added, update it and the `guide` tool's topics.
- `src/translate.rs`: the `translate` tool, which makes an
  [interface catalog](../../../docs/translations/index.md). Its validation mirrors
  `g1::uic::Catalog::parse_json` and is stricter for what the model returns. Actions need the model
  client for it, so CLI and chat call the `..._with_client` forms.
- `src/action.rs` previews and executes actions (`perform` for `/dev/tty` and `perform_with_password`
  for GUI masked sudo via `sudo -k -S`). Only pacman uses sudo, and snap-pac snapshots around it.
  Bash runs through g1-proc with no-new-privileges: `shell` read-only, `run_command` with the
  owner's session and files. Relative file tools use the session’s working
  directory and g1-fs atomic replacement. Simulation returns before approval and I/O.

The wizard writes `/etc/tessos/ai.conf`. CLI overrides apply to one request. History lives in memory. Keep the model outside the
privilege boundary. Validate each package as a single name, keep executable paths and options
fixed and ask the owner before each action but reading shipped docs.
Keep the output cap, deadlines and the clean environment of `shell`. Never retry without the Linux policy.
Review the full escaped replacement before writing. File and shell results reach the model.
Exercise the loop with g1's FakeServer and keep live model calls out of automated tests.

Run `cargo test -p tess-agent` and `cargo build -p tess-agent`. Use only `--simulate` on a
development host. Build the package with `cargo xtask repo` and install the resulting archive
with `sudo pacman -U` inside the VM. Keep runtime dependencies in `pkg/tess-agent/PKGBUILD`
and the installed package list in the installer's `src/plan.rs` in sync.
