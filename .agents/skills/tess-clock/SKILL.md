---
name: tess-clock
description: The clock widget on the wallpaper. Use when using or changing anything in crates/clock.
---

# tess-clock

Its settings: [the docs](../../../docs/clock/index.md). It is all in `src/main.rs`, a g1-ui view
shown by `tess_shell::run` (see the `tess-shell` skill).

It reads the time from `date` once a minute and sleeps until the next. The surface is opaque and
`SIZE` large. `cargo test -p tess-clock`; `tess fork clock` builds a changed one on an installed
system.
