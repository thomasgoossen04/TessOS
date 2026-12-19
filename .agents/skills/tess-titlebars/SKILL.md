---
name: tess-titlebars
description: The Hyprland plugin that draws title bars on floating windows. Use when using or changing anything in plugins/titlebars, pkg/tess-titlebars or the title bar files tess-ui writes.
---

# tess-titlebars

What it does and the files it reads: `docs/titlebars/index.md`.

- `plugins/titlebars/titlebars.cpp` is the whole plugin. It only draws and handles the bar; looks
  and choices belong in `crates/ui/src/titlebar.rs`.
- Keep the two in step: the style keys, the image format, the button size (18) and 2x scale.
- `write_titlebar` uses one device and a new `ImageRenderer` for each image: see `docs/g1-wishlist.md`.
  The background stretches horizontally. Keep ornaments and controls at their logical sizes and match the preview padding (10) and gap (8).
- It runs inside the compositor, so a fault ends the session. Don't throw from callbacks, and treat
  the files it reads as untrusted.
- Keep the BSD notice in `LICENSE`; the code is adapted from `hyprbars`.
- The package's `pkgver` and the version in `PLUGIN_INIT` match.

- `build.sh` compiles it for the package and for `rebuild.sh`, the pacman hook's script, which runs
  as root: it builds from the shipped source only, never from a folder a user can write.

Build with `cargo xtask repo`. Test in the VM, never on the host: `hyprctl plugin load` the built
library, then drag, maximize, resize and close a floating window, `hyprctl reload` and
`hyprctl plugin unload`.
