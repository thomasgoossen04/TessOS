# The shared interface code

`tess-ui` (`crates/ui`) is what the interfaces of the TessOS apps share. It is a library, built into
each app, so it has no package.

- **The chosen theme.** The installer writes `/etc/tessos/theme.conf` (`theme=`, `mode=`, `seed=`);
  `Appearance::load` prefers the [owner’s theme](../setup/index.md) in `~/.config/tessos/theme.conf`
  and falls back to the installation theme. A seed is a named color or `#rrggbb`.
  `Appearance::theme` gives the g1-uic theme.
- **Password input.** `Secret` shows dots. It keeps the password in a text input drawn in no colour
  and draws dots, cursor and selection over it, because g1 has no password input.
- **OpenGL where Vulkan can't start.** `avoid_broken_vulkan` starts the program again with the Vulkan
  drivers hidden when none of them works, as in a virtual machine, so that g1 falls back to OpenGL.
  An app calls it before it opens a window.
