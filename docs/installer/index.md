# The installer

`tess-installer` installs TessOS on a disk from the live system, erasing the disk.

## Use

```sh
tess-installer --disk /dev/nvme0n1 --user alex --timezone Europe/Brussels
```

It shows the disk's size and model, asks for the disk's path as confirmation, and asks twice for the
disk passphrase and the user's password. `--help` lists the other options: host name, locale, console
keymap and extra kernel parameters. With input that is not a terminal the two passwords are read as
two lines, and `--yes` skips the confirmation.

GRUB reads the passphrase with a US keyboard layout, whatever `--keymap` says.

## What it makes

| Part | Choice |
|------|--------|
| Partitions | GPT: a 1 GiB EFI partition at `/efi`, the rest LUKS2 |
| Filesystem | btrfs with `@` (`/`), `@home`, `@snapshots` (`/.snapshots`), `@log` (`/var/log`) and `@cache` (`/var/cache`) |
| Boot | GRUB, which opens the LUKS volume itself; also installed at the firmware's fallback path |
| Snapshots | snapper on `/`, a pair around every pacman transaction (snap-pac), listed in the boot menu by grub-btrfs |
| Packages | Arch's and the [TessOS repository](../packages/index.md), copied to `/var/lib/tessos/repo` |
| Network | systemd-networkd, resolved and iwd, with the live system's Wi-Fi networks |
| User | one user in `wheel` with sudo; root is locked |
| Session | logging in on the first terminal starts Hyprland |

## Why

- **The kernel is inside the root subvolume.** A snapshot then boots with the kernel and modules it
  was taken with. That takes a boot loader that reads btrfs on LUKS, which is GRUB.
- **One passphrase prompt.** GRUB asks for it; the initramfs, itself inside the encrypted volume,
  holds a keyfile for the second unlock.
- **A fixed key derivation cost** (argon2id, 64 MiB, 4 passes). GRUB computes it on one core and many
  times slower than Linux, so a cost measured by `cryptsetup` makes boot take a minute.
- **Snapshots boot read-only** under an overlay, so nothing done there persists.

## The session

`SUPER+Return` opens a terminal (foot), `SUPER+Q` closes a window and `SUPER+Shift+E` leaves. The
configuration is `/etc/xdg/hypr/hyprland.lua`.
