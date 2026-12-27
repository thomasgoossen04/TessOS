---
name: build-and-test
description: How to build, test and check TessOS - the checks that fit a change, when the heavy full cargo xtask check is worth it, testing everything distro-level in a QEMU VM and never on the host, and how visual work is verified. Use before building or testing a change and before every commit.
---

# Build, test, check

Requires Rust 1.100 or newer (edition 2024; `rust-version` in the workspace `Cargo.toml`). Repo
tooling runs through `cargo xtask`, a plain Rust tool in `xtask/` (alias in `.cargo/config.toml`).

| Command | What it does |
|---------|--------------|
| `cargo xtask check` | The full check, only for large edits (see below): `cargo fmt --check` (TessOS's own crates), clippy with `-D warnings`, `cargo test` (all `--workspace --all-features`), the dependency audit, the version check, the skill check, and g1's own full check when `g1/` changed since the last push |
| `cargo xtask deps` | Only the dependency audit: every external crate is in `deps.allow` or g1's; members take dependencies only as `{ workspace = true }` |
| `cargo xtask versions` | Only the version check (see `versioning`) |
| `cargo xtask skills` | Only the skill check: every `tess-<app>` has `.agents/skills/tess-<app>/SKILL.md` and `docs/<app>/index.md` |

| `cargo xtask repo [--clean]` | Builds stale packages in `pkg/` into `out/repo/`, signed with the checkout's development key (`--clean` rebuilds all; see `docs/packages/index.md`) |
| `./install_local.sh [--all] [<package>...]` | Builds the installed packages (or the named ones) that changed, or with `--all` every one, with `cargo xtask local` and installs them on this computer; only the human runs it |
| `cargo xtask dev [--pkg <name>...] [--clean] [--port <port>] [--no-build]` | Rebuilds stale (or named) packages into `out/repo/` and serves them over HTTP for the VM to update with `sudo pacman -Syu` |
| `cargo xtask iso` | Builds that repository and the ISO into `out/` and removes all but the last two dates' ISOs there; no root needed |
| `cargo xtask iso --thin` | The same, and the thin ISO in `out/thin/` for `tess-creator` (see `docs/creator/index.md`) |
| `cargo xtask iso --release` | The ISO for other people, signed with the release key; only the human runs it |
| `cargo xtask key [--nightly]` | Makes the release or nightly key, once; only the human runs it (see `docs/repo/releasing.md`) |
| `cargo xtask release [--nightly]` | Publishes a release or a nightly build; for the workflows on GitHub and the human (see `docs/repo/releasing.md`) |
| `cargo xtask vm --gpu [--fresh]` | The same with the host's NVIDIA card passed through (see `docs/iso/index.md`); for the human to run |
| `cargo xtask vm [--fresh]` | Boots QEMU from the kept disk (or ISO when empty / `--fresh`), with the serial console on the terminal (see `docs/iso/index.md`) |

Run `cargo fmt` to fix formatting; g1 is formatted from its own folder. Plain `cargo build` and
`cargo test -p tess-<app>` work as usual while you iterate. TessOS targets x86_64 Linux
only, except for `tess-creator`, which also runs on Windows and macOS.

In `g1/` the same commands are g1's own: `cargo xtask check --quick` there checks g1 for this machine,
and the full check also type-checks it for Windows, macOS and the browser (`cargo g1 skill
build-and-test`).

## What to check before a commit

The full check builds and tests everything and is heavy on the owner's computer. Run only what the
change can break:

| Change | Run |
|--------|-----|
| Docs, skills, `PLAN.md` | Nothing; `cargo xtask skills` when an app or skill was added, renamed or removed |
| One or a few crates | `cargo fmt --check`, `cargo xtask versions`, and `cargo clippy -p <crate> --all-targets --all-features -- -D warnings` and `cargo test -p <crate> --all-features` for each changed crate |
| The API or behaviour of a crate that others use, such as `tess-ui` | The same, also for the crates that use what changed |
| Dependencies | The row that fits, and `cargo xtask deps` |
| A small change in `g1/` | g1's own related checks (`cargo g1 skill build-and-test`), and the tests of an app that uses what changed |
| A large edit: mainly to g1, or across much of the workspace | `cargo xtask check`, once, before the last commit |

Don't run the full check to be safe, and don't rebuild it out of its parts. When a small change seems
to need it, ask the human. Say in your report what you ran.

## The host is not the test machine

The development host is the owner's daily Arch install. Never install packages on it, change its
system config, write to its disks or bootloader, or run TessOS's installer or setup on it. Anything
that touches a system (installing, partitioning, pacman, systemd units, snapshots, Hyprland config)
runs inside the QEMU VM. Building the ISO needs no root.

The host has QEMU with KVM and OVMF (UEFI). The VM always boots with UEFI, since TessOS only supports
UEFI. Build output, ISOs and VM disks go under `out/` and `work/` (ignored by git), never elsewhere
in the repo.

## Tests

- Unit tests: `#[cfg(test)] mod tests` at the bottom of the file they test.
- Rust code blocks in doc comments are doc tests and run with `cargo test`.
- Anything that would change a real system is written so its plan can be tested without applying it
  (build the list of commands or files, test the list), and is applied for real only in the VM.
- Tests are deterministic and quick, and leave nothing behind: temporary files go under
  `std::env::temp_dir()` in a directory unique to the test, and are removed.

## Visual output

Never take screenshots or capture the screen. Verify what you can with tests and the check, finish
the task, and then ask the human to look: say what to run and what they should see.
