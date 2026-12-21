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

### The rest of TessOS's icons in `UiIcon`

TessOS draws every icon as a `UiIcon`, so it follows the owner's icon set. A few have no `UiIcon`
and stand in for the nearest one: `AppWindow` (as `PanelTop`), `Bot` (as `Cpu`), `Columns3` (as
`Columns`), `EthernetPort` (as `Network`), `BatteryWarning` (as `BatteryLow`), `Volume`, the
speaker without waves (as `Volume1`), and `WifiLow` and `WifiHigh` (as `Wifi`).

### `UiIcon` in `sidebar_item_icon` and `icon_button`

Both take a `LucideIcon`, so the settings sidebar and the installer's menu button stay in plain
Lucide whatever the icon set.
