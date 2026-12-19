---
name: tess-setup
description: First-login desktop choices, application advice and installation. Use when using or changing anything in crates/setup.
---

# tess-setup

See [desktop setup](../../../docs/setup/index.md) for the pages, installed files, resume
behavior and simulation. The installer’s `files/hyprland.lua` starts the app as the owner.

- `src/main.rs` chooses simulation, startup or the interactive window.
- `src/reopen.rs` starts the window again at login until setup is complete.
- `src/choices.rs` validates the checkpoint and generates the layout and transaction summary.
- `src/model.rs` follows the local model's download, which `tess-strata@<owner>` does, for the
  step before the pages. That step is outside `PAGES`, whose indices the checkpoint holds.
- `src/view.rs` draws the pages and the install page, saves edits and polls chat, preview and apply
  jobs.
- `src/bash.rs` reads the Oh My Bash allowlist from `files/prompts.txt` and generates the
  prompt colors and guarded startup line. Each preview uses `§foreground:background text`
  with optional terminal color indices and literal `\n` between rows. Keep previews static
  so browsing never executes shell code. The package check compares names to upstream.
  Check color variables and startup behavior when updating `pkg/oh-my-bash/PKGBUILD`.
- `src/chat.rs` uses the agent’s Strata config for advice. Suggestions require selection.
- `src/system.rs` owns the paths, desktop files, notes and confirmation transaction.
- `src/bin/tess-boot-theme.rs` renders the Plymouth theme in `files/` with the SVG logo and
  rebuilds the initramfs. Both installation and desktop setup pass a canonical `Appearance::file()`
  as one argument. Keep all output paths fixed and render only the parsed theme. Test real boots in the VM.
- In Windows, use `Appearance::titlebar_preview` for the floating sample. Keep the sample terminal in the desktop theme when the bar has its own preset.
- The desktop theme of other programs comes from `tess-ui`, applied at `--startup` and on apply.
- `build.rs` makes embedded previews from `assets/wallpapers`. Keep their slugs aligned with
  the Arch package and theme presets.

Privileged commands write their output to `~/.local/state/tessos/setup.log`, which the app follows.
Keep it a file: with a pipe, closing the window would kill pacman mid-transaction. Only sudo's
prompt comes through the pipe on stderr.

The installer's `files/hyprland.lua` makes the window full screen by its title, so a change of
title changes that rule too.

Simulation has no Home and uses sample answers. Keep network and system work off the UI
thread. Validate persisted values before indexing lists or building commands. Give pacman
individual package names after `--`. Preview the transaction with pacman and recheck the
resolved list before applying it with default answers. The masked `Secret` belongs to the
view alone. Clear it on cancellation or submission. Pass its value only through sudo’s stdin
pipe on the first password prompt for each command. Keep it out of arguments, environment,
saved choices, notes, errors and model input.
Write completion only after a successful transaction. Preserve previous setup files when
changing the checkpoint schema and keep the layout and browser index order stable.

Run `cargo test -p tess-setup` and `cargo run -p tess-setup -- --simulate` on the host. Build
with `cargo xtask iso`. Test real application and resume in the installed VM. For an app
update install the matching `out/repo/tess-setup-*.pkg.tar.zst` with pacman there.
