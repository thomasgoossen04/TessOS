---
name: tess-clock
description: The clock widget on the wallpaper. Use when using or changing anything in crates/clock.
---

# tess-clock

Its settings: [the docs](../../../docs/clock/index.md). It is all in `src/main.rs`, a g1-ui view
shown by `tess_shell::run_with` (see the `tess-shell` skill) on a transparent surface, so the
card's rounded corners show the wallpaper.

Call `tess_shell::ThemeWatch::refresh` before applying the theme so a change wakes the clock
between ticks.

It reads the time from `date` and sleeps until the text changes: the next minute, or the next
second when a format shows seconds. Text sizes follow the surface's height (`size`). The
`card` style is `g1::uic::card`, whose material blurs the wallpaper through Hyprland's layer rule
for `tess-clock` (in setup's `desktop.lua` and the installer's `hyprland.lua`).

`cargo test -p tess-clock` renders both styles headless; `tess fork clock` builds a changed one
on an installed system.
