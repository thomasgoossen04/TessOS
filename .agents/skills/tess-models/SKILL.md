---
name: tess-models
description: The shared AI model store - adding and linking models, and moving the store to another drive. Use when using or changing anything in crates/models.
---

# tess-models

What it does and its commands: `docs/models/index.md`.

## Modules

- `src/main.rs`: the command line and the paths.
- `src/store.rs`: listing, adding and linking models.
- `src/drive.rs`: moving the store, restoring it and attaching it at boot.
- `files/tess-models.service`: runs `tess-models mount` at boot.

The installer creates the `@models` subvolume and the folders in it and writes `/etc/environment`
(`crates/installer/src/plan.rs`). The package is `pkg/tess-models/PKGBUILD`.

## Invariants

- Apps and settings know only `/var/lib/tessos/models`; a move never changes that path.
- State that must survive a rollback lives in the store's subvolume, never in `/etc`.
- Nothing is removed until a complete copy is where the next boot looks for it. The store can be
  written during the copy, so after unmounting, `catch_up` compares the copy with the original,
  reached from the top of its drive. A read-only remount would not do: `/srv/tessos` is a second
  mount of the store.
- Names beginning with a dot belong to the store: `.location`, `.moved` and partial copies.
- Store subfolders can't be renamed across to other subvolumes or drives: copy, then remove.

## Changing it

`cargo test -p tess-models`; the move tests stand in for mounts with symlinks, so real mounting is
tried only in the VM. Build with `cargo xtask iso`. On an installed system, install
`out/repo/tess-models-*.pkg.tar.zst` with pacman.
