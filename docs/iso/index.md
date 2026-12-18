# The ISO and the VM

The live ISO TessOS boots and installs from, and the virtual machine it is tested in.

## The profile

`iso/` is an [archiso](https://wiki.archlinux.org/title/Archiso) profile, derived from `releng` and
trimmed to what installing TessOS needs:

- UEFI only, booted by systemd-boot.
- `packages.x86_64`: the base system, firmware, the partitioning, filesystem and encryption tools,
  `pacstrap`, and Wi-Fi through `iwd`.
- `airootfs/`: files laid over the live system: the TessOS name (`os-release`, `issue`, `motd`),
  networking through systemd-networkd and resolved, the pacman keyring set up at boot, and a root
  shell without a password on the screen and on the serial console.
- The image is compressed with zstd, which keeps builds quick.

## Building

`cargo xtask iso` writes `out/tessos-<date>-x86_64.iso`, using `work/archiso/` while it runs. It
needs the `archiso` package and no root: `mkarchiso` runs in a user namespace, which takes a range of
subordinate ids for the user in `/etc/subuid` and `/etc/subgid`. Packages come from the mirrors in the build machine's `/etc/pacman.d/mirrorlist`.

## The VM

`cargo xtask vm` boots the newest ISO in `out/` in QEMU with KVM, UEFI (OVMF) and virtio devices.
Every run starts with an empty 40 GB disk and fresh firmware variables in `work/vm/`.

The terminal is the guest's serial console, with a root shell; `Ctrl-A X` quits. Further arguments
go to QEMU, so `cargo xtask vm -display none` runs without a window.
