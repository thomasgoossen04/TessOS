---
name: tess-creator
description: The ISO creator for Linux, Windows and macOS - makes the TessOS ISO of a release from a thin ISO and Arch's packages, in a window on Linux and headless everywhere. Use when using or changing anything in crates/creator, thin ISOs or the parts list.
---

# tess-creator

What it offers, the thin ISO and what it trusts: `docs/creator/index.md`. How releases are made:
`docs/repo/releasing.md`.

## Modules

- `src/main.rs`: the options, and whether to open a window.
- `src/headless.rs`: the terminal: asking for a release, and the progress line.
- `src/view.rs`: the window, only on Linux.
- `src/releases.rs`: the releases on GitHub or in a folder, the keys, and the `Plan` of an ISO with
  the addresses of each package.
- `src/make.rs`: carries out a `Plan`: downloads, resuming, checksums.
- `src/manifest.rs`: the parts list. `xtask/src/thin.rs` includes this file to write it, so it uses only
  std.
- `src/signature.rs`: checks a detached OpenPGP signature of an Ed25519 key.
- `src/net.rs`: g1's HTTP client over rustls, with the root certificates in `roots/roots.pem`.

## Invariants

- It runs on Linux, Windows and macOS without anything installed: no other programs, no paths of one
  system, and what is only for Linux (`tess-ui`, `view.rs`) behind `target_os`.
- Nothing from the network is used before its checksum was compared, and a list not before its signature.
- The ISO gets its name only when all of it was read back and is right.
- People keep old copies of the program. A change of the parts list that they can't read needs another
  number in `HEADER`, which makes them ask for a newer creator.
- A nightly build is offered only with the signature of its parts list, which `xtask` uploads last.

## Changing it

`cargo test -p tess-creator`. For the other systems:
`cargo clippy -p tess-creator --target x86_64-pc-windows-msvc`, and the same with
`aarch64-apple-darwin`; they need only `rustup target add`.

To make a real ISO without a release, `cargo xtask iso --thin` writes one to `out/thin`, signed with the
development key:

    cargo run --release -p tess-creator -- --folder out/thin --key out/repo/tessos-dev.gpg -o /tmp

It has to equal the ISO in `out/` (`cmp`). The archiso profile, `xtask/src/iso.rs` and `thin.rs` make the
other half.
