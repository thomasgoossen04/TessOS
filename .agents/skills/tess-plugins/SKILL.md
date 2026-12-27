---
name: tess-plugins
description: Plugins, the optional parts of TessOS that are packages with a manifest and hooks, and the development plugin with Neovim. Use when using or changing anything in crates/plugins or pkg/tess-dev, or when making a plugin.
---

# tess-plugins

What a plugin is, its files, the manifest's keys and the palette: `docs/plugins/index.md`. The
Syncthing plugin: `docs/plugins/syncthing.md`. The Tailscale plugin:
`docs/plugins/tailscale.md`. The
development plugin: `docs/plugins/dev.md`, and its editor: `docs/plugins/nvim.md`.

## Modules

- `src/lib.rs`: `Plugin`, its manifest, `all` (`OFFICIAL` and the ones installed packages bring) and
  the commands root runs (`after_install`, `before_remove`).
- `src/fresh.rs`: `fresh`, a command for root that refreshes the package list of `tessos` before it
  installs ([why](../../../docs/packages/index.md#releasing)). `tess-setup` and `tess-store` use it too.
- `src/graphics.rs`: the 32-bit drivers of the cards in sysfs, for plugins with `graphics32`.
- `src/owner.rs`: `Owner`, the plugins one owner has on (`~/.config/tessos/plugins.conf`) and
  running their hooks.
- `src/main.rs`: the `tess-plugins` command.

The library is used by `tess-setup` (its Plugins page and `apply`) and `tess-store` (its Plugins
page; `src/plugins.rs` there also catches a plugin's package removed from another page).
`tess-settings` shares that page, and shows the page a manifest names in `settings` while the plugin
is installed. `tess-ui`
writes `palette.conf` and runs `tess-plugins theme`, and the lock screen of `tess-shell` runs
`tess-plugins lock`. The installer's `files/hyprland.lua` loads each
plugin's `hyprland.lua`, and the lock screen adds its `hyprlock.conf`.

## Invariants

- Everything from a manifest or `plugins.conf` that ends up in a command or path passes `word`.
- Install what `Plugin::packages` returns in one pacman command, never `package` alone: the drivers
  have to be there when pacman looks for one.
- Everything that installs a TessOS package goes through `fresh`, or it can fail with a checksum error.
- Root runs only what `after_install` and `before_remove` return. Hooks run as the owner.
- The order is: package, root's commands, `enable`. Removing is the reverse, so that `disable` still
  has its files.
- `enable` can run twice, and neither hook deletes what the owner made.
- Every `pkg/*/plugin.conf` is in `OFFICIAL`; a test compares them.

## Making a plugin

1. `pkg/tess-<id>/` with `PKGBUILD`, `plugin.conf` and the hooks it needs, installed into
   `/usr/share/tessos/plugins/<id>`. Depend on `tess-plugins`.
2. A line in `OFFICIAL`, a page in `docs/plugins/` (or the app's own docs) and a row in
   `docs/packages/index.md`.
3. A program of its own is an app: see `new-app`. It is not in the installer's `PACKAGES`.

## The development plugin

`pkg/tess-dev` depends on [`tess-code`](../tess-code/SKILL.md) and sets up Neovim.
`pkg/tess-dev/init.lua` is copied to the owner's home and starts `config/lua/tessos/init.lua`. Its
modules are under `tessos.` so that they never shadow the owner's `config.*` and `plugins.*`, and
`options`, `keymaps` and `autocmds` load on LazyVim's `…Defaults` events, before the owner's.

Try a change with a home of its own, on any machine with Neovim:

```sh
export HOME=$(mktemp -d) PLUGIN=$PWD/pkg/tess-dev
"$PLUGIN/enable" && TESSOS_NVIM=$PLUGIN/config nvim
```

Raise `pkgver` in its `PKGBUILD` with each change. After testing newer editor plugins, copy
`~/.local/state/nvim/lazy-lock.json` over `config/lazy-lock.json`.

## Changing it

`cargo test -p tess-plugins -p tess-setup -p tess-store`. The tests run hooks in a temporary home.
Install and remove plugins only in the VM.
