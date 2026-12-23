# The repository

How the TessOS repository is laid out and worked in.

- `crates/<app>/`: one crate per TessOS app, `tess-<app>`, all Rust on g1 (`vendor/g1`, a symlink to
  a local goosestack-1 checkout).
- `assets/logo/`: the TessOS logo as SVG, described in [branding](../branding.md).
- `assets/live-wallpapers/`: the [catalog of video wallpapers](../wallpaper/index.md#the-catalog).
- `crates/installer/`: [`tess-installer`](../installer/index.md).
- `crates/desktop-simulator/`: `cargo run -p desktop-simulator`, a host-side desktop window for
  testing themes, bars, taskbars, windows and widgets live without a VM.
- `pkg/`: the `PKGBUILD` of every TessOS package, described in [packages](../packages/index.md).
- `iso/`: the archiso profile of the live ISO, described in [iso](../iso/index.md).
- `xtask/`: `cargo xtask check`, the check every commit passes, and `repo`, `iso`, `key`, `release` and
  `vm`, which build the packages and the ISO, make the key that signs a release, release the packages
  and boot the ISO.
- `deps.allow`: external crates TessOS adds to its dependency tree.
- `PLAN.md`: the rolling queue of work.
- `AGENTS.md` and `.agents/`: instructions and skills for coding agents. `CLAUDE.md` and `.claude`
  are symlinks to them.
- `.githooks/`: a pre-push hook that stops coding agents from pushing. Enable it once per clone with
  `git config core.hooksPath .githooks`.
- `out/` and `work/`: build output, ISOs and VM disks; ignored by git.
