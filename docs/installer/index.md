# The installer

`tess-installer` installs TessOS on a disk from the live system, erasing the disk.
The [ISO](../iso/index.md) carries the packages needed to install offline. Once connected after
installation, run `sudo pacman -Syu` to update from the configured repositories.

## The wizard

The live system boots into a graphical session with the wizard over the whole screen. Like the setup
of Windows it shows one panel in the middle: the question on the left, the choices on the right, Back
and Next below and the part of the setup above. The panel is
titled as the theme titles a window. Its pages are
welcome, appearance, keyboard, language and time zone, network, disk and encryption, account, graphics drivers,
AI assistant and a review. Back keeps every choice. Erasing the disk is confirmed in a dialog that names its model, size and path.
Then the wizard shows progress and the log, and offers to restart. After a failure it goes back to the
review with the choices kept.

- Everything works with the mouse or with Tab, Enter and Space; `Alt+Left` goes back.
- Appearance offers the 18 themes, light or dark, and the seed colors. The wizard takes on the choice,
  with the theme's backgrounds and decorations, at once, and it is written to `/etc/tessos/theme.conf` (`theme=`, `mode=`, `seed=`).
- The chosen keyboard layout applies at once, in the wizard and on the installed system. On the disk
  page the layout is US, because GRUB reads the passphrase with it.
- The network page lists Wi-Fi networks that are open or take a password. Choose Next to install offline.
- On the account page "Use my disk passphrase and sign me in at startup" makes the passphrase the
  user's password and logs in by itself after a start (`--one-password` on the command line).
- Graphics drivers are ticked for the cards found. An NVIDIA card from the GTX 16 or RTX 20 series
  on gets NVIDIA's driver (`nvidia-open-dkms` with `nvidia-utils`, rebuilt for each new kernel),
  and nouveau stays out of the initramfs. Arch ships no NVIDIA driver for older cards, which use
  nouveau.
- **A model on this computer** lists small models and Strata's, searchable and filtered to what the
  computer runs well; the chosen one is downloaded after the first start. See
  [the model on this computer](../strata/index.md).
- Choose **Strata on another computer** to use an existing server on a trusted network. Enter its IP and port
  (in the VM, `10.0.2.2:8080` for Strata on the host) and the model name, for example `Qwen4`.
  **Test connection** asks the model for a short reply without tools. The wizard waits up to
  30 seconds. Changing either value requires a successful test for that pair. The review shows
  both values. **Decide later** skips testing and leaves [the agent](../agent/index.md) unconfigured.
  In simulation the test uses a simulated reply, including a failure with `--simulate-failure`.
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

It shows the disk's size and model, asks for the disk's path as confirmation, and asks twice for the
disk passphrase and the user's password. `--help` lists the other options: host name, locale, console
keymap and extra kernel parameters. With input that is not a terminal the two passwords are read as
two lines, and `--yes` skips the confirmation.

GRUB reads the passphrase with a US keyboard layout, whatever `--keymap` says.

## What it makes

| Part | Choice |
|------|--------|
| Partitions | GPT: a 1 GiB EFI partition at `/efi`, the rest LUKS2 |
| Filesystem | btrfs with `@` (`/`), `@home`, `@snapshots` (`/.snapshots`), `@log` (`/var/log`), `@cache` (`/var/cache`) and `@models` (`/var/lib/tessos/models`, the [model store](../models/index.md)) |
| Boot | GRUB with its menu on the EFI partition, also at the firmware's fallback path. The current system starts from a copy of its kernel there, snapshots from inside the encrypted root |
| Snapshots | snapper on `/`, a pair around every pacman transaction (snap-pac), listed in the boot menu by grub-btrfs |
| Graphics | Mesa, the Vulkan loader and the Vulkan driver of each GPU: found by the installer, adjustable in the wizard |
| Packages | Arch packages from the ISO and the [TessOS repository](../packages/index.md), which is copied to `/var/lib/tessos/repo` |
| AI | [tess-agent](../agent/index.md) runs from the owner’s terminal |
| Network | systemd-networkd, resolved and iwd, with the live system's Wi-Fi networks |
| User | one user in `wheel` with sudo; root is locked |
| Session | greetd shows [the login screen](../greeter/index.md), then starts Hyprland |

## Why

- **Two ways to the kernel.** The current kernel and initramfs are copied to the EFI partition after
  every `mkinitcpio` run (`/etc/initcpio/post/tessos-esp`), so Linux starts before the disk is open
  and Plymouth shows the [themed disk prompt](../setup/index.md#disk-unlock). A snapshot holds its own kernel inside
  the encrypted root, so it boots with the modules it was taken with: GRUB opens the disk for it.
- **What that costs.** The kernel on the EFI partition is not encrypted, so someone with the computer
  in their hands can replace it. Booting a snapshot asks for the passphrase twice, first by GRUB as
  text.
- **No key on disk.** The initramfs is unencrypted and holds none.
- **The passphrase is typed as on a US keyboard**, at the boot screen and in GRUB.
- **A fixed key derivation cost** (argon2id, 64 MiB, 4 passes). GRUB computes it on one core and many
  times slower than Linux, so a cost measured by `cryptsetup` makes boot take a minute.
- **Snapshots boot read-only** under an overlay, so nothing done there persists.

The boot menu is `/efi/grub/grub.cfg`, written by the installer; `grub-mkconfig` is not used. The
snapshot entries beside it (`grub-btrfs.cfg`) are kept by grub-btrfs.

## The session

At login Hyprland starts [desktop setup](../setup/index.md) with `tess-setup --startup`.
It loads the owner’s layout and window colors from `~/.config/tessos/desktop.lua` when present.

`/etc/xdg/hypr/hyprland.lua` sets the chosen keyboard layout. `SUPER+Return` opens a terminal (Ghostty, the default; in a virtual machine
with a virtio GPU it renders in software), `SUPER+Q` closes a window and `SUPER+Shift+E` leaves.
