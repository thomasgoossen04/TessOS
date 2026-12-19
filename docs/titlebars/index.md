# Title bars

Floating windows have a title bar with close and maximize buttons, in the look of a g1-uic theme.
Drag the bar to move a window, double-click it to maximize, and drag its top edge to resize. The
other layouts have none.

The owner picks the style under **Windows** in [desktop setup](../setup/index.md): the desktop
theme's, another theme's, or no title bars. The choice is the `titlebars=` line of `theme.conf`.

## Parts

- **The plugin** (`plugins/titlebars/titlebars.cpp`, package `tess-titlebars`) draws the bar and
  title and handles the mouse. Setup's `desktop.lua` loads it in the floating layout only.
- **The look** is rendered by `tess-ui` into `~/.config/tessos/titlebar/`. The plugin reads it when
  it loads and on every `hyprctl reload`.

| File | Holds |
|------|-------|
| `style` | `height`, `fill`, `text`, `inactive_text`, `font`, `text_size`, `align`, `buttons` |
| `close`, `maximize`, and each with `-hover` | A button, drawn 18 logical pixels wide |
| `ornament` | The theme's card header ornament, when it has one |

An image file is `width height`, a newline and premultiplied BGRA rows, at twice the logical size.

## Why

- **A Hyprland plugin**, because only the compositor can draw around another program's window. It is
  C++ because Hyprland plugins are; it has no settings or styles of its own.
- **Images and not uic itself**, so that nothing of g1 runs inside the compositor.
- **One Hyprland version.** Plugins use Hyprland's C++ interface, so the plugin refuses to load into
  any other version and says so. The package doesn't pin Hyprland, which would block upgrades.

## Building

The package builds with the headers in `/usr/include/hyprland`. A machine without Hyprland downloads
the current header packages into the build folder and checks their signatures; nothing is installed.

A program that draws its own header bar, as libadwaita apps do, shows it below the title bar.
