# Secure Boot and the TPM

How a TessOS that starts with systemd-boot keeps its boot files trustworthy, and how the TPM unlocks
the disk. The [installer](../installer/index.md#boot-loaders) offers this beside GRUB. `tess-boot`, in
the `tess-setup` package, does the work, and **Settings, Startup** is its page.

## Using it

1. Choose **systemd-boot with Secure Boot** in the installer.
2. The firmware takes new keys only in **Setup Mode**, which clearing its Secure Boot keys turns on.
   In Setup Mode the installer adds the keys by itself. Otherwise clear them later and choose
   **Add keys** in Settings, Startup.
3. Restart. Most firmware turns Secure Boot on by itself once it has keys.
4. With **Let this computer's TPM unlock the disk**, type the passphrase at the next start. The TPM
   gets its key then, and unlocks the disk from the following start on.

A PIN is set in Settings, Startup. The passphrase always works too.

| Command | What it does |
|---------|--------------|
| `tess-boot status` | Shows the boot loader, Secure Boot and what unlocks the disk |
| `sudo tess-boot enroll` | Puts the keys into firmware that is in Setup Mode |
| `sudo tess-boot tpm on` | Has the TPM unlock the disk; reads the disk passphrase from standard input |
| `sudo tess-boot tpm pin` | The same with a PIN, on the line after the passphrase |
| `sudo tess-boot tpm off` | Takes the key out of the TPM |
| `sudo tess-boot build` | Builds and signs the boot images again |

## When the TPM keeps the key

The TPM ties the key to the state of Secure Boot, so it holds back after a change of Secure Boot's keys
or settings, and Windows or a firmware update can change its list of forbidden files. The unlock
screen then says so and asks for the passphrase. Without a PIN the TPM gets a key again by itself
after that start (`tess-boot-renew.service`). With a PIN, set it again in Settings. When nothing was
changed, find out what did before typing the passphrase.

## What is signed

The kernel, the initramfs and the kernel's options are one file, a unified kernel image, at
`/efi/EFI/Linux/tessos.efi`. A hook builds it after each initramfs build. The keys are made on the
computer and never leave its disk: `sbctl`'s in `/var/lib/sbctl` sign the files, and the pair in
`/var/lib/tessos/boot` signs what the TPM may expect. Microsoft's keys go into the firmware as well,
because Windows and the firmware of many graphics cards need them. A pacman hook signs systemd-boot
again when it is updated.

`/etc/tessos/boot.conf` holds the kernel's options, the encrypted volume and the choice for the TPM.
Run `sudo tess-boot build` after changing its options.

With an unencrypted disk the keys can be read by anyone who has the disk, so Secure Boot then
satisfies programs that ask for it but protects little.

## Snapshots

The boot menu has a second entry, **Snapshots**. It starts the same signed kernel, which lists the
snapshots and asks for a number. A menu entry per snapshot would need a new signed image for each.

A kernel only starts snapshots that hold its modules. For the two newest other kernels among the
snapshots there is an image each, `tessos-snapshots-<version>.efi`, built from the files in the
snapshot. [Rolling back](../store/snapshots.md) builds `tessos.efi` from the snapshot it goes to.

## What the TPM checks

- **Register 7**, the state and keys of Secure Boot, must be as it was when the TPM got the key.
- **Register 11**, what the image measured of itself, must carry a signature of this computer's key.
  Updates sign their own images, so they need nothing from the TPM.
- The `tess-unlock` hook adds to register 11 before it asks the TPM and again right after. The key
  can only be had in between. A recovery shell, or another system put on the disk in place of this
  one, comes too late. If the TPM doesn't answer to that, the start stops there.

GRUB has no part in this: it starts any initramfs, signed or not, so a key that the TPM gives after
GRUB could be had by replacing a file on the EFI partition.

Without a PIN, anyone who starts the computer gets to the login screen. The disk is safe outside this
computer, and the account password protects the rest. Signing in at startup removes that password,
so use a PIN with it.
