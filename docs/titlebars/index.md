# Title bars

Floating windows have a title bar with close and maximize buttons, in the look of a g1-uic theme.
Drag the bar to move a window, double-click it to maximize, and drag its top edge to resize. The
other layouts have none.

The owner picks the style under **Windows** in [desktop setup](../setup/index.md): the desktop
theme's, another theme's, or no title bars. The choice is the `titlebars=` line of `theme.conf`.

The sample terminal in setup uses the same background, ornaments and button artwork as the
plugin. The preset supplies the height, typography and palette. The desktop’s mode and accent
also apply to a separately chosen preset. Hyprland typesets the live window title with system
fonts, so glyphs and spacing can vary slightly from the preview.

## Parts

- **The plugin** (`plugins/titlebars/titlebars.cpp`, package `tess-titlebars`) draws the bar and
  title and handles the mouse. Setup's `desktop.lua` loads it in the floating layout only, and the
  bar's layout button loads and unloads it as it switches layouts.
- **The look** is rendered by `tess-ui` into `~/.config/tessos/titlebar/`. The plugin reads it when
  it loads and on every `hyprctl reload`.

| File | Holds |
|------|-------|
| `style` | `height`, `fill`, `text`, `inactive_text`, `font`, `text_size`, `weight`, `italic`, `align`, `buttons` |
| `background` | A strip stretched across the window, including the theme’s horizontal rules. The plugin falls back to `fill` if it cannot load the strip. |
| `close`, `maximize`, and each with `-hover` | A button, drawn 18 logical pixels wide |
| `ornament` | A header ornament or material icon, omitted where space is tight |

An image file is `width height`, a newline and premultiplied BGRA rows, at twice the logical size.

## Why

- **A Hyprland plugin**, because only the compositor can draw around another program's window. It is
  C++ because Hyprland plugins are; it has no settings or styles of its own.
- **Images and not uic itself**, so that nothing of g1 runs inside the compositor.
- **One Hyprland version.** Plugins use Hyprland's C++ interface, so the plugin refuses to load into
  any other version and says so. The package doesn't pin Hyprland, which would block upgrades;
  instead a pacman hook (`rebuild.sh`) compiles the plugin again from the
  [shipped source](../cli/index.md) after Hyprland or a library of it changes. A forked plugin is
  left to `tess update`.

## Building

`build.sh` compiles the plugin, for the package and for the hook. The package builds with the headers in `/usr/include/hyprland`. A machine without Hyprland downloads
the current header packages into the build folder and checks their signatures; nothing is installed.

A program that draws its own header bar, as libadwaita apps do, shows it below the title bar.
