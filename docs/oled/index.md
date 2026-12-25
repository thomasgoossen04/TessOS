# OLED protection

Bright things that never move wear an OLED display unevenly, until their outline stays visible.
TessOS can protect each monitor on its own, and a monitor without protection stays as it is. The
owner chooses it in [Settings → Displays](../settings/index.md#oled-protection), and can pick a preset per
monitor under **Bars** in [desktop setup](../setup/index.md).

## Presets

| | Balanced | Protective | Maximum |
|---|---|---|---|
| Bar | Dims to 60% | Dims to 40% | Auto-hides |
| Dock | Hides behind windows | Auto-hides | Auto-hides |
| Black panels | No | Yes | Yes |
| Wallpaper | The owner's | Rotating pictures | Black |
| Darkens when idle | After 5 minutes | After 2 minutes | After 1 minute |
| Turns off when idle | After 10 minutes | After 5 minutes | After 3 minutes |

All three soften text, darken inactive windows and shift the contents of the panels. A preset only
fills in the settings below, and each can be changed after it; Settings then lights no preset. None of
them turns on the [screen saver](#screen-saver).

## The file

`~/.config/tessos/oled.conf` has a section for each protected monitor, named after its connector
(`hyprctl monitors` lists them). It is read again whenever it is saved.

```ini
[DP-1]
bar = dim
dock = auto-hide
reveal-delay = 150
hide-delay = 800
dim-level = 40
shift = true
dark-panels = true
soft-text = true
dim-windows = true
wallpaper = rotate
idle-dim = 120
saver = 180
standby = 300
```

| Key | Values | Default |
|-----|--------|---------|
| `bar`, `dock` | `always`, `dim`, `auto-hide` or `overlap` | `always` |
| `reveal-delay` | Milliseconds the mouse is at the edge before a hidden panel shows, up to 10000 | `150` |
| `hide-delay` | Milliseconds the mouse is away before a panel hides or dims, up to 10000 | `800` |
| `dim-level` | The brightness of a dimmed panel, 10 to 90 percent | `40` |
| `shift` | Move the contents of the panels by a few pixels every three minutes | `false` |
| `dark-panels` | Black panels in the theme's dark colors, in a light theme too | `false` |
| `soft-text` | Darker highlights in the panels, and darker text where it is light | `false` |
| `dim-windows` | Dark borders and title bars for windows without focus | `false` |
| `wallpaper` | `keep`, `rotate` or `black` | `keep` |
| `idle-dim` | Seconds without input before the monitor darkens; `0` is never | `0` |
| `saver` | Seconds without input before the monitor shows the [screen saver](#screen-saver); `0` is never | `0` |
| `standby` | Seconds without input before the monitor turns off; `0` leaves it to the [Power page](../settings/index.md#power) | `0` |

`dock` is the `[taskbar]` of [`bar.conf`](../bar/index.md) and `bar` every other panel. A panel
that belongs to no monitor in particular (`monitor = any` in `shell.conf`) has no protection.

## The bar and dock

- **`dim`** darkens a panel until the mouse is over it. It lays black over the panel, because fading
  a see-through one would let a bright wallpaper shine through.
- **`auto-hide`** hides a panel until the mouse is at its edge.
- **`overlap`** hides a panel while a window is where it goes. Without such a window it stays.
- A panel that can hide reserves no room, so windows use its place, and it comes out over them. A
  full-screen window stays above it.
- A panel stays while one of its menus is open.
- **Shifting** moves what the panel holds by at most three pixels, within its padding. The panel
  itself and the windows stay where they are. It waits while the mouse is on the panel.

A layer surface keeps the size it was opened with, and an invisible one would still take the clicks
meant for the window under it. So a hidden panel closes its surface, and a strip of one pixel
(namespace `tess-edge`) waits at the edge for the mouse. The process and its state stay.

Hyprland tells where the mouse and the windows are. The bar asks five times a second, and only while
the answer matters: after the mouse came onto a panel that can dim, hide or shift, and all the time
for `overlap`, since moving a window sends no event.

## Wallpaper

`rotate` shows another of the shipped pictures every half hour and `black` none. Both go before
the monitor's [wallpaper](../wallpaper/index.md), which stays in its own file and returns with `keep`.

## When idle

[Hypridle](../shell/index.md#locking-and-idle) runs the commands, so a program that holds off
idling, such as a video player or a presentation, holds these off too, and the wait starts again
when it ends.

- `tess-shell dim <monitor>` lays black over the monitor that leaves a quarter of its light,
  above everything but the lock screen. `tess-shell undim <monitor>` takes it away.
- `tess-shell saver <monitor>` shows the [screen saver](#screen-saver) on the monitor and
  `tess-shell unsaver <monitor>` ends it.
- `tess-shell standby <monitor>` turns the monitor off and `tess-shell wake <monitor>` on again.

The wait is for the mouse and keyboard as a whole: working on one monitor keeps all of them awake.

### Screen saver

Thin lines in the theme's accent and secondary colors wander over black. Most pixels are off, and no
line stays in one place, so nothing wears. Colors too dark to see on black are made brighter, and a
change of theme recolors the lines at once. The mouse pointer is hidden.

Only the monitor it is set for shows it. The others stay as they are, and nothing locks: any input
brings the desktop back. The [lock](../shell/index.md#locking-and-idle) keeps its own time. When the
session locks, the screen saver stays over the lock screen of its monitor until there is input, which
goes to the lock screen. That is a layer rule in `session.lua`.

It has to start before the monitor turns off to be seen. With a `saver` that isn't shorter than
`standby` it never starts, and the displays' time on the Power page also turns the monitor off.
Settings says so beside a time that is too long.

**Screen saver** in the [power menu](../bar/index.md#power) (`tess-shell saver`) shows it on every monitor at
once, protected or not. It starts to wait for input after a second without any, so that the
hand leaving the mouse doesn't end it, and then any input ends it everywhere. Until then it stays on:
the session still locks below it, but no monitor dims or turns off, whatever its times are. `tess-shell unsaver`
does too. A second Hypridle with a config of its own notices the input, as it also does so on the lock
screen.
`tess-wallpaper --saver --window` shows it in a window.

## What follows from the file

The bars and the wallpaper read `oled.conf` themselves. Settings and setup save it with
`tess_bar::oled::save`, which also writes the rest: the `oled` block of `desktop.lua` with a window
rule per monitor, the monitors with dark [title bars](../titlebars/index.md#parts) in
`titlebar/dim`, and the listeners in `~/.config/tessos/hypridle.conf`. After changing those keys by
hand, change something in Settings → Displays to write them too.
