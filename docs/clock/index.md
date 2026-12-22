# The clock

`tess-clock` shows the time and date on the wallpaper, on a card of the theme's material or as
plain text. It is a [widget](../shell/index.md): `shell.conf` places it, and
[Settings → Widgets](../settings/index.md#widgets) changes it.

The clock redraws on a theme change even between ticks.

```ini
[clock]
anchor = top-right
margin = 48 48
time = %H:%M
date = %A %-d %B
style = card
size = 340 150
```

| Key | Values | Default |
|-----|--------|---------|
| `time`, `date` | Formats of `date(1)`; `time = %-I:%M %p` gives a 12-hour clock, `%H:%M:%S` seconds | `%H:%M`, `%A %-d %B` |
| `style` | `card` (a translucent card that blurs the wallpaper) or `plain` (text alone) | `card` |
| `size` | Width and height in logical pixels; the text grows with the height | `340 150` |

The surface is transparent, so the wallpaper shows around the card's rounded corners. The clock
changes once a minute, or every second when a format shows seconds.
