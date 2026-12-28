---
name: tess-compositor
description: The experimental Wayland compositor on Smithay that runs Hyprland's Lua config. Use when using or changing anything in crates/compositor.
---

# tess-compositor

Read [the docs](../../../docs/compositor/index.md) for its modules, how a frame is made and how to
start it.

## Changing it

- Rules about windows, workspaces and focus go in `desk.rs`, without Wayland types, with a test.
- Host functions never raise Lua errors: they return `Err`, and `prelude.lua` raises it. A Lua error
  would jump over Rust destructors.
- Whatever changes what windows look like or where they are sets `state.changed`. What only has to be
  drawn again calls one of the `redraw*` functions.
- Never call the pointer or keyboard handle in a handler that Smithay calls while it holds them.
- A protocol that lets programs see or steer others is offered with `offer_trusted!`, so that
  programs in a sandbox don't get it.
- Crates only this member may use go in its section of `deps.allow`; new ones need the human's
  approval.

## Testing it

- `cargo test -p tess-compositor` links the system's `liblua`. The tests in `src/wire.rs` run a
  compositor with a screen in memory and a small Wayland program, and look at the colors of its
  pixels. They need a render node in `/dev/dri` and pass without testing anything if there is none.
- On the host it runs only headless, with a private `XDG_RUNTIME_DIR` and `HOME`, so that it can't
  reach the session. `hyprctl` works with it there. Monitors, input devices and sessions are tested in
  the VM.
