# Bar and taskbar

`tess-bar` is a modular bar and taskbar widget supervised by [`tess-shell`](../shell/index.md).
One binary serves any number of panels — for example a top menu bar (`[bar]`) and a bottom floating
dock (`[taskbar]`), a single Windows-style bottom taskbar, a minimal edge-to-edge top bar, or
vertical sidebars.

## Enabling in setup

[Desktop setup](../setup/index.md) includes a **Bars** page where the owner chooses a preset
(**Top bar + bottom dock**, **Bottom taskbar**, **Top bar only**, or **Off**) or toggles the bar
and taskbar independently with their screen edges and styles. Setup writes `~/.config/tessos/bar.conf`
and updates the `[bar]` and `[taskbar]` sections in `~/.config/tessos/shell.conf`.

## Configuration

`~/.config/tessos/bar.conf` reloads live when saved. Each `[<section>]` matches a section in
`shell.conf` with `widget = bar`.

```ini
[bar]
edge = top
mode = bar
thickness = 34
exclusive = true
margin = 0 0
padding = 10 4
gap = 6
radius = theme
border = true
transparent = false
start = menu, workspaces, layout, strata
center = clock
end = tray, audio, network, battery

[taskbar]
edge = bottom
mode = dock
thickness = 46
exclusive = true
margin = 0 8
padding = 10 6
gap = 6
radius = pill
border = true
transparent = true
center = windows
```

| Key | Values | Default |
|-----|--------|---------|
| `edge` | `top`, `bottom`, `left`, `right` | `top` |
| `mode` | `bar` (stretches across the edge) or `dock` (centered floating panel) | `bar` |
| `display` | Default module style: `icon` (icon-only), `both` (icon + text), or `text` | `icon` |
| `thickness` | Height (horizontal) or width (vertical) in logical pixels (`16..=200`) | `34` |
| `length` | Fixed length in pixels, or `0` to span the edge / use the default dock length | `0` |
| `exclusive` | `true` (reserves `thickness + margin`), `false` (`0`), or explicit pixels | `true` |
| `margin` | Outer `x y` logical pixels | `0 0` |
| `padding` | Inner `x y` logical pixels | `10 4` |
| `gap` | Pixels between modules | `6` |
| `radius` | `theme`, `pill`, or integer pixels (`0` for flat square corners) | `theme` |
| `border` | `true` or `false` | `true` |
| `transparent` | `true` for transparent rounded floating bars and docks | `false` |
| `start`, `center`, `end` | Comma-separated list of module names | see above |

## Built-in modules

Add, remove or reorder any module in `start`, `center` or `end`, and tune it under
`[module.<name>]`. Any module can override `display = icon | both | text` independently of the
bar's default:

- `menu`: launcher button (`label`, `icon`, `on_click`, `on_right_click`).
- `workspaces`: Hyprland workspaces (`scope = monitor|all`, `show_empty = false|true`).
- `windows`: open windows and optional pinned app launchers (`scope = monitor|workspace|all`,
  `pinned = ghostty, firefox`, `max_chars = 22`). Resolves `.desktop` app icons from
  `/usr/share/applications` and `/usr/share/icons` (with Lucide fallbacks). Left-click focuses or
  launches; right-click closes.
- `layout`: shows and cycles Hyprland layout mode (`Float`, `Tile`, `Scroll`).
- `strata`: shows and toggles `tess-strata@<user>.service` (or custom `exec` / `on_click`).
- `power`: power button that opens the centered, themed power menu popup (`tess-bar power-menu`)
  with `1`–`5` shortcuts for Lock, Log out, Suspend, Restart and Shut down (or runs a custom
  `on_click` command).
- `clock`: formatted time and date (`format`, `interval`, `on_click`).
- `tray`: system tray items over `org.kde.StatusNotifierWatcher` (`g1::dbus`).
- `audio`: volume and mute via `wpctl` or `pactl` (`step`, `on_click`, `on_right_click`).
- `network`: Ethernet and Wi-Fi status from `/sys/class/net` and `iwctl` (`show_name`).
- `battery`: battery level and charging status from `/sys/class/power_supply` (`always_show`).
- `separator`, `spacer`: visual divider and flexible spacing.

## Start menu

Configure `[start_menu]` in `~/.config/tessos/bar.conf` to choose between a Windows-style start
menu (search bar, pinned app grid and power footer) and a macOS-style system menu:

```ini
[start_menu]
style = windows       # windows or mac
title = TessOS
pinned = terminal, browser, files, code, music, settings
show_search = true
show_power = true
```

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

## Previewing

Run `cargo run -p tess-bar -- --simulate` (or `--simulate taskbar`) on a development machine to
preview a simulated bar without Hyprland.
