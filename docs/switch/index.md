# Window switcher (`tess-switch`)

Hold **Alt** and press **Tab** to go through the open windows, the one you used last first. Let go of
Alt to go to the marked one. A quick tap goes back to the previous window without showing anything.

| Keys, with Alt held | Effect |
|---------------------|--------|
| `Tab`, `→` | The next window |
| `Shift+Tab`, `←` | The one before |
| `↑`, `↓` | A row up or down |
| `Enter`, or a click on a window | Goes there |
| `Esc` | Stays where you are |

It shows the windows of every workspace and monitor with a picture of each, its icon, title and
workspace: up to 8 large ones, or 15 smaller ones at a time. [Minimized windows](../titlebars/index.md#minimizing-a-window) come last, and going to one
restores it.

[Settings → Keybinds](../settings/index.md) gives it other keys, also with Super or Ctrl held in place
of Alt.

## How it works

The session starts `tess-switch serve`, which waits without a window. The shortcuts run
`tess-switch next` and `tess-switch back`, and letting go of the held key runs `tess-switch done`.
Hyprland has to say so, since a window that opens while a key is held can't tell when that key was let
go before it opened. Hyprland runs no shortcut for Alt while Tab is still down, so `session.lua` of
[`tess-shell`](../shell/index.md) follows the key itself and sends `done` whichever of the two is let go
first. The windows are shown by a process of their own that ends with each use, and with
it the memory that the graphics driver takes, so waiting costs about 2 MB.

The pictures are taken with `grim` once the switcher opens, the marked window first, and show the
windows as they were at that moment. Until one is there, or where there is none, the app's icon takes
its place. A quick tap takes none. They stay in memory and are gone with the switcher.

`tess-switch --simulate` shows sample windows in an ordinary window.

## In the VM

Open three windows on two workspaces. Hold Alt and press Tab: each has its picture, also the one on the
other workspace and a minimized one. Tap **Alt+Tab** a few times: it goes between the last two. Hold
Alt, press Tab twice and let go: it goes to the third. Let go of Alt before Tab, quickly and slowly: it
goes there too. Minimize one and go back to it.
