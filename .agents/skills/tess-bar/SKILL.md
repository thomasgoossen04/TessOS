---
name: tess-bar
description: Configurable bar and taskbar widget with modular built-in and custom script modules. Use when using or changing anything in crates/bar.
---

# tess-bar

The config format, built-in modules, custom script widgets and presets:
[the docs](../../../docs/bar/index.md).

## Commands

`tess-bar theme [<name>] [light|dark]`, `tess-bar colors [<palette>|own] [<accent>]` and `tess-bar layout <floating|tiling|scrolling>` do what
quick settings and the layout button do; `tess-agent` and scripts use them.

## Modules

- `src/lib.rs`: shared configuration schema (`Config`, `BarConfig`, `ModuleConfig`, `Edge`,
  `BarMode`, `ModuleStyle`, `Radius`, `Exclusive`, `Preset`, `SetupPanels`, `StartMenuConfig`),
  the INI parser and formatter, `set_module_key` and `set_key` (edit one key of `bar.conf` or `shell.conf` and keep comments), `add_module` and `remove_module` (for the hooks of plugins),
  `SetupPanels::read` and `update_bar_conf` (the bar mode in the owner's files, changed without
  losing what they customized), the `shell.conf` section updater, and `Layout` with the `desktop.lua` helpers. The library also
  holds the controls the bar's popups and the settings app share: `wifi` (iwd over D-Bus, with a
  passphrase agent on a second connection while the join waits), `bluetooth` (BlueZ over D-Bus, no
  pairing agent, so `pair` turns the adapter's `Pairable` on meanwhile, or the pairing isn't kept), `wired` (`/sys/class/net` and `ip`), `profiles`
  (power-profiles-daemon), `battery` (`/sys/class/power_supply`, with the time left), `audio` (`wpctl`), `backlight` (`brightnessctl`), `quiet` (do not
  disturb, held by `tess-notifications`), `theme` (gives the desktop a look) and `props` (reading `GetManagedObjects` and
  properties). Their calls block; callers run them off the UI thread. Each has a `sample` for
  simulation
  (`float_rule_lua`, `titlebars_lua`, `desktop_layout`, `set_desktop_layout`, `set_window_frame`,
  and the blocks of `tess-settings`: `Block`, `keep_settings_blocks`). `tess-setup`
  and `tess-settings` use them too.
- `src/oled.rs`: `save`, which writes `oled.conf` and what follows from it for Hyprland, the title
  bars and Hypridle, and says what a running session has to read again. Settings and setup use it;
  nothing else should call `Oled::save`.
- `src/blur.rs`: `Blur`, the choice of [how windows and bars are blurred](../../../docs/settings/index.md#blur).
- `src/gaps.rs`: `float_gaps_lua`, the room around a maximized floating window. A running bar evaluates it
  at its start, after a change in `~/.config/tessos` and on Hyprland's `configreloaded`, which drops it;
  Settings does after changing the bars.
- `src/preview.rs`: the picture of a bar mode on its tile in setup and settings.
- `src/hypr.rs`: Hyprland IPC client. `listed` decides which clients are windows of the bar: it leaves
  out untitled X11 menus and sorts by age, so that dots and icons keep their place. Requests go to `.socket.sock`; with the Lua config,
  commands are Lua (`dispatch hl.dsp...`, `eval ...`), never the old `dispatch workspace 2` or
  `keyword` forms, which that Hyprland rejects. `.socket2.sock` streams the events. Switching the
  layout runs Lua for the live session, (un)loads the title bar plugin, calls `tess_ui::follow_titlebars` and rewrites
  `desktop.lua`.
- `src/icons.rs`, in the library as `tess-switch` uses it too: `IconCache`, which reads `.desktop` entries (name, icon, `Exec`, categories),
  rasterizes icons with ImageMagick on a worker thread (caching raw RGBA in
  `$XDG_CACHE_HOME/tessos/icons/` and batching wakes); `UiIcon` fallbacks, which Ghostty always has; pinned-name resolution
  (`resolve_pin`, where `settings` prefers `tess-settings`); tray pixmap conversion.
  Apps start through `system::spawn_app`, which looks the command's entry up and calls
  [`tess_gpu::prepare`](../tess-gpu/SKILL.md); `system::spawn_shell` is for everything else.
- `src/tray.rs`: `org.kde.StatusNotifierWatcher` / `StatusNotifierItem` over `g1::dbus`: items'
  icons, status and `dbusmenu` path, kept current from `New*` signals; activation.
- `src/system.rs`: readers and actions for clock, audio (`wpctl` / `pactl`), network
  (`/sys/class/net` + `iwctl`), battery (`/sys/class/power_supply`), the AI
  (`tess_strata::status`, or the server in `ai.conf` when it is another one) and custom `exec` script modules (plain text or JSON).
- `src/ipc.rs`: local IPC listener and `tess-bar refresh [module]` broadcaster on
  `$XDG_RUNTIME_DIR/tess-bar-*.sock`.
- `src/popup.rs`: the popups (`tess-bar popup <kind>`): start menu, calendar, sound, network
  (`tess_bar::wifi`), quick settings (`src/popup/quick.rs`, which embeds the sound and network
  panels), the popup of the battery and the power button (`src/popup/power.rs`), the AI popup (`src/popup/ai.rs`), what plays (`src/popup/media.rs`, with `src/popup/spotify.rs` for owners who connected Spotify; both over the library of [`tess-music`](../tess-music/SKILL.md)), tray menus (`com.canonical.dbusmenu`) and the dock's app menu. `start_menu` (`tess-bar
  start-menu`, the Super key) opens it without a click. `open` toggles and
  replaces them through `$XDG_RUNTIME_DIR/tess-bar-popup` (pid and kind) and each popup's close
  socket (`$XDG_RUNTIME_DIR/tess-bar-popup-<pid>.sock`), reaps spawned popup children, and passes
  the bar's geometry in `TESS_POPUP_AT`. Popups start their background probes before opening the
  surface and animate in and out on the theme's spring (`Motion`).
  `open` closes on a thread to keep the bar smooth, and a command that ends right away joins it.
- `src/desktop.rs`: `tess-bar apply-look` and `start-ai`, processes of their own for what has to
  outlive the popup that asked for it. They report failures with `notify-send`.
- `src/power.rs`: centered, themed power menu overlay (`tess-bar power-menu` / `--simulate power`)
  with `1`–`7` keyboard shortcuts for Lock, Log out, Suspend, Restart, Shut down, Screen saver and Boot
  Windows, which `actions` leaves out unless systemd-boot's `LoaderEntries` has `auto-windows`; its
  `actions` are shared with the start menu and the power popup, which run each one's `launcher`.
  An action with `asks` set [asks first](../../../docs/bar/index.md#asking-first), in the menu or alone
  (`tess-bar power <action>`): never run its `command` from anywhere else. Keys that reach it are in
  `crates/installer/files/hyprland.lua`, `crates/shell/files/session.lua` and the keybinds of
  `tess-settings`. Actions run on a thread; the menu closes on success
  and shows the command's error otherwise. `systemctl` power actions need polkit, which is why
  the package depends on it. Lock and Suspend go through `tess-shell` so Suspend waits for
  [lock confirmation](../../../docs/shell/index.md#locking-and-idle).
- `src/view.rs`: the `g1::ui::View` of a bar or dock: modules, hover and wheel handling, app
  grouping, live reload of `bar.conf` and `theme.conf`, and the poll thread, which
  reads the current config from a shared `Mutex`.
- `src/presence.rs`: how a panel shows on an [OLED monitor](../../../docs/oled/index.md):
  `Presence` (the delays, a pure state machine), `Watch` (the thread that asks Hyprland about the
  mouse and the windows, only while there is a `Question`) and `Shift` (the moves of its contents).
- `src/main.rs`: widget entry point (`tess_shell::run_with`), surface geometry, `refresh`,
  `popup` and `--simulate`. `run_widget` is a loop: a panel that hides closes its surface and the
  same `BarView` goes on behind a `Strip`.

## Invariants

- Special workspaces have no numeric ID. Use `tess_shell::windows` to recognize minimized
  clients and restore them. A single-window button toggles, while a group cycles.
- Never block the UI thread on subprocesses, D-Bus, Hyprland IPC or icon files; keep probes and
  actions on background threads and wake the view with `Cx::waker()`.
- Keep `bar.conf` and `shell.conf` updates non-destructive: `update_shell_conf` only manages
  `[bar]` and `[taskbar]`, `update_bar_conf` keeps values that differ from the generated ones, and the dock's pin menu edits only `pinned` with `set_module_key`.
- `bar.conf` sizes are surface pixels; layout units are those divided by `Cx::zoom()` (the
  theme's zoom). Divide before using a configured size in the layout, as `render` and
  `At::place` do. Headless tests click in surface pixels: multiply rects by the zoom.
- A change to the surface's size or place (`geometry` in `main.rs`) closes the bar so
  `tess-shell` starts it again with the new surface.
- `BarView` outlives its surface: threads wake it through the shared `waker`, which each frame
  sets, never through a `Waker` kept from one surface. A close without `reopen` ends the bar.
- A popup tells `Cx::set_input_region` where its panel is once measured (and an empty region while
  measuring or animating out) and has a `FocusGrab::CloseOnClick`; the scrim behind the panel only
  gets clicks on a compositor without focus grabs. Anything drawn beside the panel can't be clicked.
- `read_open` checks `/proc/<pid>/stat` so exited or zombie processes never count as open, and
  `open` reaps every popup child. Only a focus-grab dismissal (`View::on_close`) writes
  `closed <tag>` to the state file, whose time keeps the press that closed the popup from opening
  it again (`just_closed`); Escape, actions and IPC closes remove the state file.
- The popup's state file names the panel it belongs to on its second line, which keeps that panel on
  the screen.
- Bar popup and workspace buttons activate on pointer press (`Cx::just_pressed`) with immediate
  pressed feedback; app buttons in `windows` still activate on release (`clicked`).
- A popup may close at any moment, when another one opens. Give work that must not stop halfway
  to a process in `src/desktop.rs`. Close the popup immediately (`close_now`) before something asks
  for a password or locks the session, since its overlay lies above the dialog and holds the
  keyboard.
- Multiple instances (`[bar]`, `[taskbar]`, multi-monitor) share `org.kde.StatusNotifierWatcher`
  gracefully: the first owns the bus name and others follow its signals.
- The float rule in `desktop.lua` is named `tess-float` so the layout button can turn it on and
  off; the float dispatcher's actions are `enable`, `disable` and `toggle`.

## Changing it

`cargo test -p tess-bar` runs the parsers, layout helpers and headless renders of the bar, dock
and every popup. Preview with `cargo run -p tess-bar -- --simulate` (or `--simulate taskbar`,
`--simulate popup start|quick|ai|power|calendar|audio|media|network`). Test real Hyprland IPC, the tray, audio, Wi-Fi
and layout switching inside the VM. On an installed system, `tess fork bar` builds a changed one.
