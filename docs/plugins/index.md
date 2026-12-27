# Plugins

A plugin is an optional part of TessOS: something too specific, heavy or complicated for every
system, which TessOS sets up completely for the owner who wants it. This page covers what plugins
are, how they are used and how one is made.

- [dev.md](dev.md): the development plugin, with [nvim.md](nvim.md) on its editor.
- [syncthing.md](syncthing.md): folders that stay the same on several devices.
- [tailscale.md](tailscale.md): the owner's devices on one private network.
- [Firefox theme](../firefox/index.md), the plugin of `tess-firefox`.
- [Music](../music/index.md), the plugin of `tess-music`.
- [Windows apps and games](../proton/index.md), the plugin of `tess-proton`.
- [Passwords](../vault/index.md), the plugin of `tess-vault`.
- [Virtual machines](../vm/index.md), the plugin of `tess-vm`.
- [Wallpaper Engine](../wallpaper/engine.md), the plugin of `tess-wallpaper-engine`.

## Using them

[Desktop setup](../setup/index.md) has a Plugins page. After it, [Settings](../settings/index.md) and
the [App Store](../store/index.md) have one, where plugins are also turned off and removed. In a
terminal:

| Command | What it does |
|---------|--------------|
| `tess-plugins list` | Shows the plugins and which are installed and on |
| `tess-plugins install ID` | Installs the package, sets up what needs root and turns the plugin on |
| `tess-plugins remove ID` | Turns the plugin off and removes the package |
| `tess-plugins enable ID`, `disable ID` | Turns an installed plugin on or off for you |
| `tess-plugins theme` | Has your plugins follow the theme; TessOS runs it at each change |
| `tess-plugins lock` | Tells your plugins that the screen locks; the lock screen runs it |

A plugin is installed for the computer and turned on for each owner. The ids of the ones that are on
are the lines of `~/.config/tessos/plugins.conf`.

## What a plugin is

A plugin is a normal Arch package, so its dependencies, updates, snapshots and
[forks](../cli/index.md) are those of any package. What makes it a plugin is the folder
`/usr/share/tessos/plugins/ID/`:

| File | What it is |
|------|------------|
| `plugin.conf` | The manifest, the only file that is required |
| `enable` | Run as the owner when they turn the plugin on. Running it again changes nothing |
| `disable` | Run as the owner when they turn it off. It keeps what the owner made |
| `theme` | Run as the owner after `enable` and at each change of theme |
| `lock` | Run as the owner when the screen locks |
| `hyprlock.conf` | Added to the config of the lock screen of owners who have it on. Its colors are `$canvas`, `$text`, `$accent`, `$field` and `$danger` |
| `hyprland.lua` | Loaded into the Hyprland config of owners who have it on, before their own `desktop.lua`: shortcuts and window rules |

The hooks are programs in any language. They get the plugin's folder in `PLUGIN`, no terminal and
no root. One that fails says why on stderr and exits with an error, which the owner is shown.

The manifest has a `key = value` on each line:

| Key | Value |
|-----|-------|
| `package` | The name of the package. Required |
| `name` | What the owner sees. Required |
| `summary` | One or two sentences on what it adds |
| `next` | What to do once it is on |
| `icon` | The name of a g1-uic `UiIcon`, such as `code`. A puzzle piece without it |
| `settings` | The page of [Settings](../settings/index.md) that belongs to the plugin, as `--page` takes it. The page is there while the plugin is installed, and **Set up** beside the plugin opens it |
| `services` | systemd units to enable and start on installing, and to disable before removing |
| `graphics32` | `yes` installs the 32-bit drivers of the computer's graphics cards in the same go. pacman can't tell which one fits, and would take the first by name |
| `groups` | Groups to add the owner to, which takes effect at their next login. Removing the plugin leaves them |

Root runs only pacman and the two commands made from `services` and `groups`. Anything else that
belongs to the whole computer is a file of the package.

## Following the theme

TessOS writes the theme's colors to `~/.config/tessos/palette.conf` at each login and change of
theme: `theme`, `mode` (`dark` or `light`), and then `canvas`, `surface`, `field`, `text`, `muted`,
`border`, `selection`, `accent`, `on_accent`, `emphasis`, `danger`, `success`, `warning`, `syntax`
and `literal` as `#rrggbb`. The lines are `name=value`, so a shell script can read the colors with
`sed`.

A program that can watch a file watches that one, as Neovim does. For any other, the `theme` hook
writes the program's own config from it. The file is replaced and not written in place, so watch its
folder.

## Making one

TessOS's own plugins have their manifest and hooks in `pkg/tess-ID/`, beside the `PKGBUILD`, and a
line in `OFFICIAL` in `crates/plugins/src/lib.rs`, which offers them before they are installed.
`pkg/tess-dev` is an example with hooks, and `pkg/tess-vm` one with an app.

A package from anywhere else needs no change to TessOS: once it is installed, its manifest puts it
in the App Store's list and in `tess-plugins list`, where the owner turns it on.
