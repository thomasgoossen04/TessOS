---
name: tess-ui
description: What the TessOS apps' interfaces share - reading the chosen theme, the password input with dots, and falling back to OpenGL. Use when using or changing anything in crates/ui.
---

# tess-ui

What it offers and why: `docs/ui/index.md`.

## Modules

- `src/theme.rs`: `Appearance`, the installation and personal theme files, including RGB seeds.
- `src/secret.rs`: `Secret`, the password input.
- `src/gpu.rs`: `avoid_broken_vulkan`.

## Invariants

- `Appearance::parse` reads anything `file` writes and never fails: an unknown value is the default.
- `Secret` draws nothing of the password itself.

## Changing it

`cargo test -p tess-ui`; the password input is tested through the installer's wizard
(`cargo test -p tess-installer`) and the greeter. The installer, greeter and desktop setup link this library.
Bump their versions when it changes.
