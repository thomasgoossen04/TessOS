---
name: tess-switch
description: The window switcher (Alt+Tab) - shows the open windows by last use and goes to the chosen one. Use when using or changing anything in crates/switch.
---

# tess-switch

What it does and its keys: [the docs](../../../docs/switch/index.md).

- `src/main.rs`: the orders `next`, `back` and `done`, which go over
  `$XDG_RUNTIME_DIR/tess-switch-$WAYLAND_DISPLAY.sock` to the process of `serve`; `Shower`, which passes them
  on to a process of `show`; and that process, which gets them on its standard input.
- `src/windows.rs`: Hyprland's windows in the order they were used, and going to one through
  `tess_shell::windows`, which restores minimized ones.
- `src/previews.rs`: the pictures of the windows, from `grim -T` with the id of
  `ext_foreign_toplevel_list_v1`, which is `stableId` in Hyprland's `clients` and `toplevel` in Tess
  Compositor's. Threads scale them down; `grim -s` is ten times slower.
- `src/view.rs`: the tiles, in the `Grid` for `FEW` or for `MANY` windows. The icons are `tess_bar::icons`, which come from its cache on
  disk and load while a tap is waited for.

## Invariants

- The process that stays never opens a window: the graphics driver's memory (80 MB and more) would stay
  with it. `done` ends its interest in the one that shows, so a next press starts another at once.
- `crates/installer/files/hyprland.lua` sets the global `tess_switching` in the shortcuts, and a bind
  on letting go of each modifier sends `done` while it is set. The shortcuts are in
  `crates/settings/src/keybinds.rs` as well; a test compares them. Keep the flag in both.
- Hyprland skips that bind while Tab is still down, so `crates/shell/files/session.lua` sends `done` on
  the key event of the modifier as well. Whichever comes first clears the flag. The view's own `KeyUp`
  only comes once it has the keyboard, which is too late for a quick press.
- That release bind needs `transparent`, or Hyprland drops it after `Alt+Tab` was pressed.
- Pictures are only taken once `TAP` is over. A window that isn't drawn may never answer, so each
  `grim` has `timeout` around it.
- `done` can come before anything is shown: `TAP` waits for it before the window opens.
- Each order is a process of its own, so `send` waits for the socket of a process that just started.
- A window is activated after the switcher closed, as Hyprland gives the keyboard back to the old one
  when the switcher goes.
- `tess_shell::windows::activate_window` focuses the window and brings it to the front.
- The surface has a fixed size with room for a full page; what the card leaves is transparent. A test
  checks that a page fits. Its blur is the layer rule for `tess-switch` in `hyprland.lua` and in
  setup's `choices.rs`.

## Changing it

`cargo test -p tess-switch` runs the view headless, and `cargo run -p tess-switch -- --simulate` shows
it. Test the keys in the VM, tapped and held. On an installed system `tess fork switch` builds a
changed one; it takes over at the next login.
