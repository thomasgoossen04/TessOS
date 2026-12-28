---
name: tess-setup
description: First-login desktop choices, package selection and installation. Use when using or changing anything in crates/setup.
---

# tess-setup

See [desktop setup](../../../docs/setup/index.md) for the pages, installed files, resume
behavior and simulation. The installer’s `files/hyprland.lua` starts the app as the owner.

- `src/main.rs` chooses simulation, startup or the interactive window, and gives an account outside `wheel`
  the default desktop (`Home::use_defaults`) instead of the wizard.
- `src/reopen.rs` starts the window again at login until setup is complete.
- `src/choices.rs` validates the checkpoint and generates the layout and transaction summary.
- `src/view.rs` draws the pages and the install page, saves edits and polls preview and apply
  jobs.
- The Plugins page and `apply` use [tess-plugins](../tess-plugins/SKILL.md): packages with the others,
  then root's commands, then `enable` before the theme is applied.
- `src/bash.rs` writes the prompt with `tess_ui::prompt` (which holds the allowlist,
  `crates/ui/files/prompts.txt`, the colors and the script) and the guarded startup line. Each preview uses `§foreground:background text`
  with optional terminal color indices and literal `\n` between rows. Keep previews static
  so browsing never executes shell code. The package check compares names to upstream.
  Check color variables and startup behavior when updating `pkg/oh-my-bash/PKGBUILD`.
- `src/system.rs` owns the paths, desktop files (including `bar.conf` and the `[bar]`/`[taskbar]`
  sections of `shell.conf` via `tess-bar`, and `desktop.lua`, keeping the displays block that
  `tess-settings` writes), notes, package resolution (pacman for official
  repositories, `tess-aur check` and `/usr/local/bin/yay` for AUR) and confirmation transaction.
- `src/bin/tess-boot-theme.rs` validates the canonical `Appearance::file()` passed by installation
  and desktop setup. It writes `/etc/tessos/boot-theme.conf`, renders the Plymouth theme in
  `files/` and rebuilds the initramfs. Keep all output paths fixed.
- `src/bin/tess-unlock.rs` is the g1-boot prompt for partial encryption. The mkinitcpio hooks in
  `files/tess-unlock.*` ship in the setup package. Keep XKB data and libxkbcommon in the image.
  Pass the masked field only to cryptsetup on stdin. The following encrypt hook handles Esc and
  errors. Test retries, keyboard layout and console fallback on a fresh VM install.
- `src/bin/tess-boot.rs` signs the boot files of systems that start with systemd-boot, puts the keys into
  the firmware and gives the TPM the disk's key: `docs/setup/boot.md`. It does nothing without
  `/etc/tessos/boot.conf`, which the installer writes. `tess-snapshots` calls `build --root --to` in a
  rollback, and `tess-settings` reads `report`. Its other files are `files/tess-boot-*` and the
  `tess-snapshots.*` initramfs hook, which asks for a snapshot.
- In `tess-unlock.hook`, `tess_measure leave-initrd` has to run after every way out of `tess_open`, and
  before anything that can start a shell or mount the root. Otherwise the TPM gives the disk's key
  to whoever puts another system on the disk. The phase names match `--phases` in `tess-boot.rs`.
- In Windows, use `Appearance::titlebar_preview` for the floating sample. Keep the sample terminal in the desktop theme when the bar has its own preset.
- The desktop theme of other programs comes from `tess-ui`, applied at `--startup` and on apply.
- The wallpaper is a `tess_wallpaper::Config` that setup saves, and `--startup` starts its service.
  Revisiting setup leaves the config alone when the choice is as before (`Home::wallpaper`).
- `Choices::oled` holds only presets picked in this run and is emptied once applied
  (`Home::protect`), so revisiting setup leaves what the owner changed in Settings.
- `tess_bar::ensure_desktop_icons` puts the icons on the desktop unless `shell.conf` has them.
- `build.rs` makes embedded previews from `assets/wallpapers`. Keep their slugs aligned with
  the Arch package and theme presets.

`pkg/tess-setup/tess-setup.install` updates the installer's `tessos-esp` hook on installed systems.
The package ships `crates/installer/files/tessos-esp` under `/usr/lib/tessos`, and `post_upgrade`
replaces a hook only when its sha256 is that of an earlier version. A change of the script adds the
previous sum to that list; the tests in `tess-boot.rs` say which. It must not fail the update, and
changes nothing on the EFI partition.

Privileged commands write their output to `~/.local/state/tessos/setup.log`, which the app follows.
Keep it a file: with a pipe, closing the window would kill pacman mid-transaction. Only sudo's
prompt comes through the pipe on stderr. AUR packages go through `tess_store::yay::run`, which the
store shares.

The installer's `files/hyprland.lua` makes the window full screen by its title, so a change of
title changes that rule too. For the same reason the title is not translated.

What the owner reads is wrapped for translation. The notes (`setup.md`, from `Choices::summary`) and
the log stay English, so `view.rs` has its own translated lines for the review page, and pick cards
have English ids.

Simulation has no Home. Keep network and system work off the UI
thread. Validate persisted values before indexing lists or building commands. Give pacman and yay
individual package names after `--`. Preview the transaction with pacman (and `tess-aur check` plus
`/usr/local/bin/yay -Si --aur` for AUR packages) and recheck the resolved list before applying it
with default answers. Block AUR packages flagged by `tess-aur check` so they are reviewed manually.
The secret `TextField` belongs to the view alone. Clear it on cancellation or submission. Pass its
value only through sudo’s stdin pipe on password prompts. Keep it out of arguments, environment,
saved choices, notes and errors.
Write completion only after a successful transaction. Preserve previous setup files when
changing the checkpoint schema and keep the layout and browser index order stable.

Run `cargo test -p tess-setup` and `cargo run -p tess-setup -- --simulate` on the host. Build
with `cargo xtask iso`. Test real application and resume in the installed VM. For an app
update install the matching `out/repo/tess-setup-*.pkg.tar.zst` with pacman there.
