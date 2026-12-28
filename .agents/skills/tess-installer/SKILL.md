---
name: tess-installer
description: The TessOS installer and its graphical setup wizard - partitions a disk, installs Arch with optional LUKS2, btrfs, snapper, GRUB or systemd-boot and a minimal Hyprland session from the live system. Use when using or changing anything in crates/installer.
---

# tess-installer

What it does, its options and the reasons for the disk and boot layout: `docs/installer/index.md`.

## Modules

- `src/config.rs`: the owner's choices and the checks on them.
- `src/plan.rs`: the installation as a list of `Step`s (command, file write, symlink), with the
  subvolume and service lists. Touches nothing, so it is what the tests check.
- `src/packages.rs` lists the base packages, local runtime and GPU drivers. `xtask/src/iso.rs`
  compiles this module too so the ISO includes every option and its dependencies.
- `src/boot.rs`: initramfs hook selection, the optional kernel copy on EFI, the GRUB menu, and
  `/etc/tessos/boot.conf` for [tess-boot](../tess-setup/SKILL.md), which sets up systemd-boot. Run [tess-boot-theme](../tess-setup/SKILL.md) in the target after configuring the boot hooks.
- `files/tessos-esp`: the initramfs hook for partial encryption. `tess-setup` ships it too and updates
  installed copies: see [its skill](../tess-setup/SKILL.md) before changing it.
- `src/install.rs`: runs the steps, to the terminal or as `Progress` messages, and unmounts after a
  failure.
- `src/machine.rs`: `Machine`, the live system or made-up hardware (`--simulate`): disks, GPUs, Wi-Fi,
  keyboard layout, installing, restarting.
  `find_windows` there decides what of Windows a disk holds, and `check_system` refuses to erase it
  unless `Config::erase_windows` is set.
- `src/main.rs`: command line, confirmation and password prompts.
- `src/wizard/`: the graphical wizard on g1-uic. `mod.rs` holds the choices, page order, what blocks
  Next and the background threads; `pages.rs` draws, with `tess-ui`'s `Packages` behind the progress bar; `tests.rs` drives it without a window and checks heading alignment and outer margins across themes.
- `files/`: files copied into the installed system. The desktop `hyprland.lua` starts
  `tess-setup --startup` as the owner and loads the per-user desktop rules.
  Keep the Super+M binding in sync with the workspace prefix in `crates/shell/src/windows.rs`.
  It starts Hypridle with `tess-shell idle` and binds Super+L and Super+P. A changed or new shortcut
  goes into `ACTIONS` in `crates/settings/src/keybinds.rs` too.
  It starts [tess-notifications](../tess-notifications/SKILL.md) and binds its history; the media keys
  are bound by [tess-shell](../tess-shell/SKILL.md)'s `session.lua`.

The live system's session that opens the wizard is `iso/airootfs/etc/tessos/setup-session.lua`,
started by `iso/airootfs/etc/profile.d/zz-tessos-setup.sh`. Its terminal, for the wizard's menu and
`SUPER+Return`, is `iso/airootfs/usr/local/bin/tess-terminal`.

Installation works offline. Keep `pacstrap -C /etc/tessos/install.conf` pointed at the ISO repositories
and leave Arch updates to the installed system. Keep pacstrap without `-K`: the installed system gets
its trust in the [package signatures](../../../docs/packages/index.md#signatures) from the live keyring. See [the ISO](../../../docs/iso/index.md).

It reads the live system's `/etc/os-release`, `/etc/systemd/network/`, `/var/lib/iwd/` the TessOS repository in `/usr/share/tessos/repo/` (whose file `server`, if there is one, says which
channel the wizard suggests) and Arch's packages on the ISO, in `/run/archiso/bootmnt/tessos/arch/`. It
is packaged by `pkg/tess-installer/PKGBUILD`; add to `depends` there when it runs another program.

## Invariants

- It installs only on the live system (`/run/archiso`); it erases disks.
- `tess_strata` owns the local model: its list, `/etc/tessos/strata.conf` and the service, which
  downloads on the installed system, never during installation.
- `tess_agent::Strata` owns the installed `/etc/tessos/ai.conf` format. `Config` and `plan.rs`
  keep the optional AI configuration support while the graphical wizard leaves AI unconfigured.
- The wizard reads and changes hardware only through `Machine`, so `--simulate` changes nothing.
- The wizard starts with no time zone chosen and holds Next until one is; only the command line
  has a default.
- Passwords reach commands on stdin only, never in arguments or files.
- UUIDs are chosen before the filesystems are made, so the plan is complete before anything runs.
- Values from the owner go into commands as single arguments and into files only after
  `Config::check` accepts them.
- `plumbing` in `plan.rs` sets up [what apps expect of the desktop](../../../docs/desktop/index.md).
  Keep `pipewire-jack` in `PACKAGES`, or pacman installs the JACK server that conflicts with it.
- `/boot` stays inside `@`: snapshot boot entries take the kernel from the snapshot.
- Only partial encryption copies boot images to EFI. Keep all initramfs images free of secrets.
- Use the btrfs device returned by `disk` for every mount, including the snapper remount.
- With `Config::esp` the EFI partition stays: no wipe of the disk, no `mkfs.fat`, and only the
  partitions in `Esp::others` are deleted.
- `Loader::Signed` never goes with full encryption, and the TPM only with `Loader::Signed` and partial
  encryption: `Config::check`.
- Plain installs skip disk secrets, autologin, mapper cleanup and all GRUB unlock commands.

## Changing it

On the development host run it only as `cargo run -p tess-installer -- --simulate` (add
`--simulate-failure` for the failure page). `cargo test -p tess-installer`, then `cargo xtask iso` (which
packages it onto the ISO) and `cargo xtask vm`. In the VM's serial shell:

```sh
printf 'passphrase\npassword\n' | tess-installer --disk /dev/vda --user tess --yes \
    --kernel-params 'console=ttyS0,115200 console=tty0'
```

`cargo xtask vm` then boots the installed disk (pass `--fresh` to wipe it), and the kernel parameters above give a login
on the serial console.

Pitfalls:

- The password inputs are g1's secret `TextField`; the OpenGL fallback is `tess-ui`'s.
- The keyboard page uses the USB HID country hint when available. Only full encryption switches
  disk entry to US (`typing_keyboard`). Partial runs `tess-unlock` with the selected XKB layout
  and variant before `encrypt`, which provides text fallback. Keep Plymouth out of that image.
  Keep the GRUB snapshot prompt in mind when validating passphrases.
- GRUB asks for the passphrase on the serial console, but draws its menu only on the screen.
- A snapshot boot masks `systemd-remount-fs`: the overlay root rejects the btrfs options in fstab.

The wizard's text is wrapped for translation, by the rules in the `new-app` skill; placeholders are set
in `Wizard::name_fields`. The command line, its errors and the install log stay English.
