---
name: tess-proton
description: The plugin for Windows apps and games - installs and runs .exe and .msi files with Proton through umu-launcher, each app in a prefix of its own. Use when using or changing anything in crates/proton or pkg/tess-proton.
---

# tess-proton

What it offers, its files and why it works this way: `docs/proton/index.md`. It is a
[plugin](../tess-plugins/SKILL.md): its manifest is in `pkg/tess-proton`.

## Modules

- `src/apps.rs`: `App` and its `app.conf`, and `Library`, the folders of the apps and their
  launchers.
- `src/find.rs`: the programs an app could start (a reader of `.lnk` files, and a scan), and what
  file names say: the app's name, whether it is an installer, whether it is a game.
- `src/icon.rs`: takes the icon out of a program with `wrestool` and `icotool`.
- `src/run.rs`: the `umu-run` commands (`Task`), the Protons there are, the log, and the processes
  of a prefix. `run` puts a program on its graphics card ([`tess_gpu`](../tess-gpu/SKILL.md)),
  under the id of its launcher.
- `src/dpi.rs`: the scale in the registry of a prefix, written while nothing runs in it.
- `src/work.rs`: what the window does on a thread, made of the above.
- `src/view.rs`: `Windows`, the window. Without a library it is a simulation.
- `src/main.rs`: the options. `--launch`, or a file that is an app already, starts it without a
  window. One that fails becomes the window through `--failed`.

## Invariants

- Everything a Windows program wrote (shortcuts, names, icons) is untrusted: readers check every
  bound, paths can't leave the prefix through `..`, and values are put on one line in files.
- An id passes `valid_id` before it is part of a path that is deleted.
- `dosdevices/z:` in a prefix is a link to `/`. Never follow links when walking or deleting one.
- `GAMEID` is `umu-ID`: the windows are then of class `steam_app_ID`, by which the dock finds the
  icon. umu also makes a `SteamGameId` of it, which `tess-strata` takes for a game, so everything
  but games gets `TESSOS_NO_GAME`.
- A game loses the variables with which [`tess-vm`](../tess-vm/SKILL.md) hides a card from the session.
- Whether an app runs is read from `WINEPREFIX` in `/proc`, so it also counts what was started
  elsewhere. Proton waits for the other programs of a prefix to end, unless `PROTON_VERB` is `run`.
- umu puts downloaded Protons in `~/.local/share/Steam/compatibilitytools.d` or
  `~/.local/share/umu/compatibilitytools`.
- An installer's exit code says nothing, since many report success as an error. What counts is
  whether a program is there.

## Changing it

`cargo test -p tess-proton` and `cargo run -p tess-proton -- --simulate`. Run Windows programs for
real in the VM or on an installed system; games need a graphics card there (`cargo xtask vm --gpu`).
