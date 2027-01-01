# The installer

`tess-installer` installs TessOS on a disk from the live system, erasing the disk.
The [ISO](../iso/index.md) carries the packages needed to install offline. Once connected after
installation, run `sudo pacman -Syu` to update from the configured repositories.

## The wizard

The live system opens a full-screen wizard with a centered panel. Each page has an icon beside
its heading and a description underneath. The choices fill the right column, with matching
outer margins on both sides, in line with the setup phase above and Back and Next below.
The panel uses the theme's window title style. Its pages are
keyboard, appearance, language and time zone, network, disk, boot loader, encryption, account,
graphics drivers, updates and a review. Back preserves choices. Changing keyboard layout or encryption clears the disk passphrase and its reuse for login. Erasing the disk is confirmed in a dialog that names its model, size and path.
Then the wizard shows progress and the log, and offers to restart. After a failure it goes back to the
review with the choices kept.

- Everything works with the mouse or with Tab, Enter and Space; `Alt+Left` goes back.
- Time zones come from the live system's `zone.tab`, in which each country has its own, and the search
  finds them by city or by country. Nothing is chosen for the owner: Next waits until a time zone
  is picked, `UTC` among them, so that no computer gets a wrong clock unnoticed.
- Appearance offers the 18 themes, light or dark, a [palette](../ui/index.md) and an accent. The wizard takes on the choice,
  with the theme's backgrounds and decorations, at once, and it is written to `/etc/tessos/theme.conf` (`theme=`, `mode=`, `seed=`, `palette=`, `accent=`).
- The first page suggests a layout when USB keyboards report a supported, consistent HID country
  code. Otherwise it starts with US. Check the suggestion in the test field before continuing.
  The selection applies to the live session, console, greeter and desktop.
- The network page lists Wi-Fi networks that are open or take a password. Choose Next to install offline.
- With encryption enabled, on the account page "Use my disk passphrase and sign me in at startup" makes the passphrase the
  user's password and logs in by itself after a start (`--one-password` on the command line).
- Graphics drivers are ticked for the cards found. An NVIDIA card from the GTX 16 or RTX 20 series
  on gets NVIDIA's driver (`nvidia-open-dkms` with `nvidia-utils`, rebuilt for each new kernel),
  and nouveau stays out of the initramfs. Arch ships no NVIDIA driver for older cards, which use
  nouveau.
- Updates offers [releases or nightly builds](../repo/releasing.md#channels), starting with those of the ISO
  (`--channel release|nightly` on the command line).
- The three dots at the top right open a menu with "Open terminal"; `SUPER+Return` does the same. The
  terminal (Ghostty) floats over the wizard, moves by its title bar and resizes at its edges, or with
  `SUPER` and the left or right mouse button.
- `SUPER+SHIFT+R` starts the wizard again, `SUPER+SHIFT+E` leaves for the text console.

## Trying the wizard

```sh
cargo run -p tess-installer -- --simulate
```

This opens the wizard in a window on any Linux desktop, with made-up disks and Wi-Fi networks.
Nothing on the machine changes: the installation walks through the real plan and only prints it. The
Wi-Fi password `wrong` is refused, and `--simulate-failure` makes the installation fail.

## The command line

```sh
tess-installer --disk /dev/nvme0n1 --user alex --timezone Europe/Brussels
```

The installer shows the disk's size and model and asks for its path as confirmation.
`--yes` skips confirmation. It asks twice for each secret on a terminal. With piped input, supply
one line per secret, disk passphrase first and account password second. With `--one-password`
supply just the disk passphrase. With `--encryption none` supply just the account password.
`--keymap` sets the installed layout. The invoking terminal keeps its own layout.

`--loader systemd-boot` chooses the boot loader and `--tpm` has the TPM unlock the disk.

## Windows

The installer looks for Windows on the disk before erasing it.

- **Windows on another disk that starts from this one.** Windows often puts its boot loader on the EFI
  partition of the first disk it finds. The installer keeps that partition, erases the others and
  uses the largest free space. Windows stays in the firmware's menu and gets an entry in the boot
  menu. The kept partition needs 300 MB free for GRUB or 700 MB for systemd-boot.
- **Windows on this disk.** The installer stops unless told to erase it.

A checkbox in the wizard, or `--erase-windows`, erases the disk regardless. On a kept EFI partition,
systemd-boot's entries for systems that are on no disk any more are removed. An entry whose options
open an encrypted disk, volume group or array is kept, since its root is not there until then.

## Boot loaders

| `--loader` | What it is for |
|---|---|
| `grub` (default) | Every kind of encryption. Secure Boot has to be off. |
| `systemd-boot` | Signed boot files, so that Secure Boot can be on and the [TPM can unlock the disk](../setup/boot.md). Partial or no encryption, because only GRUB opens an encrypted volume by itself. |

The rest of this page on GRUB and its prompts is about the first.

## Encryption

| `--encryption` | What boots | Where to type the disk passphrase |
|---|---|---|
| `full` | GRUB opens LUKS2 to read the kernel and initramfs inside `@/boot` | Twice, in GRUB and then in Linux. The wizard switches to US for disk entry so the same physical keys work at both prompts. |
| `partial` (default) | LUKS2 protects the system and user files. GRUB loads the kernel and initramfs from EFI. | Once, in the [live g1-uic prompt](../setup/index.md#disk-unlock) with the selected keyboard layout and variant. Esc switches to the console. |
| `none` | GRUB reads the kernel and initramfs from plain btrfs. Anyone with the disk can read the files. | No disk prompt. A login password is required and `--one-password` is unavailable. |

Every mode leaves the EFI bootloader and menu readable. Encryption alone does not authenticate
the bootloader. In partial mode the EFI boot images are also exposed to replacement.
The `/etc/initcpio/post/tessos-esp` hook refreshes those copies after each initramfs build. Both new
files are written and synced before either replaces the one in use. Updating `tess-setup` replaces an
unchanged copy of an earlier hook with the current one, so installed systems get it too; a hook the
owner changed stays.

Snapshots use the kernel and initramfs stored with their own modules. Both encrypted modes
therefore ask twice for snapshot boots. GRUB uses US keys. Enter the same characters again
using the boot layout for the chosen mode. Use printable ASCII for disk passphrases so they
can be entered in GRUB. Account passwords can use other characters. With password reuse,
enter the same characters with your desktop layout for sudo and subsequent logins.

## What it makes

| Part | Choice |
|------|--------|
| Partitions | GPT: an EFI partition at `/efi` (1 GiB, or 2 GiB for systemd-boot), the rest btrfs with optional LUKS2 |
| Filesystem | btrfs with `@` (`/`), `@home`, `@snapshots` (`/.snapshots`), `@log` (`/var/log`), `@cache` (`/var/cache`) and `@models` (`/var/lib/tessos/models`, the [model store](../models/index.md)) |
| Boot | GRUB with its menu on the EFI partition, or systemd-boot with signed images; also at the firmware's fallback path |
| Snapshots | snapper on `/`, a pair around every pacman transaction (snap-pac), listed in the boot menu by grub-btrfs |
| Graphics | Mesa, the Vulkan loader and the Vulkan driver of each GPU: found by the installer, adjustable in the wizard |
| Packages | Arch packages from the ISO and the [TessOS repository](../packages/index.md), which is copied to `/var/lib/tessos/repo` |
| AI | [tess-agent](../agent/index.md) runs from the owner’s terminal |
| Network | systemd-networkd, resolved and iwd, with the live system's Wi-Fi networks; wireless-regdb gives the kernel each country's Wi-Fi channels and power limits |
| Desktop services | [Sound, password prompts, the keyring, fonts, swap and apps for files](../desktop/index.md) |
| Bluetooth | BlueZ, with `bluetooth.service` enabled |
| Power | power-profiles-daemon, with `power-profiles-daemon.service` enabled |
| User | one user in `wheel` with sudo; root is locked. Names that the system's own users and groups have, such as `mail` or `video`, are refused before anything is erased |
| Session | greetd shows [the login screen](../greeter/index.md), then starts Hyprland |

## Why

- **No stored unlock key.** The initramfs contains no disk key, and the TPM gives its own only to signed files. Linux asks again after GRUB
  opens an encrypted volume.
- **A fixed key derivation cost** (argon2id, 64 MiB, 4 passes). GRUB computes it on one core and many
  times slower than Linux, so a cost measured by `cryptsetup` makes boot take a minute.
- **Snapshots boot read-only** under an overlay, so nothing done there persists.

The boot menu is `/efi/grub/grub.cfg`, written by the installer; `grub-mkconfig` is not used. The
snapshot entries beside it (`grub-btrfs.cfg`) are kept by grub-btrfs.

## The session

At login Hyprland starts [desktop setup](../setup/index.md) with `tess-setup --startup`.
It loads the owner’s layout and window colors from `~/.config/tessos/desktop.lua` when present.

`/etc/xdg/hypr/hyprland.lua` sets the chosen keyboard layout, which `desktop.lua` can change. `SUPER+Return` opens a terminal (Ghostty, the default; in a virtual machine
with a virtio GPU it renders in software), `SUPER+Q` closes a window and `SUPER+Shift+E` logs out, after asking.
`SUPER+1`…`9` shows a workspace, `SUPER+Shift+1`…`9` moves the focused window there and
`SUPER+Shift+F` floats or tiles it. `SUPER+F` opens the [file browser](../files/index.md) and `SUPER+S` the
[snipping tool](../snip/index.md). `SUPER+V` opens the [clipboard history](../clipboard/index.md) and
`ALT+Tab` [switches windows](../switch/index.md). **Super+M** [minimizes the focused window](../titlebars/index.md#minimizing-a-window).

The session starts [Hypridle](../shell/index.md#locking-and-idle) with the owner's idle
times or the ones `tess-shell` ships. **Super+L** locks the session. **Super+P** opens the power menu.

The session starts [tess-notifications](../notifications/index.md), binds **Super+N** to
notification history and connects the volume, brightness and playback keys.
