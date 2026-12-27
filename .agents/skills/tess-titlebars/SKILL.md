---
name: tess-titlebars
description: The Hyprland plugin that draws title bars on floating windows. Use when using or changing anything in plugins/titlebars, pkg/tess-titlebars or the title bar files tess-ui writes.
---

# tess-titlebars

What it does and the files it reads: `docs/titlebars/index.md`.

- `plugins/titlebars/titlebars.cpp` is the whole plugin. It only draws and handles the bar; looks
  and choices belong in `crates/ui/src/titlebar.rs`.
- Keep the two in step: the style keys, the image format, the button size (18) and 2x scale.
- `dim` in the same folder lists the OLED monitors on which bars of windows without focus are dark;
  `tess_bar::oled` writes it. The plugin draws them as if black lay over them.
- `write_titlebar` reuses one `ImageRenderer` across all image sizes in a theme.
  The background stretches horizontally. Keep ornaments and controls at their logical sizes and match the preview padding (10) and gap (8).
- The buttons can be on either side in every theme (`Appearance::buttons`, the style's `buttons` key).
  Keep close, minimize and maximize in the same order as the setup preview. Minimize moves
  the window silently to `special:tess-minimized-<id>`. Keep the name aligned with
  `crates/shell/src/windows.rs` and the installer binding.
  Keep the minus visible at the same hit target when older artwork lacks a minimize image.
  Test with both minimize files absent and with just the hover image absent, reloading between cases.
- The bar is a card's header: its priority (10005) is above the border's (10000), so Hyprland's
  border and shadow go around bar and window. `render` draws the bar fill with the window's
  `rounding()` scissored to the bar so its lower corners stay square, then fills the window's top
  corner cutouts with the textures of the window's own surfaces under a stencil so the content meets
  the bar squarely (Hyprland 0.57 rounds a window's four corners alike). It draws every subsurface
  too, placed as Hyprland's `getTexBox` does: Firefox's main surface is empty, its content is above. A blurred window can't be
  filled from below: Hyprland lays its blur over what is there, which shows as an arc on the soft
  edge of the rounding. For those (`cornersGoOver`) `CTopCorners`, a decoration above the window,
  draws the corners of every surface again as unrounded surface pass elements (`CCornerPass`),
  which Hyprland blurs with what was behind the window before it was drawn. A translucent `fill` with `blur=true` uses the kept blur of the
  wallpaper when the window does (`blurIsCached`, Settings' *Fast* blur) and live blur otherwise. This follows hyprbars for the same Hyprland.
- A press on a maximized window's bar calls `tess_raise` of `crates/shell/files/stacking.lua`,
  because the plugin takes the press before Hyprland's mouse shortcuts, which call it elsewhere.
- Windows with the tag `tess-own-bar` get [no bar](../../../docs/titlebars/index.md#programs-with-their-own-bar):
  `m_ownBar` reserves no room and `decorated` is false, so the corners stay round. The list of
  programs is `OWN_BARS` in `crates/shell/files/session.lua`. Add one only when its window has
  buttons of its own that can't be hidden, with the class from `hyprctl clients`. `dragX11` is
  called by `crates/shell/src/x11_drag.rs`; keep its name and arguments the same there.
- The frame around windows (`tess_ui::WindowFrame`: rounding, border, shadows off) is Hyprland
  config in setup's `desktop.lua`, not plugin code.
- Check the top corners with Firefox and a terminal, in Glass and in an opaque theme.
- Check a change against the Hyprland the package builds for: the PKGBUILD's
  `_hyprland_headers` fetches its headers without installing anything, then
  `plugins/titlebars/build.sh <include> <out.so>` compiles.
- It runs inside the compositor, so a fault ends the session. Don't throw from callbacks, and treat
  the files it reads as untrusted.
- Keep the BSD notice in `LICENSE`; the code is adapted from `hyprbars`.
- The package's `pkgver` and the version in `PLUGIN_INIT` match.

- `build.sh` compiles it for the package and for `rebuild.sh`, the pacman hook's script, which runs
  as root: it builds from the shipped source only, never from a folder a user can write.

Build with `cargo xtask repo`. Test in the VM, never on the host: `hyprctl plugin load` the built
library, then drag, minimize, restore, maximize, resize and close a floating window, and Steam and Discord by
their own bars, `hyprctl reload` and
`hyprctl plugin unload`.
