---
name: tess-chat
description: Tess AI widget (Super+T) with spotlight-to-chat expansion, streamed answers, past conversations and action approvals. Use when using or changing anything in crates/chat.
---

# tess-chat

Usage, persistent toggle behavior and action approval flow: [the docs](../../../docs/chat/index.md).

## Modules

- `src/lib.rs`: `ensure_shell_conf_section`, keeping the persistent `[tess]` section in
  `~/.config/tessos/shell.conf`.
- `src/history.rs`: persistent conversation history (`~/.local/state/tessos/chat/history.json`).
- `src/worker.rs`: background `tess_agent::session::Conversation` runner, `/v1/models` auto-discovery,
  live streaming into shared `SessionState`, `Cancel` support and approval channel woken via
  `Cx::waker()`.
- `src/view.rs`: `g1::ui::View` rendering the compact spotlight prompt, expanding to the full chat
  window with history sidebar and inline action approval cards (secret `TextField` for sudo).
- `src/main.rs`: persistent `tess-shell` widget loop (`listen_toggles`), `--simulate`, `--real`,
  `--host`, `--port`, `--model`, `--theme`, `--light`/`--dark`.

## Invariants

- Shares `tess_agent::session::Conversation` and `tess_agent::action::Action` with `tess-agent`;
  never bypasses owner approval or Landlock/sudo boundaries.
- Closing or toggling the window hides it while keeping the background session alive; `Super+T`
  (`tess-shell toggle tess`) forwards `"toggle"` over `TESS_TOGGLE_SOCK` and wakes the view with
  `Cx::waker()`.
- The surface is `OnDemand` with `FocusGrab::UntilClick`: a mouse that only passes over a window must
  not take the keyboard away, as a password may be half typed.
- Sudo passwords go into a secret `TextField` and are cleared immediately after sending to the worker.

Each open widget view owns a `tess_shell::ThemeWatch`. Apply explicit theme and mode overrides
after refresh and leave the simulation controls independent.

## Changing it

`cargo test -p tess-chat -p tess-agent -p tess-shell`. Preview against a local Strata server at
`localhost:8080` with `cargo run -p tess-chat -- --simulate` (actions show the approval card and
simulate without modifying the host). Test real package installs and config edits inside the VM
with `Super+T`. On an installed system, `tess fork chat` builds a changed one.
