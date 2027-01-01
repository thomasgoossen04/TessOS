# The widget host

`tess-shell` runs the widgets of the desktop: it starts them, starts one that ends again, places
them on the monitors and follows the config. The session starts it at login.

## The config

`~/.config/tessos/shell.conf` has a section for each widget, and is read again whenever it is saved.

```ini
[clock]
monitor = all
anchor = top-right
margin = 48 48
```

| Key | Values | Default |
|-----|--------|---------|
| `monitor` | `all` for one on each, `any` for one where the compositor chooses, or a name such as `DP-1` | `all` |
| `anchor` | `center`, `top`, `bottom`, `left`, `right`, `top-left`, `top-right`, `bottom-left`, `bottom-right` | `center` |
| `margin` | Pixels across and down from the anchored edges | `0 0` |
| `layer` | `background`, `bottom`, `top`, `overlay`; windows are between `bottom` and `top` | `bottom` |
| `exclusive` | Logical pixels reserved along the anchored edge so windows stay out of it (`-1` overlaps others) | `0` |
| `hidden` | `true` keeps the widget closed until it is toggled | `false` |
| `enabled` | `false` turns the widget off, for `toggle` too, and keeps its settings | `true` |
| `persistent` | `true` keeps a toggled widget running and forwards `toggle` to it over `TESS_TOGGLE_SOCK` | `false`, `true` for `search` |
| `widget` | The widget to show, which lets two sections show the same one | the section's name |

Any other key is a setting of the widget. A line that is wrong is left out, and the shell says which
on its standard error. `hyprctl monitors` lists the monitors' names.

### Bringing old configs up to date

A later version of TessOS can need a setting that an earlier one wrote to change, since a config
file that is there is never written over. At login `tess-shell` makes each such change once, before
it reads the config, and keeps the file as it was beside it, as
`<file>.before-<change>`. The list of those made is in `~/.local/state/tessos/migrations`, so a
setting the owner sets back stays, and what was changed is logged in `migrations.log` beside it. Only a
value that an old version wrote is changed; comments and the rest of the file stay.

| Change | What it does |
|--------|--------------|
| `desktop-icons-on-every-monitor` | `monitor = any` of the desktop's icons becomes `all` |
| `log-out-asks-first` | A Log out shortcut that `desktop.lua` has on other keys [asks first](../bar/index.md#asking-first) |

*Keep them up to date* on the Updates page of [Settings](../settings/index.md) turns this off, for an
owner who edits the files; it is `automatic = false` in `~/.config/tessos/migrations.conf`. Turning it
on again makes the changes that are still to do.

## Which window is in front

Moving the mouse over a floating window focuses it and leaves the order alone. It comes to the front,
with its menus and popovers, when you click anywhere in it or when it gets focus another way: the taskbar,
[Spotlight](../search/index.md), [Alt+Tab](../switch/index.md), a shortcut, or a program that opens
something in it after a click, such as a link in the browser. Clicking a maximized window puts the windows
over it behind it, except those of the same program and pinned ones.

Clicking the taskbar button of a focused window that others cover brings it to the front; the next click
minimizes it.

Hyprland only raises a window for a click, and keeps windows above a maximized one. The rest is
`/usr/share/tessos/stacking.lua`, which `/etc/xdg/hypr/hyprland.lua` loads, so it follows updates of
`tess-shell`. Tiled windows stay behind floating ones, and so do their menus.

## Keys, touchpad and pointer

`stacking.lua` also loads `/usr/share/tessos/session.lua`, so that updates of `tess-shell` reach
installed systems. It runs before the owner's `desktop.lua`, which wins.

| Input | What it does |
|-------|--------------|
| Volume, brightness and media keys | Also on the lock screen; volume and brightness repeat while held |
| Letting go of **Alt** in the [window switcher](../switch/index.md) | Goes to the marked window, also while Tab is still down |
| **Print** | [Snipping tool](../snip/index.md), as **Super+S** |
| **Alt+F4** | Closes the window, as **Super+Q** |
| **Super+Shift+arrows** | Moves the window in that direction |
| **Super** and the wheel, or a three-finger swipe sideways | Next or previous workspace |
| A drag on a window's edge | Resizes it |

It also turns off Hyprland's logo, splash text, update news and donation reminder, and leaves scaling
to [X11 programs](../desktop/x11.md), which the shell tells the scale.

## Programs with their own bar

`session.lua` lists the programs, such as Steam and Discord, whose windows get
[no title bar](../titlebars/index.md#programs-with-their-own-bar).

## Window sizes

`session.lua` does what follows too.

- The size of a floating window is kept by program when its last window closes, in
  `~/.local/state/tess-window-sizes`, and the first window the program opens next gets that size,
  in the middle of its monitor. Other windows of a program, such as its dialogs, keep the size they
  ask for. A browser with no kept size that asks for less than 60 % of the screen's width gets 70 % of
  the width and 85 % of the height.
- Switching to the floating layout brings every window inside its monitor, and shrinks one that is
  larger than it. `tess_fit(window)` does this.
- A tap of the **Super** key opens or closes the [start menu](../bar/index.md#start-menu)
  (`tess-bar start-menu`). Super used in a shortcut or to drag a window doesn't.

## Keys

`tess-shell toggle <section>` shows a closed widget and closes a shown one. `tess-shell fill-width`
(bound to **Super+Shift+Space**) widens the active column in Hyprland's scrolling layout to fill
the remaining space on screen without pushing other fully visible columns off screen, and restores
its previous width when pressed again. Bind them in Hyprland:

```lua
hl.bind("ALT + Space", hl.dsp.exec_cmd("tess-shell toggle search"))
hl.bind("SUPER + SHIFT + Space", hl.dsp.exec_cmd("tess-shell fill-width"))
```

## Behaviour

- A change to a section starts its widgets again. The bar, clock, Spotlight, Tess and the
  [icons on the desktop](../files/index.md#the-desktop) reload
  `~/.config/tessos/theme.conf` in place. Other widgets restart on a theme change so they get
  the updated `TESS_THEME` environment variable.
- A widget that ends is started again after 1, 2, 4 and 8 seconds. After a fifth end in a row it stays
  closed until its section changes. A run of a minute starts the count again. A toggled widget that
  closes itself stays closed.
- A widget that closes without an error after running for a second or more is started again at once,
  however often. The bar does this when its size or place changes.
- A persistent widget stays running after it closes, so it opens again at once. The first opening
  after login starts it.
- A monitor that is plugged in gets its widgets, and they end with it.
- Widgets end with the shell.

## Widgets

A widget is a program `tess-<name>` with its own layer-shell surface, so one is forked, rebuilt or
crashes alone. The shell passes it its place and settings in the environment, and holds its
standard input open: end of input means the shell is gone. A widget in Rust calls
`tess_shell::run`, which does both, and reads its settings with `tess_shell::option`.

The [bar and taskbar](../bar/index.md), [Spotlight search](../search/index.md), [Tess widget](../chat/index.md) and [clock](../clock/index.md) are widgets.

The bar and Spotlight share `tess_shell::windows`. It reads the original workspace from
`special:tess-minimized-<number>` and checks the window again in Hyprland when the owner
[restores it](../titlebars/index.md#minimizing-a-window).

## Locking and idle

**Super+L** or `tess-shell lock` locks the session. **Super+P** opens the [power menu](../bar/index.md).
Hyprland starts Hypridle with `tess-shell idle`, which replaces one that runs already in the same
session, told by `XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY`. A compositor run inside the session, as one
under test, reads the same config and starts a Hypridle of its own; the session's keeps running. It reads the
owner's `~/.config/tessos/hypridle.conf`, which [Settings → Power](../settings/index.md#power)
writes, or else `/etc/tessos/hypridle.conf`. It honors idle inhibitors. Unless the owner chose other
times, it locks after five minutes of inactivity and turns the displays off after ten minutes.
Input or waking from sleep powers them back on. After fifteen minutes `tess-shell suspend-on-battery`
suspends a computer that runs on its battery. With the charger connected it stays on, so that long
work can finish. [OLED monitors](../oled/index.md#when-idle) can darken,
show a screen saver and turn off after times of their own.

The shell reads the theme for each lock and writes a Hyprlock palette and layout under
`$XDG_RUNTIME_DIR`. The package supplies a fallback in `/usr/share/tessos/hyprlock.conf`.
[Plugins](../plugins/index.md#what-a-plugin-is) can add to the layout.
Hyprlock shows the clock, account name and password field on every monitor. It checks the
account password through `/etc/pam.d/tess-lock`. The shell blocks Hyprlock's signal unlock
and sets the grace period to zero. The shell never handles the password.

What Hyprlock says, and why a lock failed, is in the journal: `journalctl -t tess-lock`. When the
journal can't be reached, Hyprlock runs without it.

The power menu runs `tess-shell suspend`. It asks logind to lock the session and waits up to
eight seconds for Hypridle to report a lock over `org.freedesktop.ScreenSaver`. A missing
confirmation cancels the request. For sleep initiated elsewhere, [Hypridle](https://wiki.hypr.land/hypr-ecosystem/user/hypridle/)
starts the same locker and holds a delay inhibitor until the compositor reports a lock.
[Logind limits that delay](https://man.archlinux.org/man/systemd-inhibit.1.en).

A `tess-shell suspend` that fails says why in a notification, whether the power menu, a popup,
Hypridle or the [battery warning](../notifications/index.md#battery) asked for it.

## Testing in the VM

Press **Super+L**. Check that Escape, empty input and a wrong password leave the session
locked and the account password unlocks it. Leave the VM idle for ten minutes and wake the
displays. Check that both still show the lock. On a VM with suspend support, choose Suspend
from **Super+P** and check that resume also requires the password.


`cargo xtask vm --two-monitors` gives the machine a second monitor, which QEMU shows through
**View → virtio-vga.1**.
