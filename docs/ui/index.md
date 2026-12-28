# The shared interface code

`tess-ui` (`crates/ui`) is what the interfaces of the TessOS apps share. It is a library, built into
each app, so it has no package.

- **The chosen theme.** The installer writes `/etc/tessos/theme.conf` (`theme=`, `mode=`, `seed=`);
  `Appearance::load` prefers the [owner’s theme](../setup/index.md) in `~/.config/tessos/theme.conf`
  and falls back to the installation theme. A seed is a named color or `#rrggbb`.
  `palette=` (`Nord`, `Mono`, ..., the names in g1-uic's `SCHEMES`) dresses the theme in one of 25
  [well-known palettes](../../g1/docs/uic/schemes.md), and `accent=` (`Ink`, `Red`, `Orange`, ...)
  names the accent among its colors; without it the palette has its own. A palette takes the place
  of the seed, which stays in the file for when the palette is taken off.
  `icons=` (`lucide`, `thin`, `bold`, `filled`, `pixel`, `phosphor`, `heroicons`, `bootstrap` or
  `octicons`, the names in `ICON_SETS`) gives every TessOS interface and the title bars that g1-uic
  icon set; without it each theme has its own.
  `buttons=` (`left` or `right`) is the side of the [title bars' buttons](../titlebars/index.md);
  without it their theme chooses.
  `see-through=` (`on` or `off`) lets the desktop through windows, title bars, panels and widgets in any
  theme, or in none; without it Glass does.
  `opacity=` (30 to 100, 80 without it) is how opaque see-through windows are;
  an app with a transparent window paints `Appearance::window_fill` behind it. Hyprland blurs what
  shows through on its own. KWin does it only for windows that ask, so these apps also pass
  `Appearance::see_through` to `Cx::set_blur_behind` each frame.
  `Appearance::theme` gives the g1-uic theme, icon set included.
- **Panels over the desktop.** `Appearance::surface_fill` is the background of the bar, the widgets and
  the notifications. `Appearance::panel_fill` is the background of the bar's popups, Spotlight, Tess,
  the clipboard, the window switcher and the power menu. With see-through windows Hyprland frosts the
  desktop behind it, and it is at least 72% opaque so that text reads on any wallpaper.
- **Language.** `i18n` loads the [catalog](../translations/index.md) of the chosen language into
  g1-uic and follows changes to it.
- **Cards inside a window.** `section_header` is a card's header without the window buttons of Glass
  and the title bar of Classic, which belong only to a panel that stands for a window.
- **Floating windows.** `Appearance::titlebar_preview` draws a sample [title bar](../titlebars/index.md)
  in setup. `Appearance::write_titlebar` uses one `ImageRenderer` for the background,
  minimize, maximize and close buttons and the ornaments it writes for Hyprland.
- **The rest of the desktop.** `Appearance::apply_desktop` writes the theme for other programs into
  the owner's home and has running ones pick it up. See
  [the desktop theme](#the-desktop-theme).
- **OLED protection.** `oled` reads and writes the [protection of each monitor](../oled/index.md).
- **Package progress.** `Packages` reads pacman's lines and says how far a transaction is, for the
  progress bars of the installer and desktop setup.
- **Vulkan check.** `has_vulkan` checks whether g1 can open a presenting Vulkan device on the
  compositor's GPU (without probing unrelated drivers). Apps open their windows without it, as `g1-gpu`
  falls back to OpenGL on any Vulkan error itself.

## The desktop theme

[Desktop setup](../setup/index.md) applies the theme at each login and when the owner changes it.

| Program | What is written | When a running program changes |
|---------|-----------------|--------------------------------|
| GTK 3 | A theme for GTK 3 and 4 in `~/.local/share/themes/tessos-a` or `tessos-b`: [adw-gtk3](https://github.com/lassekongo83/adw-gtk3) with the theme's colors, selected with `gsettings`, which the shell passes on to [X11 programs](../desktop/x11.md#the-theme) | At once |
| GTK 4 and libadwaita | The same colors in `~/.config/gtk-4.0/tessos.css`, imported by `gtk.css`, and light or dark in `gsettings` | When it is started again |
| Qt 5 and 6 | A qt5ct and a qt6ct color scheme, chosen in `~/.config/qt5ct/qt5ct.conf` and `~/.config/qt6ct/qt6ct.conf`, with Breeze icons for light or dark and GTK's fonts | At once |
| KDE's apps | The colors in `~/.config/kdeglobals`, with the same icons, and as the scheme `TessOS` in `~/.local/share/color-schemes` | When it is started again |
| [Plugins](../plugins/index.md#following-the-theme) | The colors in `~/.config/tessos/palette.conf`, and their `theme` hooks run | At once, if the plugin can |
| Firefox | Colors and shapes, by the [Firefox plugin](../firefox/index.md) | At once |
| Ghostty | `~/.config/ghostty/themes/tessos`, with `theme = tessos` in the config | At once |

The owner's other settings in these files stay. A `theme` already named in the Ghostty config wins,
and so do Qt icons and fonts and a KDE color scheme the owner chose, in `kdeglobals` or in one app.
GTK reads a theme again only when its name changes, which is why there are two directories. The
session sets `QT_QPA_PLATFORMTHEME=qt6ct` for Qt; qt5ct answers to that name too. KDE's apps need
`kdeglobals` because they read their own color scheme beside Qt's palette.

Programs that draw their own header bar, such as Firefox and libadwaita's, get square window corners
from the GTK theme. Hyprland rounds every window, and a corner the program rounds as well leaves a
hole under the title bar.

Browsers, Electron apps and Flatpaks learn light or dark from the desktop portal, whose GTK backend
reads it from `gsettings`. The session sets the pointer to Adwaita, GTK's default, so it looks the
same over Hyprland, Qt and X11 windows.
