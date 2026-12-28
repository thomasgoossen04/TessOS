---
name: tess-store
description: The TessOS app store and shared package/update library (Discover, Search, Installed and Updates, shared with tess-settings). Use when using or changing anything in crates/store.
---

# tess-store

What it offers and why: `docs/store/index.md`.

## Modules

- `src/lib.rs`: exports `catalog`, `pacman`, `progress` and `updates_ui` for both `tess-store` and
  `tess-settings`.
- `src/catalog.rs`: `Category` and `FEATURED` curated apps for the Discover page, including optional TessOS apps such as Fiction Writer.
- `src/pacman.rs`: pure `pacman` and `yay` output parsers, update checks (`checkupdates` from
  `pacman-contrib`, `pacman -Qu` with a note when that fails, `yay -Qua`), package validation (`is_valid_pkg_name`), privileged install/remove/
  update helpers (`run_sudo`, `follow_sudo`, `install_aur_with_sudo`, `run_aur_updates`) and simulation data.
- `src/yay.rs`: `yay::run`, how yay runs as the owner without a terminal, shared with `tess-setup`.
  sudo's ticket is per terminal or, without one, per parent process, so yay's own sudo never finds
  one: the password is checked once, then answers each prompt of yay's sudo on stdin, and is never an
  argument or a variable. A refusal closes stdin. Its output goes to files, not pipes.
- `src/snapshots.rs`: the `Listing` of snapshots, which `tess-snapshots report` prints as lines and
  the pages parse, and the `Action`s of the page with the commands they run.
- `src/snapshots_ui.rs`: `SnapshotsView`, the page of both apps.
- `src/bin/tess-snapshots.rs`: the program that runs as root: `report`, `list`, `rollback` and
  `clean`. How it goes back and why: `docs/store/snapshots.md`. `prepare_boot` covers what each boot
  loader starts.
- `src/updates_ui.rs`: shared `render_update_report` and `source_tone` used by both `tess-store`
  and `tess-settings`'s Updates page.
- `src/progress.rs`: `update`, which both apps run with their own way to become root, `simulate`, and
  `Progress`, which reads what pacman prints (`tess_ui::Packages`) and draws how far it is. The lines
  come through a file (`pacman::follow`): a pipe would break, and pacman with it, when the window is
  closed during an update.
- `src/plugins.rs`: installs, removes and switches [plugins](../tess-plugins/SKILL.md), as root through
  what the caller passes; shared with `tess-settings`. The worker sends
  every package that is a plugin's through it, whatever page it came from.
- `src/plugins_ui.rs`: the list of plugins of both apps, which returns the `Action` that was asked for.
- `src/work.rs`: background worker thread handling package queries, searches, installs, removals,
  updates and live theme reloads (`Appearance::load()`).
- `src/view.rs`: `AppStore` `g1::ui::View` (collapsible sidebar, Discover, Plugins, Search, virtualized
  Installed table, Updates, status bar, toasts for successes and the banner that keeps a failure).
- `src/auth.rs`: the password dialog. `pacman::check_password`, which the dialog of `tess-settings`
  uses too, runs off the UI thread before the action is sent to the worker. For a removal it first
  lists what goes (`pacman::removal`, run in the C locale so a refusal can be read).
- `src/main.rs`: CLI (`--simulate`, `--page`) and window setup.

## Invariants

- All `pacman`/`yay` parsers in `src/pacman.rs` take `&str` and are unit-tested without running
  package commands on the host.
- Package names pass `is_valid_pkg_name` and are placed after `--` before invoking `pacman` or
  `yay`.
- `--simulate` never runs `sudo`, `pacman` or `yay`.
- All I/O and package commands run on the background worker thread or one of their own; `render`
  never blocks.
- While the password dialog is open the page behind it reads no keys.
- A button that would be ignored is `.disabled`, never only checked after `clicked()`.

- `tess-snapshots report` runs without a password (`files/sudoers`), so it only reads.
- A rollback never leaves `@` missing: the new root is complete before the exchange, and the kernel
  on the EFI partition always fits the root. The old root is only removed after a restart.

## Changing it

Try a change to `tess-snapshots` in the VM only, with partial encryption and a kernel of another
version: roll back, restart and check `uname -r` against `/usr/lib/modules`.

Run `cargo test -p tess-store` and `cargo test -p tess-settings` (since `tess-settings` links the
shared library). Preview with `cargo run -p tess-store --bin tess-store -- --simulate`, or with `--simulate-failure` for actions that fail. Installed by default via
`PACKAGES` in `crates/installer/src/packages.rs` and packaged by `pkg/tess-store/PKGBUILD`.
