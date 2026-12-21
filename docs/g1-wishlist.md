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

## Components and windows

### A scrolling `select`

`g1::uic::select` opens to the full length of its options. The settings app's title bar choice
has 20, so the menu runs far past the window. A maximum height (in rows or pixels) after which the
menu scrolls, keeping the selected option in view when it opens, would fit long lists.

### A minimum window size

`WindowOptions` has no minimum size, so a window can be made narrow enough that rows wrap text a
letter per line. The settings app needs a `min_size` that the compositor is told about
(`xdg_toplevel.set_min_size` on Wayland, size hints on X11).

### Icons in `sidebar_item`

`g1::uic::sidebar_item` shows text only. The settings app's sidebar wants a Lucide icon before
each page's name, with the item's colors and animation.
