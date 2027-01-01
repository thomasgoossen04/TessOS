# Bar and taskbar

`tess-bar` is a modular bar and taskbar widget supervised by [`tess-shell`](../shell/index.md).
One binary serves any number of panels: a top menu bar (`[bar]`) and a bottom dock
(`[taskbar]`), a single Windows-style bottom taskbar, an edge-to-edge top bar, or vertical
sidebars. Its buttons open popups next to the bar: a start menu, quick
settings, power, a calendar, sound and network settings, tray menus and the dock's app menus.

## Choosing a mode

[Desktop setup](../setup/index.md) includes a **Bars** page where the owner chooses a preset
(**Top bar + bottom dock**, **Bottom taskbar**, **Top bar only**, or **Off**) or toggles the bar
and taskbar independently with their screen edges and styles. Setup writes `~/.config/tessos/bar.conf`
and updates the `[bar]` and `[taskbar]` sections in `~/.config/tessos/shell.conf`.

**Settings → Bar & dock** has the same choices for later. It changes only the settings a choice brings
along and [keeps the owner's own](../settings/index.md#bar--dock), where setup writes `bar.conf` anew.

The default top bar floats a few pixels from the screen's edges with rounded corners, and the
default dock is a panel as long as the apps it holds.

A maximized floating window lines up with the bars: it keeps their `margin` from the edges of the
screen that have no bar. The bar gives Hyprland that as `general.float_gaps`, unless `desktop.lua` sets
`float_gaps` itself. While a bar [hides itself](../oled/index.md) on one of the monitors, its margin doesn't count,
since Hyprland has one value for all of them.

## Configuration

`~/.config/tessos/bar.conf` reloads live when saved; a change to a bar's size or place starts that
bar again. Each `[<section>]` matches a section in `shell.conf` with `widget = bar`.

```ini
[bar]
edge = top
mode = bar
style = flat
thickness = 36
exclusive = true
margin = 8 6
padding = 10 4
gap = 6
radius = theme
border = true
transparent = true
start = menu, workspaces, layout, strata
center = clock
end = tray, audio, network, battery, settings, power

[taskbar]
edge = bottom
mode = dock
thickness = 58
exclusive = true
margin = 0 8
padding = 8 6
gap = 4
radius = theme
border = true
transparent = true
center = windows
```

| Key | Values | Default |
|-----|--------|---------|
| `edge` | `top`, `bottom`, `left`, `right` | `top` |
| `mode` | `bar` (stretches across the edge) or `dock` (a centered panel as long as its contents) | `bar` |
| `style` | `flat` (modules light up under the mouse) or `chips` (each module is a bordered chip) | `flat` |
| `display` | Default module style: `icon` (icon-only), `both` (icon + text), or `text` | `icon` |
| `thickness` | Height (horizontal) or width (vertical) in logical pixels (`16..=200`) | `36` |
| `length` | Fixed length in pixels, or `0` to span the edge (bar) or allow 640 pixels (dock) | `0` |
| `exclusive` | `true` (reserves `thickness + margin`), `false` (`0`), or explicit pixels | `true` |
| `margin` | Outer `x y` logical pixels | `0 0` |
| `padding` | Inner `x y` logical pixels | `10 4` |
| `gap` | Pixels between modules | `6` |
| `radius` | `theme`, `pill`, or integer pixels (`0` for flat square corners) | `theme` |
| `border` | `true` or `false` | `true` |
| `transparent` | `true` lets the wallpaper show around rounded corners; docks always are | `false` |
| `start`, `center`, `end` | Comma-separated list of module names; `center` sits in the middle | see above |

## On an OLED monitor

A panel can dim, hide or hide behind windows, with its own mode on each monitor. See
[OLED protection](../oled/index.md#the-bar-and-dock).

## Built-in modules

Add, remove or reorder any module in `start`, `center` or `end`, and tune it under
`[module.<name>]`. Any module can override `display = icon | both | text`, and any module takes
`on_scroll_up` and `on_scroll_down` commands for the mouse wheel.

- `menu`: opens the start menu; right-click opens Spotlight (`label`, `icon`, `on_click`,
  `on_right_click` replace these).
- `workspaces`: Hyprland workspaces; click one to show it, scroll to step through them
  (`scope = monitor|all`, `show_empty = false|true`, `style = numbers|dots`).
- `windows`: open windows and pinned apps (`scope = monitor|workspace|all`,
  `pinned = ghostty, firefox`, `max_chars = 24`, `group = true|false`). Windows of one
  app share its icon, with a dot under it for each, up to three; `group = false` gives every window
  a button of its own. Menus that X11 programs such as Steam show as windows are left out. Click an
  app to focus it or start it. Click a focused single window to minimize it and click again
  to restore it; one that others cover [comes to the front](../shell/index.md#which-window-is-in-front)
  first. A longer, dim mark indicates a minimized window. Repeated clicks on a group
  cycle through its windows, restoring minimized ones as they come up. Right-click
  opens the app menu: open a new window, pin or unpin it, close its windows. A pinned name may be
  a `.desktop` id or window class. App icons and launch commands come from `.desktop` entries and
  the icon themes. Ghostty shows the terminal icon of the owner's icon set instead of its own.
- `layout`: shows and cycles the window layout (floating, tiling, scrolling) in the running
  session, and keeps the choice in `desktop.lua` for the next login. The floating layout floats
  every window through the `tess-float` window rule, loads the
  [title bar plugin](../titlebars/index.md) when the theme has title bars, and hides the window
  buttons of programs with their own header bar while it is loaded.
- `strata`: the AI button. Shows what [the model](../strata/index.md) is doing, or the status of a
  custom `exec`. While the AI runs, a click opens or hides [Tess](../chat/index.md), as `Super+T`
  does; otherwise it opens [a popup that starts it](#starting-the-ai) (`on_click` replaces both).
- `clock`: formatted time and date (`format`, a `date(1)` format, default `%a %-d %b  %H:%M`; a vertical
  bar shows only the time, without AM or PM);
  click for the calendar (`on_click` replaces it).
- `tray`: system tray items over `org.kde.StatusNotifierWatcher`, with their own icons. Click
  activates an item; right-click opens its menu (`com.canonical.dbusmenu`).
- `audio`: volume and mute via `wpctl` or `pactl`. Click for the sound popup (volume slider, mute,
  output device), right-click mutes, scroll changes the volume by `step` percent.
- `media`: [what plays](../music/index.md) in any music app or browser, with its cover. The controls
  show under the mouse. Click for the popup with its place, volume and the other players (`on_click`
  replaces it), right-click shows the player's window (`on_right_click` replaces it), scroll changes
  the volume of that player by `step` percent. `max_chars` limits the title. The module is gone while
  no player is open. The music plugin adds it.
- `network`: Ethernet and Wi-Fi status from `/sys/class/net` and `iwctl` (`show_name`). Click for
  the network popup, which lists Wi-Fi networks and joins one, asking for its passphrase when it
  is new. It uses the library's `wifi` module, as Settings → Network does.
- `battery`: battery level and charging status from `/sys/class/power_supply` (`always_show`);
  shows its percentage unless `display = icon`. Click for [the power popup](#power) (`on_click`
  replaces it).
- `settings`: a cog that opens [quick settings](#quick-settings); right-click opens the
  [settings app](../settings/index.md) (`on_click` and `on_right_click` replace these).
- `power`: power button that opens [the power popup](#power) (`on_click` replaces it).
- `separator`, `spacer`: visual divider and flexible spacing.

`tess-bar module add <name> before <other>` puts a module in `bar.conf` unless a panel has it, and
`tess-bar module remove <name>` takes it off every panel. Plugins use them in their hooks.

## Start menu

The `menu` module opens the start menu, and so does a tap of the **Super** key
(`tess-bar start-menu`), next to the panel that has the module, on the focused monitor. `[start_menu]` in `bar.conf` chooses its style:
`windows` has a search field, a grid of pinned apps, every app in a list and a footer with the
owner's name, Lock, Log out, Settings and the power menu; `mac` is a compact list of the pinned
apps, Spotlight and the power actions.

```ini
[start_menu]
style = windows       # windows or mac
title = TessOS
pinned = terminal, browser, files, code, music, settings
show_search = true
show_power = true
```

A pinned entry is a `.desktop` id (`firefox`, `org.gnome.Nautilus`) or one of the kinds
`terminal`, `browser`, `files`, `code`, `music`, `video`, `mail` and `settings`, which stand for
the first installed app of that kind; `settings` is `tess-settings` when it is installed. Typing
filters the apps, arrows choose one and Enter starts it; Enter with no match opens Spotlight.

## Quick settings

The cog's popup holds the settings that change often. It reads and changes them through the same
library code as the settings app.

| Control | What it does |
|---------|--------------|
| Wi-Fi | Turns it on or off; the arrow lists the networks to join. On a computer without Wi-Fi the tile shows the wired connection |
| Bluetooth | Turns it on or off; the arrow lists the paired devices to connect or disconnect. Pairing is in the settings app |
| Do not disturb | Sends [notifications](../notifications/index.md) straight to history |
| Dark mode | Switches the theme between light and dark |
| Volume | Mute and volume; the arrow chooses the output |
| Brightness | The built-in screen's backlight, through `brightnessctl`. Shown only where there is one, so not for monitors on a cable |
| Power profile | The profiles of power-profiles-daemon |
| Theme | Any of the 18 themes, applied [as Settings does](../settings/index.md#appearance) |
| Colors | The theme's own colors or one of 25 palettes, and the accent |

A theme takes a moment to reach the whole desktop, so `tess-bar apply-look` applies it apart from
the popup, which may close meanwhile.

The same from a terminal or a script:

```sh
tess-bar theme              # the current theme and the names of all
tess-bar theme press dark   # a theme, light or dark, or both
tess-bar colors             # the current palette and accent, and the names of all
tess-bar colors nord orange # a palette (own: the theme's colors), an accent, or both
tess-bar layout floating    # floating, tiling or scrolling
```

## Power

The battery and the power button open the same popup:

- **The battery**: its level, the watts that go in or out, and about how long it lasts or takes to
  fill. The estimate uses the mean rate since the popup opened, as the momentary one jumps with
  everything the computer does. Several batteries count as one, and those of mice and headsets don't
  count. A computer without a battery has no such part.
- **The power profile**: the profiles of power-profiles-daemon, while it is installed.
- **Lock, Log out, Suspend, Restart, Shut down and Screen saver**, which shows the
  [screen saver](../oled/index.md#screen-saver) on every monitor until there is input.
- **Boot Windows**, on a computer whose boot menu has it. It restarts into Windows once, without a stop
  at the menu, and the restart after that leads back to TessOS. systemd-boot tells which systems its
  menu has, and offers the Windows whose boot loader is on the same EFI partition. GRUB doesn't tell,
  so there Windows is only in its menu.

**Super+P** (`tess-bar power-menu`) opens the actions as a centered menu for the keyboard, with the
shortcuts `1`–`7`. Lock is selected when it opens, so that Enter alone loses nothing. It closes once an action went through and otherwise shows why it failed. Lock and
Suspend use [the shell's session lock](../shell/index.md#locking-and-idle), and Suspend requires
confirmation that the session is locked; when it fails, [the shell says why](../shell/index.md#locking-and-idle)
in a notification. A Log out, Restart or Shut down that fails shows the reason under the question.
Suspend, Restart and Shut down ask logind, which lets the
active session do them through polkit (a dependency of the package).

### Asking first

Log out, Restart, Shut down and Boot Windows end the apps that are open, so each asks before it
does, wherever it is chosen: the power menu, the popups and `SUPER+Shift+E`. The question starts on
Cancel; the arrows or Tab move to the other button, and Escape leaves. Lock and Suspend don't ask.
The popups and the shortcut run `tess-bar power <action>` (`logout`, `restart`, `shutdown`,
`windows`), which shows the question alone. An older `hyprland.lua` that logs out at once on
`SUPER+Shift+E` is bound anew by [the session's settings](../shell/index.md); other shortcuts of the
owner's stay as they are.

## Starting the AI

While the AI isn't running, its button opens a popup that says what the model is doing: stopped,
downloading with its progress, loading, paused for a game, or why it failed. **Start now** starts the
service until the computer turns off; **Start with the computer** starts it and enables it for each
start. Both ask for an administrator's password through polkit, and a notification says why when
the service can't be started. Without a model on this computer the popup leads to Settings → AI.

The button counts the AI as running when Tess uses a server elsewhere.

## Popups

Each popup is its own process, `tess-bar popup <kind>`, on a transparent overlay over the whole
monitor (layer namespace `tess-popup`), of which only the panel takes the mouse. Popups slide and
fade in from their bar edge and animate back out when dismissed, following the theme's motion
setting. The popup has the keyboard until you click something else, which closes it, as does Escape.
Clicking the button that opened a popup closes it, and opening another one replaces it.

## Custom script modules

Define any `[module.<name>]` and list `<name>` in `start`, `center` or `end`:

```ini
[module.win11-vm]
label = Win11
icon = monitor
exec = ~/.config/umbriel/win11-vm.sh status
interval = 3
on_click = ~/.config/umbriel/win11-vm.sh toggle
```

`exec` runs via `sh -c` and may output either plain text (`running`, `starting`, `stopping`,
`busy:<detail>`, `error:<detail>`, `off`, or any display string) or JSON
`{"text": "...", "icon": "...", "tone": "accent|success|warning|danger|muted", "hidden": false}`.
External scripts can push an immediate update without waiting for `interval`:

```sh
tess-bar refresh win11-vm
```

## Hyprland

The bar talks to Hyprland over its sockets. With the Lua config, commands are Lua:
`dispatch hl.dsp.focus({ workspace = 2 })` and `eval <lua>` on `.socket.sock`, while the event
stream on `.socket2.sock` keeps the workspaces and windows current.

## Previewing

On a development machine, `cargo run -p tess-bar -- --simulate` (or `--simulate taskbar`)
previews a simulated bar without Hyprland, and `--simulate popup start` (or `quick`, `ai`,
`power`, `calendar`, `audio`, `media`, `network`) previews a popup.
