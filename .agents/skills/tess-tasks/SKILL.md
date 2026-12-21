---
name: tess-tasks
description: The TessOS task manager and system monitor - processes, live performance graphs, systemd services and process details. Use when using or changing anything in crates/tasks.
---

# tess-tasks

What it offers and why: `docs/tasks/index.md`.

## Modules

- `src/main.rs`: CLI (`--simulate`, `--page`), theme loading and window startup.
- `src/sys.rs`: pure Linux `/proc`, `/sys`, `nvidia-smi`, `systemctl` and `kill` readers/parsers.
- `src/sample.rs`: telemetry snapshots, delta rate calculations, 60-sample ring buffers and
  simulated sample generator.
- `src/chart.rs`: CPU-rasterized antialiased line + translucent area charts (`g1::ui::Image`).
- `src/work.rs`: background sampling and action thread driven by `mpsc` channels and `g1::ui::Waker`.
- `src/format.rs`: human-readable byte, throughput, frequency, percent and uptime formatters.
- `src/view.rs`: `TaskManager` `g1::ui::View` (sidebar, Processes, Performance, Services, Details,
  status bar, confirmation dialog, toasts and chart image cache).

## How it's built

- All system polling, theme reloads, signal/service commands and Performance chart rasterization
  happen on the background thread in `work.rs`; `render` only drains channel events, holds an
  `Arc<Snapshot>`, caches sorted/filtered index lists and virtualizes the Processes, Details and
  Services tables inside dedicated `scroll_y` containers so rendering never blocks on I/O or scales
  with total process count.
- The outer `app_shell` uses `look.window_fill()` while inner panels use `panel_frame`,
  `surface_fill()` and `surface_blur()` inside `g1::uic::ornate` so Glass and Classic do not draw
  window controls on inner cards.
- Every icon uses `UiIcon` (`ui_icon`, `ui_icon_muted`, `sidebar_item_ui_icon`) and `tess_ui::use_theme`
  tracks theme and icon-set changes, reloading `Appearance::load()` periodically while open.

## Invariants

- Every `/proc`, `/sys`, `nvidia-smi` and `systemctl` parser in `sys.rs` takes `&str` so unit tests
  cover parsing without reading live host files.
- `--simulate` never sends real signals or runs `systemctl`.
- `Force kill` (`SIGKILL`) and terminating `root` / PID <= 2 processes require confirmation through
  `alert_dialog`.

## Changing it

Run `cargo test -p tess-tasks` for parser, sampler, chart and headless UI tests, and
`cargo run -p tess-tasks -- --simulate` (or without `--simulate` on Linux) for visual checks.
Installed by default through `PACKAGES` in `crates/installer/src/packages.rs`, bound to
`Ctrl+Shift+Esc` in `crates/installer/files/hyprland.lua`, and packaged by
`pkg/tess-tasks/PKGBUILD`.
