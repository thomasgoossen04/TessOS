# Title bars

Floating windows have a title bar with minimize, maximize and close buttons, in the look of a g1-uic theme.
Drag the bar to move a window, double-click it to maximize, and drag its top edge to resize. The
other layouts have none.

The owner picks the style under **Windows** in [desktop setup](../setup/index.md): the desktop
theme's, another theme's, or no title bars. The choice is the `titlebars=` line of `theme.conf`.

Every style can have its buttons on either side, chosen there or under **Settings → Appearance →
Window buttons**. That is the `buttons=` line, `left` or `right`; without it Glass has them on the
left and the other themes on the right.

Windows take the shape of the theme's cards: Hyprland draws them with the card's corner radius and
outline (with drop shadows disabled), and the title bar sits inside that outline with the same
rounded corners, so bar and window read as one card. Translucent materials (Glass, Fluent) give the
bar the card's frosted fill, which blurs what is behind it. The frame follows the title bars' theme,
or the desktop theme when title bars are off, and applies in every layout.

The sample terminal in setup uses the same frame, background, ornaments and button artwork as the
plugin. The preset supplies the height, typography and palette. The desktop’s mode and accent
also apply to a separately chosen preset. Hyprland typesets the live window title with system
fonts, so glyphs and spacing can vary slightly from the preview.

## Programs with their own bar

Some programs, such as Steam and Discord, always draw a bar with window buttons, and no setting hides
them. Their windows get no title bar, so that every button is there once. They keep the frame and are
dragged, minimized, maximized and closed with their own bar.

The known ones are the list `OWN_BARS` in `/usr/share/tessos/session.lua`
(`crates/shell/files/session.lua`), by window class, which `hyprctl clients` shows. A rule in
`~/.config/tessos/desktop.lua` adds a program, or gives a listed one its title bar back:

```lua
hl.window_rule({ match = { class = "^obsidian$" }, tag = "+tess-own-bar" })
hl.window_rule({ match = { class = "^steam$" }, tag = "-tess-own-bar" })
```

It is a list because programs don't say whether they draw buttons: X11 programs can ask for a window
without decorations, but games and splash screens do so too.

Hyprland drops two things such programs ask for, which the plugin does instead:

- **Minimizing**, for windows with the tag only, since games ask for it when they lose focus.
- **Dragging an X11 window by its own bar.** Hyprland ignores the message for it
  (`_NET_WM_MOVERESIZE`). `tess-shell` hears it and calls the plugin's
  `hl.plugin.tess_titlebars.drag(window, direction)`, for every X11 program.

## Minimizing a window

Click the minus button or press **Super+M**. The shortcut also works in tiling and scrolling
layouts. The window stays open on a hidden Hyprland workspace. Click its
[taskbar or dock](../bar/index.md) button to restore it on its original workspace, or open
[Spotlight](../search/index.md) with **Alt+Space**, type `/win` and select the window.

Buttons on the left start with close, those on the right end with it. Glass has them in red (close),
yellow (minimize) and green (maximize). Hover over the yellow dot to see
the minus sign. Windows pinned across workspaces by Hyprland stay visible.

If the theme files lack a usable minimize image, the plugin draws a minus in the title text
color in the same spot. A missing hover image leaves the regular button visible.
Run `hyprctl reload` to pick up regenerated artwork.

## Parts

- **The frame** is part of setup's `desktop.lua`, from `tess_ui::WindowFrame`: `rounding`, the
  `border_size` and border colors (the card's outline, dimmed for windows without focus), and
  `shadow = { enabled = false }`.

- **The plugin** (`plugins/titlebars/titlebars.cpp`, package `tess-titlebars`) draws the bar and
  title and handles the mouse. It also squares the top corners of the window, which Hyprland
  rounds, so the content meets the bar in a straight line. Setup's `desktop.lua` loads it in the floating layout only, and the
  bar's layout button loads and unloads it as it switches layouts.
- **The look** is rendered by `tess-ui` (`dim` is written by `tess_bar::oled`) into `~/.config/tessos/titlebar/`. The plugin reads it when
  it loads and on every `hyprctl reload`.

| File | Holds |
|------|-------|
| `style` | `height`, `fill` (`#rrggbb` or `#rrggbbaa`), `blur`, `text`, `inactive_text`, `font`, `text_size`, `weight`, `italic`, `align`, `buttons` |
| `dim` | The [OLED monitors](../oled/index.md) on which windows without focus have dark bars, a connector a line |
| `background` | A transparent strip stretched across the bar with the theme’s horizontal rules. The plugin draws `fill` under it with the window's rounded top corners. |
| `close`, `minimize`, `maximize`, and each with `-hover` | A button, drawn 18 logical pixels wide |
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

A program that draws its own header bar, as libadwaita apps do, shows it below the title bar,
with the square corners the [GTK theme](../ui/index.md#the-desktop-theme) gives it.
Its own window buttons are hidden while the layout has title bars and come back in the others,
through `button-layout` in `gsettings` (`tess_ui::follow_titlebars`). A button layout the owner
chose stays.
