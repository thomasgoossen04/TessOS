# OLED protection

Bright things that never move wear an OLED display unevenly, until their outline stays visible.
TessOS can protect each monitor on its own, and a monitor without protection stays as it is. The
owner chooses it in [Settings → Displays](../settings/index.md#oled-protection).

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
```

| Key | Values | Default |
|-----|--------|---------|
| `bar`, `dock` | `always`, `dim`, `auto-hide` or `overlap` | `always` |
| `reveal-delay` | Milliseconds the mouse is at the edge before a hidden panel shows, up to 10000 | `150` |
| `hide-delay` | Milliseconds the mouse is away before a panel hides or dims, up to 10000 | `800` |
| `dim-level` | The brightness of a dimmed panel, 10 to 90 percent | `40` |
| `shift` | Move the contents of the panels by a few pixels every three minutes | `false` |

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
