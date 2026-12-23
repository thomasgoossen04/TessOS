# What TessOS needs from g1

This page lists gaps in g1 that affect TessOS. [The plan](../PLAN.md) tracks the work in TessOS
that depends on them.

## Terminal recovery

### `g1-tui`

`tess fix` needs a chat interface that runs directly on a Linux TTY when the graphical session
is broken. It must work without a window or display server.

## OpenGL rendering (non-GPU VMs)

### `ImageRenderer` target-height changes on OpenGL

Reusing one `ImageRenderer` across renders of different heights (as `tess-ui` does for title bar
backgrounds and buttons) clips the bottom of the smaller image under the OpenGL backend.

### Transparent windows on OpenGL

`WindowOptions::transparent` needs an alpha-enabled EGL surface on OpenGL so translucent Glass
widgets (`tess-search`, `tess-chat`, `tess-bar`) show through instead of clearing to opaque black
in non-GPU VMs. The icons on the desktop (`tess-desktop`) stay off there because of it.

## D-Bus

### Answering calls while a call waits

`Connection::call` queues the calls that arrive while it waits for its reply. Joining a Wi-Fi
network calls iwd, which calls back into the agent that holds the passphrase before it answers, so
`tess_bar::wifi` serves the agent on a second connection. iwd then asks the agent of the first
program that registered one, not necessarily ours. A call that runs a handler for incoming calls
while it waits would let one connection do both.

## Theme data

### A card's frame in g1-uic

`tess_ui::WindowFrame` gives Hyprland's windows the shape of a theme's cards, and has to repeat
the border width that `g1::uic::card` chooses per material. A public `UicTheme::card_border_width`
(or a `card_frame` with width, color, radius and shadows) would keep the windows in step with
cards when a material changes.

## Windowing and popups

### Reusable windows and popups without a full-screen scrim

`g1::ui::run` opens and destroys the GPU device, surface and renderer on each run, and layer-shell
popups (`tess-bar popup`) use a full-monitor transparent overlay so clicking outside closes them.
Hiding and showing a window while keeping its device and renderer alive, and supporting Wayland
popups (`xdg_popup` / grab-based click-outside dismissal) sized to the panel itself, would avoid
cold-starting a GPU context and redrawing a full-screen transparent surface on every popup open
and pointer move.

### The mouse leaving a surface

`g1-ui` doesn't say when the pointer leaves a window: the last element stays hovered, and a view
can't tell that nobody points at it. `tess-bar` asks Hyprland for the cursor's position instead
to know when a panel may hide or dim. An `InputEvent` for it, which also ends the hover, would do.

### Changing a layer surface while it is open

The size, margin, exclusive zone and input region of a layer surface are fixed when it opens. A
panel that hides closes its surface and opens a strip at the edge, which starts the GPU again each
time. Changing them on the open surface would let it slide out and in.

### Files dragged between programs

`g1-ui` has no drag and drop between windows, so files are dragged inside `tess-files` only. It
needs to offer and take `text/uri-list` as a Wayland drag source and target, with the action
(copy or move) and an image under the pointer.

### File and folder dialogs

`g1-ui` can't ask for a file or folder with the system's own dialog. On Linux that is the
`FileChooser` of the desktop portal, which `tess-files` serves on TessOS. `tess-code` has a text field
with suggestions for a project's folder instead. The dialog has to belong to the window that opens it,
whose handle (`xdg_foreign` on Wayland) only `g1-gpu` can get.

### Clipboard types

The clipboard of `g1-ui` is text. `tess-files` runs `wl-copy` and `wl-paste` for
`text/uri-list`, `x-special/gnome-copied-files` and pictures. Offering and reading bytes under
several MIME types at once would replace them.

## System calls

### Local time and free space

`tess-files` declares `localtime_r` and `statvfs` itself to show local dates and the space left
on a drive. `g1::fs` and a small time function could hold both.

## Input

### Keys of virtual keyboards

The Wayland driver takes `Key` from the evdev code of a key. A virtual keyboard such as `wtype` sends
codes of its own with a keymap that gives them meaning, so typed text arrives as Escape and other
wrong keys. Taking `Key` from the keymap's symbol where the code and the symbol disagree would let
`tess-vault` type logins into TessOS's apps.
