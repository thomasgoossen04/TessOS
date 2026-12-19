---
name: tess-installer
description: The TessOS installer and its graphical setup wizard - partitions a disk, installs Arch with LUKS, btrfs, snapper, GRUB and a minimal Hyprland session from the live system. Use when using or changing anything in crates/installer.
---

# tess-installer

What it does, its options and the reasons for the disk and boot layout: `docs/installer/index.md`.

## Modules

- `src/config.rs`: the owner's choices and the checks on them.
- `src/plan.rs`: the installation as a list of `Step`s (command, file write, symlink), with the
  subvolume and service lists. Touches nothing, so it is what the tests check.
- `src/packages.rs` lists the base packages, local runtime and GPU drivers. `xtask/src/iso.rs`
  compiles this module too so the ISO includes every option and its dependencies.
- `src/boot.rs`: Plymouth configuration, the kernel copy on the EFI partition and the GRUB
  menu. Run [tess-boot-theme](../tess-setup/SKILL.md) in the target after installing the EFI hook.
- `src/install.rs`: runs the steps, to the terminal or as `Progress` messages, and unmounts after a
  failure.
- `src/machine.rs`: `Machine`, the live system or made-up hardware (`--simulate`): disks, GPUs, Wi-Fi,
  keyboard layout, testing Strata, installing, restarting.
- `src/main.rs`: command line, confirmation and password prompts.
- `src/wizard/`: the graphical wizard on g1-uic. `mod.rs` holds the choices, page order, what blocks
  Next and the background threads; `pages.rs` draws, with `tess-ui`'s `Packages` behind the progress bar; `tests.rs` drives it without a window.
- `files/`: files copied into the installed system. The desktop `hyprland.lua` starts
  `tess-setup --startup` as the owner and loads the per-user desktop rules.

The live system's session that opens the wizard is `iso/airootfs/etc/tessos/setup-session.lua`,
started by `iso/airootfs/etc/profile.d/zz-tessos-setup.sh`. Its terminal, for the wizard's menu and
`SUPER+Return`, is `iso/airootfs/usr/local/bin/tess-terminal`.

Installation works offline. Keep `pacstrap -C /etc/tessos/install.conf` pointed at the ISO repositories
and leave Arch updates to the installed system. See [the ISO](../../../docs/iso/index.md).

It reads the live system's `/etc/os-release`, `/etc/systemd/network/`, `/var/lib/iwd/` and the TessOS repository in `/usr/share/tessos/repo/`. It
is packaged by `pkg/tess-installer/PKGBUILD`; add to `depends` there when it runs another program.

## Invariants

- It installs only on the live system (`/run/archiso`); it erases disks.
- `tess_strata` owns the local model: its list, `/etc/tessos/strata.conf` and the service, which
  downloads on the installed system, never during installation.
- `tess_agent::Strata` owns the installed `/etc/tessos/ai.conf` format and the connection test.
  Keep server calls off the UI thread, bind results to the tested address and model, and skip
  the settings file when the owner chooses Decide later.
- The wizard reads and changes hardware only through `Machine`, so `--simulate` changes nothing.
- Passwords reach commands on stdin only, never in arguments or files.
- UUIDs are chosen before the filesystems are made, so the plan is complete before anything runs.
- Values from the owner go into commands as single arguments and into files only after
  `Config::check` accepts them.
- `/boot` stays inside `@`: snapshot boot entries take the kernel from the snapshot.
- The initramfs is copied to the unencrypted EFI partition: nothing secret may go into it.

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

- The password input and the OpenGL fallback are `tess-ui`'s.
- The disk page types with a US layout (`typing_keyboard`), as GRUB does.
- GRUB asks for the passphrase on the serial console, but draws its menu only on the screen.
- A snapshot boot masks `systemd-remount-fs`: the overlay root rejects the btrfs options in fstab.
