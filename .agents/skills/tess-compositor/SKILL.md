---
name: tess-compositor
description: The experimental Wayland compositor on Smithay that runs Hyprland's Lua config. Use when using or changing anything in crates/compositor.
---

# tess-compositor

Read [the docs](../../../docs/compositor/index.md) for its modules, and
`crates/compositor/next-steps.md` before continuing to build it: that file says which source files
`src/main.rs` includes and which it doesn't.

- `cargo test -p tess-compositor` tests everything `main.rs` includes. It links the system's `liblua`.
- Rules about windows, workspaces and focus go in `desk.rs`, without Wayland types, with a test.
- Host functions never raise Lua errors: they return `Err`, and `prelude.lua` raises it. A Lua error
  would jump over Rust destructors.
- Crates only this member may use go in its section of `deps.allow`; new ones need the human's
  approval.
