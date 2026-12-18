# What TessOS would like from g1

Building blocks TessOS needs that g1 doesn't have, ordered by when TessOS needs them. None of them is
specific to TessOS. Many overlap with TiaraOS's list (`~/Dev/TiaraOS/docs/g1-wishlist.md`), which has
more detail on them. g1 is developed separately; this list is input for that work, not a spec.

## P0: needed for the first milestones

### `g1-tui`: terminal UI
The installer runs on the live ISO's console, where no graphical session exists: screens, input,
lists, forms, progress, and a chat view for talking with the AI. `tess fix` uses it too.

### `g1-cli`: command-line arguments
Argument parsing derived from a struct, with subcommands and generated help. Every TessOS app has a
command line.

### `g1-app`: running as a program or service
XDG and system paths, a settings file (plain struct, atomic write, reload on change), logging to
stderr and the journal, signal handling, `sd_notify`.

## P1: needed soon after

### `g1-ui` on Wayland layer-shell
The TessOS desktop pieces (bar, launcher, notifications, the AI panel) are layer-shell surfaces:
layers, anchors, exclusive zones, keyboard interactivity.

### `g1-uic` theme export
TessOS themes the whole desktop from g1-uic's themes. It needs the resolved palette of a theme, mode
and seed color as data (the same OKLCH adjustment the gallery does), so it can write config for
Hyprland, GTK, Qt and the terminal.

### `g1-fs`
Watching files (inotify), atomic writes, directory walking, file locks.

## P2: useful later

- **`g1-dbus`**: a minimal D-Bus client (NetworkManager, BlueZ, logind, UPower, notifications).
  Until then TessOS uses the command-line tools.
