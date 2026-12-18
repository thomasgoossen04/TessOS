---
name: tess-installer
description: The TessOS installer - partitions a disk, installs Arch with LUKS, btrfs, snapper, GRUB and a minimal Hyprland session from the live system. Use when using or changing anything in crates/installer.
---

# tess-installer

What it does, its options and the reasons for the disk and boot layout: `docs/installer/index.md`.

## Modules

- `src/config.rs`: the owner's choices and the checks on them.
- `src/plan.rs`: the installation as a list of `Step`s (command, file write, symlink), with the
  package, subvolume and service lists. Touches nothing, so it is what the tests check.
- `src/main.rs`: command line, confirmation, password prompts, running the steps and unmounting
  after a failure.
- `files/`: files copied into the installed system.

It reads the live system's `/etc/os-release`, `/etc/systemd/network/`, `/var/lib/iwd/` and the TessOS repository in `/usr/share/tessos/repo/`. It
is packaged by `pkg/tess-installer/PKGBUILD`; add to `depends` there when it runs another program.

## Invariants

- It runs only on the live system (`/run/archiso`); it erases disks.
- Passwords reach commands on stdin only, never in arguments or files.
- UUIDs are chosen before the filesystems are made, so the plan is complete before anything runs.
- Values from the owner go into commands as single arguments and into files only after
  `Config::check` accepts them.
- `/boot` stays inside `@`: snapshot boot entries take the kernel from the snapshot.

## Changing it

Never run it on the development host. `cargo test -p tess-installer`, then `cargo xtask iso` (which
packages it onto the ISO) and `cargo xtask vm`. In the VM's serial shell:

```sh
printf 'passphrase\npassword\n' | tess-installer --disk /dev/vda --user tess --yes \
    --kernel-params 'console=ttyS0,115200 console=tty0'
```

`cargo xtask vm --keep` then boots the installed disk, and the kernel parameters above give a login
on the serial console.

Pitfalls:

- GRUB asks for the passphrase on the serial console, but draws its menu only on the screen.
- A snapshot boot masks `systemd-remount-fs`: the overlay root rejects the btrfs options in fstab.
