---
name: tess-cli
description: The tess command - forks TessOS apps, rebuilds them and keeps the owner's changes through updates. Use when using or changing anything in crates/cli.
---

# tess-cli

The binary is `tess`. Commands and how forks work: [the docs](../../../docs/cli/index.md).

## Modules

- `src/main.rs`: the commands. It runs `pacman`, `makepkg`, `sudo` and `tess-agent`, and reads and
  writes `~/.config/tessos/fork.conf` (`ai=on` or `ai=off`).
- `src/source.rs`: the owner's git repository: importing a release, rebasing, resolving, resetting.
- `src/apps.rs`: which packages are apps, which are forked, and the forked package's recipe.

## Invariants

- No package of the TessOS repository has an epoch: an epoch is what marks a fork.
- A step that fails leaves the installed fork as it is; packages change only through pacman.
- No edit of the owner's is lost: it is committed before any step that moves the branch, and
  `reset` keeps `refs/tess/before-reset`.
- An app's folders are `crates/<app>`, `pkg/tess-<app>` and `plugins/<app>`, and its `PKGBUILD`
  builds from the checkout it is in. A new app keeps to this to be forkable.

## Changing it

`cargo test -p tess-cli` runs the git steps in temporary folders. On a development host run no
command of `tess` but `--help`; try the rest in the VM, as the docs describe. On an installed
system, `tess fork cli` builds a changed `tess`.

The source a system gets is `pkg/tess-source`, and releases are `cargo xtask release`
(`xtask/src/release.rs`), which the owner starts on GitHub (`docs/repo/releasing.md`).
