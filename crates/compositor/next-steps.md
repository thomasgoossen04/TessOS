# Next steps for tess-compositor

A handover for whoever continues. The goal and the three follow-up items are in `PLAN.md`.

## State

`src/main.rs` is an empty program that includes the tested modules: `value`, `pattern`, `tiling`,
`desk`, `anim`, `config`, `lua` (with `prelude.lua`).

These files are written and **have never been compiled**. Expect errors. No `mod` line includes them:

| File | Contents |
|------|----------|
| `focus.rs` | what has the keyboard |
| `state.rs` | the `State` struct, `new`, and `settle`, which ends each round of the event loop |
| `protocols.rs` | small protocol handlers and the globals |
| `shell.rs` | toplevels, popups, panels, opening and closing, closing pictures ("ghosts") |
| `blur.rs` | dual Kawase blur in raw OpenGL ES 3 |
| `paint.rs` | `Part`, the one render element, and `settle_frost`, which decides when to blur again |
| `shaders/` | the GLSL of the two above |

To wire them up, add `tracing` (0.1.45, without default features; `deps.allow` has it)
to the workspace's dependencies and to `Cargo.toml`, and `g1` if title bar text is drawn with it.

## Known faults in the uncompiled files

- `paint.rs`: a surface is drawn with the alpha it was made with, so a fading ghost would not fade.
  Draw its texture with `self.alpha` instead of calling `surface.draw`.
- `state.rs` lacks an import for `Opening`'s use and others the compiler will name; `shell.rs` uses
  `serial()` and `popups()` helpers meant for `input` and `render`.
- `blur.rs`: the first step down is a plain 2x blit, which Hyprland's blur doesn't have. Compare the
  look.

## Still to write

- `render.rs`: `Gfx` (renderer, `shm_formats()`), `Look` (stable ids per window), `Screen` (`output`,
  `shows_lock`, dirty and waiting flags), building the parts of a frame, `draw_due`, `redraw*`,
  `window_parts`, `layer_parts`, `slide_workspaces`, frame callbacks and presentation feedback.
- `backend.rs`: `Backend`, with DRM (libseat, udev, libinput, hotplug, VT switching) and a headless
  one on a GBM render node with a timer as vblank, to test without a screen.
- `input.rs`: `Drag`, shortcuts, `start_drag`, `stop_drag`, `sync_pointer`, title bar clicks, and
  `hl.dispatch`. `impl Host for State` belongs beside it.
- `ipc.rs`: `Ipc`, `address`, and Hyprland's two sockets in `$XDG_RUNTIME_DIR/hypr/<signature>/`.
- `titlebar.rs` (`Titlebars`, `Bar`; reads `~/.config/tessos/titlebar/` as `plugins/titlebars` does,
  and leaves out windows that a rule gives the tag `tess-own-bar`),
  `cursor.rs` (Xcursor themes), `x11.rs` (`XwmHandler`, `stack_x11`), and screencopy.
- A `tracing` subscriber that writes warnings to stderr, the package, and the session file.

`state.rs` and `shell.rs` call these by the names above.

## Decisions

- Smithay 0.7.1 with XWayland is approved by the owner, on the condition that nothing of it goes into
  g1. `deps.allow` confines it to this crate.
- One `GlesRenderer` on the primary GPU draws every monitor.
- `org_kde_kwin_blur` is not offered: Hyprland lacks it too, and the config blurs translucent windows.
- Windows and their title bar share one rounded clip, so the content needs no corner repair.

## A question for the owner: shaders

`full.vert`, `down.frag` and `up.frag` could be written with g1's `shader!`: the GLSL in
`ShaderModule.entries` becomes ES 3.00 by replacing its version line, as g1-gpu does for the web.
`rounded.frag`, `frost.frag` and `shape.frag` can't: Smithay compiles them with its own vertex
shader, names and variants, and one variant needs `samplerExternalOES`. The proposal is to move the
first three and keep the others. The owner has not answered it.

## Testing

Run it on the host only headless, in a private `XDG_RUNTIME_DIR`. DRM, input and sessions are tested
in the VM, on a disk of its own; `work/vm/` is the owner's.
