---
name: tess-ui
description: What the TessOS apps' interfaces share - reading the chosen theme and checking for Vulkan. Use when using or changing anything in crates/ui.
---

# tess-ui

What it offers and why: `docs/ui/index.md`.

## Modules

- `src/theme.rs`: `Appearance`, the installation and personal theme files, including RGB seeds, the
  palette (`scheme`, `hue`) and the owner's icon set (`icons`, `ICON_SETS`), which `theme` applies, so every app follows it, and
  see-through windows (`translucent`, set with `with_see_through`, over the theme's own; `see_through`,
  `window_opacity`, `window_fill`). Ask `see_through`, never whether the material is Glass.
  Every picker of colors goes over `palettes` and `accents`, which give whole looks: compare with
  `==`, take one by assigning it. A `hue` that is the palette's own accent is always `None`, or
  equal looks would differ.
  An app that paints `window_fill` also calls `cx.set_blur_behind(look.see_through())` after
  `use_theme`, for KWin, which blurs only windows that ask.
  `Appearance::surface_fill` is the background of every card on the desktop and `panel_fill` of every panel
  that floats over windows, not the theme's `surface_fill`, which misses the owner's choice; its least opacity is in
  one place, `PANEL_OPACITY`.
  `use_theme` is how every app sets its theme each frame: comparing only g1-ui's theme misses a
  change of icon set.
- `src/desktop.rs`: the theme of GTK, Qt 5 and 6, KDE's apps (`kdeglobals`) and Ghostty. The packages
  it relies on are in the `depends` of `pkg/tess-setup` and `pkg/tess-settings`.
  `palette` is the file plugins read; its names are in `docs/plugins/index.md`.
- `src/buttons.rs`: `follow_titlebars`, which hides the window buttons of GTK programs while
  `desktop.lua` loads the title bar plugin. Call it after writing that file.
- `src/titlebar.rs`: the setup preview and files of the [title bar plugin](../tess-titlebars/SKILL.md),
  and `WindowFrame`, the shape of a theme's cards (radius, outline, shadow) as Hyprland config for
  `desktop.lua` and around setup's sample window. Its border widths mirror `g1::uic::card`'s.
  Keep the three window controls in sync with the plugin, including their order on each side.
- `src/keyboard.rs`: the keyboard layouts that the installer and the settings app offer, with their
  console and XKB names, and the line that sets one in the system's Hyprland configs (`set_in`). It
  goes above the line that loads `desktop.lua`, which may choose another.
- `src/oled.rs`: `Oled` and `Protection`, the [protection of each monitor](../../../docs/oled/index.md).
  A key goes into `set`, `text`, their test, the docs and the Displays page of `tess-settings`.
- `src/packages.rs`: `Packages`, how far pacman is, from the lines it prints.
- `src/i18n.rs`: [interface translations](../../../docs/translations/index.md). A program calls
  `init` where it opens a window, not for commands or services; `use_theme` then has its windows redrawn when the language changes.
  Without `init` everything is English, so tests don't depend on the computer's language.
- `src/header.rs`: `section_header`, the header of cards inside a window.
- `src/gpu.rs`: `has_vulkan` (checks Vulkan on the presenting GPU). g1-gpu falls back to OpenGL by itself.
- `src/prompt.rs`: the Oh My Bash prompt: the themes of `files/prompts.txt`, their colors, the
  script setup writes, and `refresh`, which the settings app runs after a theme change. It rewrites
  only a script that starts with `MARKER` and uses the desktop theme's colors (`;38;2;`), keeping
  its `OSH_THEME` when that is one of the themes. `pkg/oh-my-bash/PKGBUILD` reads the list too.

## Invariants

- `Appearance::parse` reads anything `file` writes and never fails: an unknown value is the default.
- `write_desktop` only writes files under the home it is given, so tests use a temporary one.
  Commands belong in `apply_desktop`.
- The files of the owner that it touches keep their other settings, and icons, fonts and color
  schemes the owner chose stay.

## Changing it

`cargo test -p tess-ui`. The installer, greeter and desktop setup link this library.
Bump their versions when it changes.
