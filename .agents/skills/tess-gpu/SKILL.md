---
name: tess-gpu
description: Chooses which graphics card of a computer with two each program uses, per app, for games and by a mode. Use when using or changing anything in crates/gpu, or how an app is put on the integrated or dedicated card.
---

# tess-gpu

What the owner can choose, the command and how offloading works: `docs/gpu/index.md`.

## Modules

- `src/cards.rs`: the cards from `/sys`, their names from `pci.ids`, whether one sleeps and which
  programs have it open.
- `src/config.rs`: `~/.config/tessos/graphics.conf` and the card the choices give an app
  (`Config::choice`: mode, then the app's own, then games).
- `src/lib.rs`: the integrated and dedicated `pair`, the `environment` of each, `prepare` and
  `demanding`.
- `src/x11.rs`: the scale of [X11 programs](../../../docs/desktop/x11.md), which `tess-shell` sets and
  `prepare` puts into the environment of Steam and Java programs.
- `src/main.rs`: the `tess-gpu` command; `run` replaces itself with the program.

## How it connects

Each launcher calls `prepare(&mut command, id, demanding)` on the command of an app before starting
it, with the `.desktop` file's name and `demanding` of its text:

- `tess-search`: `providers/apps.rs`.
- `tess-bar`: `system::spawn_app`, for the dock and the start menu.
- `tess-files`: `apps.rs`, `App::start_in`, for files, shortcuts and the desktop.
- `tess-proton`: `run.rs`, with the id of the app's launcher and whether it is a game.

`tess-settings` shows and changes the choices (`src/graphics.rs`).

## Invariants

- A new way of starting apps calls `prepare`.
- `environment` names the same variables for either card, setting or removing each.
- A computer without a pair is left alone.
- Looking never wakes a card: no `nvidia-smi`, Vulkan or OpenGL here, only `/sys` and `/proc`.

## Changing it

`cargo test -p tess-gpu`; `cargo run -p tess-gpu` shows the cards of this computer and changes
nothing, as does `cargo run -p tess-gpu -- run -- env`. The page runs with
`cargo run -p tess-settings -- --simulate --page graphics`.
