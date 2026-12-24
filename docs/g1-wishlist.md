# What TessOS needs from g1

This page lists gaps in g1 that affect TessOS and take a larger change, which needs the human's
permission. [The plan](../PLAN.md) tracks the work in TessOS that depends on them.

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

## HTTP

### TLS in the client of `g1-http`

`Client` speaks plain HTTP over TCP only. The [Syncthing page](plugins/syncthing.md) runs `curl` when
the owner has Syncthing use HTTPS, or listen on a Unix socket. TLS would need a way to accept a
certificate a local service made for itself.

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

### Keys held when a window opens

A window that gets the keyboard while Alt is held isn't told: `Cx::modifiers` is empty until the next
press, and `Focused` says nothing of it. `tess-switch` can't know whether Alt was let go before it
opened, so Hyprland has a shortcut that tells it. The modifiers of `wl_keyboard.enter` would do.

### Clipboard types

The clipboard of `g1-ui` is text. `tess-files` runs `wl-copy` and `wl-paste` for
`text/uri-list`, `x-special/gnome-copied-files` and pictures. Offering and reading bytes under
several MIME types at once would replace them. `tess-clipboard` also needs to be told of changes
without having the keyboard (`ext-data-control-v1`), for which it runs `wl-paste --watch`.

### Pictures of the screen

`tess-snip` runs `grim` for a picture of each monitor. A capture of a monitor or a window into a
`g1::ui::Image` through `ext-image-copy-capture-v1` would replace it.

### Writing PNG

`g1::doc` reads PNG and nothing writes it, so `tess-snip` pipes its pixels through ImageMagick,
which takes most of the time of a copy. An encoder for an `Image` would do.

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

## Other systems

### Windows on Windows and macOS

`g1-gpu` opens windows only on Linux and in web pages, so [`tess-creator`](creator/index.md) has no
interface but the terminal on Windows and macOS. It needs windows with mouse, keyboard, clipboard and
scaling there, and the file dialogs of `g1-ui`.

### HTTPS over TCP in `g1-http`

The client speaks TLS only for HTTP/3, so `tess-creator` brings a `Connector` of its own with rustls. A
connector in `g1-http` that takes a `TlsClientConfig`, and ships root certificates or reads those of
the system, would serve every program that downloads something.
