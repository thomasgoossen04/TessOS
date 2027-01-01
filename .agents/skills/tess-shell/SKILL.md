---
name: tess-shell
description: The widget host - starts the widgets, restarts them and places them per monitor from shell.conf. Use when using or changing anything in crates/shell, or when writing a new widget.
---

# tess-shell

The config, the toggle command and what a widget is: [the docs](../../../docs/shell/index.md).

## Modules

- `src/lib.rs`: what widgets use: `Placement`, `placement`, `section`, `monitor`, `option`,
  `toggle_socket`, `listen_toggles`, `run` and `run_with`. The environment variables are the
  interface between the shell and a widget, whatever it is written in.
- `src/lock.rs` handles `lock`, `suspend` and `suspend-on-battery`. The shell package ships `files/hypridle.conf`,
  the fallback `files/hyprlock.conf` and the password-only PAM service in `files/tess-lock.pam`.
  `added` appends the `hyprlock.conf` of each plugin that is on.
  Keep authentication in Hyprlock, block its signal unlock and require a positive lock status
  before menu suspend. Shortcuts and Hypridle throw output away, so Hyprlock runs through
  `systemd-cat` and failures go to the journal as `tess-lock`. Locking must not depend on the
  journal, and only a broken journal starts Hyprlock a second time. A failed suspend is told with
  `notify-send` here, so its callers don't.
  See [locking](../../../docs/shell/index.md#locking-and-idle).
- `src/idle.rs`: `tess-shell idle`, which becomes Hypridle in place of a running one, and `Times`,
  which the settings app reads from and writes to a Hypridle config. It ends only the Hypridle
  with its own `XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY`: a compositor under test runs the same
  `hyprland.lua`, and must never end the session's, without which nothing locks when idle, before
  sleep or on `loginctl lock-session`. The commands in the shipped
  `files/hypridle.conf` are how `Times` recognizes its listeners; a test compares them.
- `src/battery.rs`: the charge of the computer's own batteries, for `suspend-on-battery`,
  `tess-notifications` and `tess-wallpaper`.
- `src/dim.rs`: `dim`, `undim`, `saver`, `unsaver`, `standby` and `wake` for one [OLED monitor](../../../docs/oled/index.md#when-idle),
  which Hypridle runs. `saver` without a monitor covers all of them until a Hypridle of its own, with
  `UNTIL_INPUT`, runs `unsaver`; whatever ends that Hypridle ends the screen savers. While it runs
  (`kept_on`), `dim`, `standby` and `displays-off` do nothing, so everything that darkens a monitor when idle has to
  go through `tess-shell`. `saver` holds the input of `tess-wallpaper --saver`, which ends with it, so
  ending the `tess-shell` process is enough. `idle::set_monitors` writes their listeners and `Times` leaves them alone.
- `src/fill.rs`: `tess-shell fill-width`, which widens the active column in Hyprland's scrolling
  layout to fill the remaining space on screen without pushing other fully visible columns off
  screen, and toggles back to the previous width on a second press.
- `src/theme.rs`: `ThemeWatch` wakes an open view when the owner changes the theme. Keep widgets
  that reload in place out of the theme restart rule in `supervisor::wanted`.
- `src/windows.rs` provides the bar and Spotlight with the original workspace number and the
  Lua that restores a minimized window. Match the title bar plugin and installer binding.
- `files/stacking.lua`: [which window is in front](../../../docs/shell/index.md#which-window-is-in-front),
  loaded by the installer's `hyprland.lua`. `alter_zorder` makes Hyprland focus the window under the
  mouse again, so it only runs when the window is covered, and after focus once the mouse has moved
  there (the timer). Its globals `tess_raise` and `tess_covered` are used by `src/windows.rs` and the
  title bar plugin. Test it in the VM with overlapping, maximized and new windows.
- `files/session.lua`, loaded by `stacking.lua`, so that updates reach installed systems whose
  `hyprland.lua` the installer wrote: [shortcuts, gestures and pointer defaults](../../../docs/shell/index.md#keys-touchpad-and-pointer)
  (new ones go here, not in `hyprland.lua`), the [kept blur](../../../docs/settings/index.md#blur) of windows and
  bars, whose two lines `tess_bar::Blur::High` repeats with `false`, the layer rule that keeps the screen saver above the
  lock screen, the Super key's start menu, [window sizes](../../../docs/shell/index.md#window-sizes)
  and `tess_fit`, which `tess-bar` calls when it switches to floating windows. It also makes
  [dead keys work in GTK](../../../docs/desktop/index.md#dead-keys), with `files/gtk-compose`.
- `src/config.rs`: `shell.conf` (including `persistent = true` for widgets that stay running when
  hidden, the default of `search`, and `enabled = false`, which `parse` leaves out) and the template written when there is none.
- `src/migrate.rs`: [the changes to config files that older versions
  wrote](../../../docs/shell/index.md#bringing-old-configs-up-to-date), which `serve` runs and the
  Updates page of `tess-settings` turns off. When a change here needs an existing file changed, add a
  `Migration` with a new id and a row in the docs; `apply` gives `None` for a file that is fine, and
  keeps everything it doesn't have to change, comments included.
- `src/supervisor.rs`: which widgets should run (`wanted`), and starting, stopping and restarting.
- `src/x11_scale.rs`: tells [X11 programs the scale](../../../docs/desktop/x11.md) of the first monitor:
  the X resources, the XSETTINGS manager, `hl.env` and the file launchers read (`tess_gpu::x11_scale`).
  It publishes again when Xwayland ends and restarts. `src/x11.rs` is the X protocol it needs.
- `src/x11_look.rs`: the [theme of GTK programs on X11](../../../docs/desktop/x11.md#the-theme), read from
  `gsettings` and followed over dconf's signal. `x11_scale` publishes it with the scale.
- `src/x11_drag.rs`: passes the requests of X11 programs to be dragged by
  [their own bar](../../../docs/titlebars/index.md#programs-with-their-own-bar) to the title bar plugin.
  `files/session.lua` lists the programs that have one (`OWN_BARS`).
- `src/main.rs`: the loop over monitors, file changes and `toggle` requests, which arrive on
  `$XDG_RUNTIME_DIR/tess-shell-$WAYLAND_DISPLAY.sock`. Monitors are watched on a thread of their
  own, so that a request ends the loop's wait at once.

## Invariants

- The shell draws nothing and runs no widget's code, so a widget can't take it down.
- `lib.rs` is built into each widget: a change to the environment must keep widgets built earlier
  working, as a forked one is.
- A widget's stdin is only held open; nothing is written to it.

## Writing a widget

A crate `crates/<name>`, package `tess-<name>`, that calls `tess_shell::run` with its view, name and
size (see `crates/clock`), made as the `new-app` skill says. Surfaces are opaque, so the view fills
its whole size.

## Changing it

`cargo test -p tess-shell --bin tess-shell -- --ignored` tests lock confirmation on a private
bus. Exercise locking, display power and sleep only in the VM.

`cargo test -p tess-shell -p tess-clock`. On a development host that runs Hyprland, don't start the
shell; try it in the VM. `xprop -root RESOURCE_MANAGER` shows the scale X11 programs are told. On an installed system, `tess fork shell` builds a changed one.
