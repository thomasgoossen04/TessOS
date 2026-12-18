# What TessOS would like from g1

Building blocks TessOS needs that g1 doesn't have, ordered by when TessOS needs them. None of them is
specific to TessOS. Many overlap with TiaraOS's list (`~/Dev/TiaraOS/docs/g1-wishlist.md`), which has
more detail on them. g1 is developed separately; this list is input for that work, not a spec.

## P0: needed for the first milestones

### `g1-app`: running as a program or service
XDG and system paths, a settings file (plain struct, atomic write, reload on change), logging to
stderr and the journal, signal handling, `sd_notify`.

## P1: needed soon after

### `g1-gpu` falling back when Vulkan fails to start
`BackendKind::Auto` tries OpenGL only on `NoBackend`. A loader whose drivers all fail returns
`VK_ERROR_INITIALIZATION_FAILED` from `vkEnumeratePhysicalDevices`, which ends the program, as in a
virtual machine without Venus. The installer covers it by starting itself again with the Vulkan
drivers hidden.

### Password input in `g1-ui`
A text input that draws a mark for each character, with copying off. The installer's wizard asks for
the disk passphrase, the user password and Wi-Fi passwords, with its own wrapper that draws
dots over a plain input whose text has no colour.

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
- **`g1-tui`**: a terminal chat view for `tess fix` so the owner can talk to the AI from a TTY
  when the graphical session is broken.
