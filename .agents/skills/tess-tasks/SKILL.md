---
name: tess-tasks
description: The TessOS task manager and system monitor - processes, live performance graphs, hardware sensors, systemd services and process details. Use when using or changing anything in crates/tasks.
---

# tess-tasks

What it offers and why: `docs/tasks/index.md`.

## Modules

- `src/main.rs`: CLI (`--simulate`, `--page`, `--theme`, `--light`, `--dark`), theme loading and window startup.
- `src/sys.rs`: pure Linux `/proc`, `/sys`, `nvidia-smi`, `systemctl` and `kill` readers/parsers.
- `src/sensors.rs`: hardware sensor discovery, classification and priority ordering from `/sys/class/hwmon`, `/sys/class/powercap` (RAPL), `/sys/class/power_supply`, `/sys/class/thermal` and `nvidia-smi`.
- `src/sample.rs`: telemetry snapshots, delta rate calculations, session sensor min/max tracking, `HISTORY_LEN` ring buffers and simulated sample generator.
- `src/work.rs`: background sampling and action thread driven by `mpsc` channels and `g1::ui::Waker`.
- `src/format.rs`: human-readable byte, throughput, frequency, percent, temperature (°C/°F), power, fan, voltage, current and uptime formatters.
- `src/view.rs`: `TaskManager` `g1::ui::View` (sidebar, Processes, Performance, Sensors, Services, Details, status bar, confirmation dialog and toasts). `history_chart`, `percent_chart` and `thumb_chart` set up the `g1::uic::chart`s of the Performance page.

## How it's built

- All system polling, theme reloads and signal/service commands happen on the background thread in `work.rs`; `render` only drains channel events, holds an
  `Arc<Snapshot>`, caches sorted/filtered index lists and virtualizes the Processes, Details and
  Services tables inside dedicated `scroll_y` containers so rendering never blocks on I/O or scales
  with total process count.
- `process_row`, `details_row` and the Services rows carry the id that takes clicks. `divided` puts the
  line above a row and has no id, so check `clicked()` on the row before wrapping it: on an element
  without an id it is always false. The buttons that signal a process only show once a row is selected.
- The outer `app_shell` uses `look.window_fill()` while inner panels use `panel_frame`,
  `surface_fill()` and `surface_blur()` inside `g1::uic::ornate` so Glass and Classic do not draw
  window controls on inner cards.
- Every icon uses `UiIcon` (`ui_icon`, `ui_icon_muted`, `sidebar_item_ui_icon`) and `tess_ui::use_theme`
  tracks theme and icon-set changes, reloading `Appearance::load()` periodically while open, unless a
  theme option or `--simulate` fixes the look (`follow_theme`).
- The Performance charts are `g1::uic::chart`s built from the snapshot's histories. Each has its own
  id (`chart-cpu`, `chart-disk-<name>`, `chart-core-<n>`), which keeps its hidden series and cursor.
  `slide` is how much of the latest sample has slid in, and the charts show `window(slide, 60)` of a
  history of 62, so when a sample arrives and the oldest is dropped the picture continues where it
  was. `slide_frame` spaces the frames by the time the chart takes to move half a pixel, from the width
  of `widest_chart`, which has to name a chart that is on the page. `axis_top` glides the value axis of disks and networks to a round top. The time marks and
  tooltip ages are computed from the update speed, so after a speed change they are approximate
  until the history has refilled.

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

Interface text is wrapped for translation, by the rules in the `new-app` skill. Sensor names that
the hardware reports, process and unit names stay as they are.
