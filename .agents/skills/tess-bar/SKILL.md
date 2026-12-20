---
name: tess-bar
description: Configurable bar and taskbar widget with modular built-in and custom script modules. Use when using or changing anything in crates/bar.
---

# tess-bar

The config format, built-in modules, custom script widgets and presets:
[the docs](../../../docs/bar/index.md).

## Modules

- `src/lib.rs`: shared configuration schema (`Config`, `BarConfig`, `ModuleConfig`, `Edge`,
  `BarMode`, `Radius`, `Exclusive`, `Preset`, `SetupPanels`), INI parser/formatter and `shell.conf`
  section updater used by both `tess-bar` and `tess-setup`.
- `src/hypr.rs`: Hyprland IPC client (`.socket.sock` and `.socket2.sock`) for workspaces, open
  windows and live layout mode cycling (`Floating`, `Tiled`, `Scrolling`).
- `src/icons.rs`: `.desktop` app icon lookup, `/usr/share/icons` rasterization cache and Lucide
  icon fallbacks.
- `src/tray.rs`: `org.kde.StatusNotifierWatcher` / `StatusNotifierItem` support over `g1::dbus`.
- `src/system.rs`: background readers and actions for clock, audio (`wpctl` / `pactl`), network
  (`/sys/class/net` + `iwctl`), battery (`/sys/class/power_supply`), local AI model
  (`tess-strata@<user>.service`) and custom `exec` script modules (plain text or JSON).
- `src/ipc.rs`: local IPC listener and `tess-bar refresh [module]` broadcaster on
  `$XDG_RUNTIME_DIR/tess-bar-*.sock`.
- `src/power.rs`: centered, themed power menu overlay (`tess-bar power-menu` / `--simulate power`)
  with `1`–`5` keyboard shortcuts for Lock, Log out, Suspend, Restart and Shut down.
- `src/view.rs`: `g1::ui::View` rendering horizontal or vertical bars and floating docks with live
  reload of `bar.conf` and `theme.conf` and `Cx::waker()` waking from worker threads.
- `src/main.rs`: widget entry point (`tess_shell::run_with`), `refresh` subcommand and `--simulate`.

## Invariants

- Never block the UI thread on subprocesses, D-Bus or Hyprland IPC; keep probes and actions on
  background threads and wake the view with `Cx::waker()`.
- Keep `bar.conf` and `shell.conf` updates non-destructive: `update_shell_conf` only manages
  `[bar]` and `[taskbar]` and leaves other widgets alone.
- Multiple instances (`[bar]`, `[taskbar]`, multi-monitor) share `org.kde.StatusNotifierWatcher`
  gracefully: the first owns the bus name and others follow its signals.

## Changing it

`cargo test -p tess-bar` and `cargo run -p tess-bar -- --simulate` (or `--simulate taskbar`).
Test real Hyprland IPC, tray, audio and layout toggling inside the VM. On an installed system,
`tess fork bar` builds a changed one.
