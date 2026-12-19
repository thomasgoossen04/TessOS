---
name: tess-aur
description: The check of AUR packages against lists of compromised ones, run before yay builds. Use when using or changing anything in crates/aur.
---

# tess-aur

What it does and its limits: `docs/aur/index.md`.

## Modules

- `src/main.rs`: the commands, and the switch to the wrapper when run as `aur-makepkg`.
- `src/list.rs`: fetching, parsing and caching the lists.
- `src/makepkg.rs`: finding a package's names, asking, and becoming makepkg.
- `files/aur-lists`: the default list URLs, installed as `/etc/tessos/aur-lists`.

The package `pkg/tess-aur` links `/usr/lib/tessos/aur-makepkg` to the program. The installer
(`crates/installer/src/plan.rs`) writes `/usr/local/bin/yay`, which passes `--makepkg` to yay.

## Invariants

- Nothing of the package runs before the check: names come from the folder and `.SRCINFO`, never
  from sourcing the PKGBUILD.
- Stdout belongs to makepkg, since yay parses it. Ask on `/dev/tty` and report on stderr.
- Wrapper arguments go to makepkg untouched.
- A list that fails to load never removes names already kept.

## Changing it

`cargo test -p tess-aur`. On an installed system, install `out/repo/tess-aur-*.pkg.tar.zst` with
pacman, then `tess-aur check <name>` and `yay -S <name>`.
