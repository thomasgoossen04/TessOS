# The clock

`tess-clock` shows the time and date on a themed card, on the wallpaper. It is a
[widget](../shell/index.md): `shell.conf` places it.

```ini
[clock]
anchor = top-right
margin = 48 48
time = %H:%M
date = %A %-d %B
```

`time` and `date` are formats of `date(1)`; `time = %-I:%M %p` gives a 12-hour clock.
