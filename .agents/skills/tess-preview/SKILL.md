---
name: tess-preview
description: Shows files of many kinds in a window (pictures, HTML, Markdown, 3D models, PDF, Office, fonts, archives) and makes the previews of the file browser from what is in the files. Use when using or changing anything in crates/preview, how a kind of file is shown or what its icon in Files looks like.
---

# tess-preview

What it shows and why: `docs/preview/index.md`.

## Modules

The library (`tess_preview`) is what `tess-files` and `tess-code` use too.

- `src/kind.rs`: `Kind`, by name (`of`), by how a file starts (`sniff`), or both (`read`).
- `src/content.rs`: `load` reads a page of a file into a `Preview`: a `Content` (frames, a document, lines or a
  scene), the number of pages and a line about it.
- `src/pages.rs`: files as documents of g1-doc: tables, notebooks, books, sound, the lists of archives.
- `src/office.rs`: Word, Excel, PowerPoint and LibreOffice as HTML. `src/xml.rs`: the reader for their XML.
- `src/picture.rs`: pixels from `magick`, `ffmpeg` and `pdftoppm`, read as netpbm, and `fit`, which shrinks them.
- `src/tools.rs`: `run`, which every program is started with, and files out of archives with `bsdtar`.
- `src/thumb.rs`: `make` draws the preview for the file browser, `command` is how that asks for it.
- `src/model/`: `scene.rs` reads models, `draw.rs` draws them on the processor, `stage.rs` is a model to turn in a
  window. The models of [`tess-code`](../tess-code/SKILL.md) are these.
  `scene::read_with` takes a reader for the model and all local resources so Code can supply Git blobs.
- `src/main.rs`: the command line. `src/view.rs`: `Viewer`, the window.

## Invariants

- `render` never reads a file or waits for a program. `Viewer::read` loads on a thread, and an answer that isn't for
  the last thing asked for is dropped.
- Files are hostile. Every program goes through `tools::run`, which limits its time and output, and gets the file as its
  input, or as an absolute path or `file:` address where it needs one, so that a name is never an option.
  ImageMagick is always told the format, or a file could be run as one of its scripts.
- Nothing is unpacked to the disk, loaded from the network or run.
- `--thumbnail` prints only the pixels, and nothing when it fails. It uses `SoftwareRenderer`, so it doesn't wake a
  graphics card.
- Thumbnails don't depend on the theme, since `tess-files` keeps them by file, size and time.
- The file browser decides which files get none, such as those with secrets: `maker` in
  `crates/files/src/thumbs.rs`.

## Changing it

- `cargo test -p tess-preview`. The tests of the window run without a display. Those that need `magick` or `bsdtar` pass
  without doing anything where they are missing.
- `cargo run -p tess-preview -- <files>` opens the window. A thumbnail as a picture to look at:

  ```sh
  tess-preview --thumbnail 224 -- FILE | magick -size 224x224 -depth 8 rgba:- out.png
  ```
- A debug build of `tess-files` runs the `tess-preview` beside it in `target/debug`, so build both. Previews that
  were made before are in `~/.cache/tessos/thumbnails`; a change of how they look needs a new `LOOKS` in `thumbs.rs`
  of `tess-files`.
- What opens in it by default is in `crates/files/files/hyprland-mimeapps.list`. `other` in `view.rs` decides which
  other app has a button, which must never start this one again.
- A new kind of file goes into `KINDS`, `load`, `make`, `label` and the table in the docs. Add its type to
  `files/tess-preview.desktop`, and a program or library it needs to `pkg/tess-preview/PKGBUILD`. Web pages and
  archives are left out of the `.desktop` file so that it never becomes the default for them.
- g1-uic zooms the interface: sizes in the view are smaller than the window's, and `Cx::scale` has both.
- How long a model takes to draw:
  `TESS_PREVIEW_MODEL=FILE cargo test --release -p tess-preview how_long -- --ignored --nocapture`
