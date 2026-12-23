---
name: tess-snip
description: The snipping tool (Super+S) - freezes every monitor, captures an area, a window or a screen, and draws on it before copying or saving. Use when using or changing anything in crates/snip.
---

# tess-snip

What it does and its keys: [the docs](../../../docs/snip/index.md).

- `src/main.rs`: the options, the lock that keeps a second one from starting, and a layer surface per
  monitor, each a `g1::ui::run` on a thread of its own.
- `src/capture.rs`: runs `grim` for every monitor at the same time and reads its PPM; the places of
  the windows from `hyprctl`, topmost first.
- `src/view.rs`: `Overlay`, the view of one monitor, and `Shared`, through which the monitors agree on
  the mode, which one has the picked area, and closing.
- `src/marks.rs`: the drawing tools, and `compose`, which cuts the area out and draws the marks on it.
- `src/output.rs`: the worker thread that makes the PNG with `magick`, copies it with `wl-copy` or
  saves it, and sends notifications.

## Invariants

- Everything is captured before the first surface opens, or the tool would be in its own picture.
- The compositor's pixels, the view's and the picture's all differ. g1-uic zooms the interface, so a
  view is smaller than the monitor's logical size: `Shot::size` and `windows` are the compositor's,
  areas and marks are the view's, and `compose` turns them into the picture's.
- `avoid_broken_vulkan` can start the program again, so it runs before the capture and the threads.
- The screen is never held up: PNG, clipboard and files are the worker's, which ends after the
  surfaces are gone. It does its jobs in order, so the copy with drawings comes after the plain one.
- `Shared::change` wakes every monitor. Don't call it while holding `Shared::state`'s lock.
- Hyprland's place of a window leaves out its title bar. `capture.rs` adds the theme's height above
  floating windows while the `tess-titlebars` plugin is loaded, which it isn't in tiling layouts.
- The mouse leaving a surface isn't reported, so `State::pointed` is the monitor that saw it last.
- The overlay takes the keyboard on every monitor, so a way out (`Esc`) must work in every state.

## Changing it

`cargo test -p tess-snip` drags, clicks and presses keys on headless views. To look at it on any
desktop, run `cargo run -p tess-snip -- --picture some.png`. The capture itself needs Hyprland, so
test it in the VM. On an installed system `tess fork snip` builds a changed one.

Super+S is bound in `crates/installer/files/hyprland.lua` and listed in
`crates/settings/src/keybinds.rs`; keep both in sync. A program it runs goes in the `depends` of
`pkg/tess-snip/PKGBUILD`.
