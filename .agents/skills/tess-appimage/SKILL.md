---
name: tess-appimage
description: Opens AppImage files - runs them once, always, or adds them to the owner's apps with a launcher and icon. Use when using or changing anything in crates/appimage.
---

# tess-appimage

What it offers, its files and why it works this way: `docs/appimage/index.md`.

## Modules

- `src/bundle.rs`: `read` takes the name, version, `.desktop` file and icon out of an AppImage
  without running it.
- `src/library.rs`: `Library`, the added apps with their launchers and icons, and the list of files
  that start without a question.
- `src/run.rs`: `start` runs a file and watches its first seconds.
- `src/view.rs`: `AppImages`, the window: the question about a file, and the list. Without a library
  it is a simulation.
- `src/main.rs`: the options. An added or trusted file starts without a window, unless it fails.

## How it connects

- [`tess-files`](../tess-files/SKILL.md) opens `.AppImage` files with it through the MIME types in
  `hyprland-mimeapps.list`, and its package depends on this one.
- `hyprland.lua` of `tess-installer` floats the window by its title, `Open AppImage`.

## Invariants

- Nothing of a file runs before the owner chose to run or add it. Never use `--appimage-extract` or
  another option of the AppImage itself.
- Everything inside is untrusted: unpacked links can't lead out of the scratch folder (`inside`),
  values are put on one line, an id passes `id_of` before it is part of a path, and pictures reach
  ImageMagick through a pipe with their format named.
- `remove` deletes a file only when `owns` says it is in `~/Applications`, as a launcher can be edited.
- Added files have no version in their name; Electron's updater keeps the name only then.
- AppImages need `fusermount`, and older ones `libfuse.so.2`; both come with `fuse2`.

## Changing it

`cargo test -p tess-appimage`, and `cargo run -p tess-appimage -- --simulate` for the list or
`-- --simulate x.AppImage` for the question. A real AppImage is run in the VM.
