# The repository

How the TessOS repository is laid out and worked in.

- `crates/<app>/`: one crate per TessOS app, `tess-<app>`, all Rust on g1.
- `g1/`: goosestack-1, general-purpose Rust building blocks. It is a Cargo workspace of its own, with
  its own `deps.allow`, `xtask`, [docs](../../g1/docs/index.md), `AGENTS.md` and skills, and doesn't
  depend on anything of TessOS.
- `assets/logo/`: the TessOS logo as SVG, described in [branding](../branding.md).
- `assets/live-wallpapers/`: the [catalog of video wallpapers](../wallpaper/index.md#the-catalog).
- `crates/installer/`: [`tess-installer`](../installer/index.md).
- `crates/desktop-simulator/`: `cargo run -p desktop-simulator`, a host-side desktop window for
  testing themes, bars, taskbars, windows and widgets live without a VM.
- `pkg/`: the `PKGBUILD` of every TessOS package, described in [packages](../packages/index.md).
- `crates/creator/`: [`tess-creator`](../creator/index.md), the ISO creator for people without TessOS.
- `.github/`: the workflows that [publish releases](releasing.md) and nightly builds.
- `assets/keys/`: the public half of the key that signs nightly builds.
- `iso/`: the archiso profile of the live ISO, described in [iso](../iso/index.md).
- `xtask/`: `cargo xtask check`, the full check for large edits (g1's too when it changed), and
  `repo`, `iso`, `key`, `release` and `vm`, which build the packages and the ISO, make the keys that
  sign, publish a release and boot the ISO.
- `install_local.sh`: [installs this checkout's packages](../packages/index.md#building) on the system
  it runs on.
- `deps.allow`: external crates TessOS adds to its dependency tree.
- `PLAN.md`: the rolling queue of work.
- `AGENTS.md` and `.agents/`: instructions and skills for coding agents. `CLAUDE.md` and `.claude`
  are symlinks to them.
- `.githooks/`: a pre-push hook that stops coding agents from pushing. Enable it once per clone with
  `git config core.hooksPath .githooks`.
- `out/` and `work/`: build output, ISOs and VM disks; ignored by git.
