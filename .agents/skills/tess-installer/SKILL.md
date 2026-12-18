---
name: tess-installer
description: The TessOS installer and its graphical setup wizard - partitions a disk, installs Arch with LUKS, btrfs, snapper, GRUB and a minimal Hyprland session from the live system. Use when using or changing anything in crates/installer.
---

# tess-installer

What it does, its options and the reasons for the disk and boot layout: `docs/installer/index.md`.

## Modules

- `src/config.rs`: the owner's choices and the checks on them.
- `src/plan.rs`: the installation as a list of `Step`s (command, file write, symlink), with the
  package, subvolume and service lists. Touches nothing, so it is what the tests check.
- `src/gpu.rs`: restarts the wizard without Vulkan drivers where none starts, so g1 uses OpenGL.
- `src/install.rs`: runs the steps, to the terminal or as `Progress` messages, and unmounts after a
  failure.
- `src/machine.rs`: `Machine`, the live system or made-up hardware (`--simulate`): disks, GPUs, Wi-Fi,
  keyboard layout, installing, restarting.
- `src/main.rs`: command line, confirmation and password prompts.
- `src/wizard/`: the graphical wizard on g1-uic. `mod.rs` holds the choices, page order, what blocks
  Next and the background threads; `packages.rs` reads pacman's lines for the progress bar; `pages.rs` draws; `tests.rs` drives it without a window.
- `files/`: files copied into the installed system.

The live system's session that opens the wizard is `iso/airootfs/etc/tessos/setup-session.lua`,
started by `iso/airootfs/etc/profile.d/zz-tessos-setup.sh`. Its terminal, for the wizard's menu and
`SUPER+Return`, is `iso/airootfs/usr/local/bin/tess-terminal`.

It reads the live system's `/etc/os-release`, `/etc/systemd/network/`, `/var/lib/iwd/` and the TessOS repository in `/usr/share/tessos/repo/`. It
is packaged by `pkg/tess-installer/PKGBUILD`; add to `depends` there when it runs another program.

## Invariants

- It installs only on the live system (`/run/archiso`); it erases disks.
- The wizard reads and changes hardware only through `Machine`, so `--simulate` changes nothing.
- Passwords reach commands on stdin only, never in arguments or files.
- UUIDs are chosen before the filesystems are made, so the plan is complete before anything runs.
- Values from the owner go into commands as single arguments and into files only after
  `Config::check` accepts them.
- `/boot` stays inside `@`: snapshot boot entries take the kernel from the snapshot.

## Changing it

On the development host run it only as `cargo run -p tess-installer -- --simulate` (add
`--simulate-failure` for the failure page). `cargo test -p tess-installer`, then `cargo xtask iso` (which
packages it onto the ISO) and `cargo xtask vm`. In the VM's serial shell:

```sh
printf 'passphrase\npassword\n' | tess-installer --disk /dev/vda --user tess --yes \
    --kernel-params 'console=ttyS0,115200 console=tty0'
```

`cargo xtask vm --keep` then boots the installed disk, and the kernel parameters above give a login
on the serial console.

Pitfalls:

- g1 has no password input: `wizard/secret.rs` keeps the password in a text input drawn in no
  colour and draws dots, cursor and selection over it. A click places the cursor by the widths of
  the hidden letters, so it can land a character or two beside the dot clicked.
- The disk page types with a US layout (`typing_keyboard`), as GRUB does.
- GRUB asks for the passphrase on the serial console, but draws its menu only on the screen.
- A snapshot boot masks `systemd-remount-fs`: the overlay root rejects the btrfs options in fstab.
