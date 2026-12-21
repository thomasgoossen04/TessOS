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
in non-GPU VMs.

## Theme data

### A card's frame in g1-uic

`tess_ui::WindowFrame` gives Hyprland's windows the shape of a theme's cards, and has to repeat
the border width that `g1::uic::card` chooses per material. A public `UicTheme::card_border_width`
(or a `card_frame` with width, color, radius and shadows) would keep the windows in step with
cards when a material changes.

## Icons

### Every icon in the theme's icon set

The icon sets of g1-uic change the `UiIcon`s, but `icon`, `icon_muted` and `icon_styled` draw a
`LucideIcon` in plain Lucide whatever the set. TessOS draws about 80 Lucide icons that have no
`UiIcon`: apps and kinds (terminal, globe, code, music), status (Wi-Fi, volume, battery, power,
Bluetooth) and pages (monitor, palette, keyboard). With those calls following the active set (Thin
and Bold strokes for any icon, Filled and Pixel art where there is some, the stroke otherwise),
the owner's choice of icons reaches the bar, Spotlight, Tess, setup, the installer and settings.
