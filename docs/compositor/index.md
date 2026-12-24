# Tess Compositor

`tess-compositor` is an experimental Wayland compositor in Rust on
[Smithay](https://github.com/Smithay/smithay). Hyprland is the desktop TessOS installs and starts; no
package contains this one.

It runs the same config as Hyprland. `src/lua.rs` loads the system's `liblua`, and `src/prelude.lua`
gives the config its `hl` table, so themes, shortcuts, display settings and window rules need no
second copy. An unknown `hl` function is reported to the compositor and has no effect.

| Module | What it does |
|--------|--------------|
| `desk` | monitors, workspaces, windows, their order and the focus, as plain data |
| `tiling` | the dwindle and scrolling layouts |
| `anim` | bezier curves and values that glide |
| `config` | options, shortcuts, rules and monitors from the config |
| `pattern` | the regular expressions of window and layer rules |
| `value` | data between Lua and the compositor, and its JSON |

None of them knows Wayland, so tests cover their rules, with the installer's real `hyprland.lua` and
the shell's `stacking.lua` among them.

Smithay's crates are allowed in this member alone, by its section in `deps.allow`; the dependency
audit refuses them everywhere else, g1 included.
