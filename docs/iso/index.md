# The ISO and the VM

The live ISO TessOS boots and installs from, and the virtual machine it is tested in.

## The profile

`iso/` is an [archiso](https://wiki.archlinux.org/title/Archiso) profile, derived from `releng` and
trimmed to what installing TessOS needs:

- UEFI only, booted by systemd-boot.
- `packages.x86_64`: the base system, firmware, the partitioning, filesystem and encryption tools,
  `pacstrap`, and Wi-Fi through `iwd`.
- [`tess-installer`](../installer/index.md), from the [TessOS repository](../packages/index.md).
- Hyprland, Mesa and the Vulkan drivers. The root login on the screen starts
  `airootfs/etc/tessos/setup-session.lua`, which opens the installer's wizard. If
  the wizard fails, the session ends and the console shows what it said (`/tmp/tess-setup.log`). Where no
  Vulkan driver starts, as in the VM, the wizard draws with OpenGL.
- `airootfs/`: files laid over the live system: the TessOS name (`os-release`, `issue`, `motd`),
  networking through systemd-networkd and resolved, the pacman keyring set up at boot, and a root
  shell without a password on the serial console, and on the screen once the graphical session is
  left.
- The image is compressed with zstd, which keeps builds quick.

## Building

`cargo xtask iso` writes `out/tessos-<date>-x86_64.iso`, using `work/archiso/` while it runs. It
needs the `archiso` package and no root: `mkarchiso` runs in a user namespace, which takes a range of
subordinate ids for the user in `/etc/subuid` and `/etc/subgid`. Packages the
system's cache lacks are kept in `work/pkg/`. They come from the mirrors in the build machine's
`/etc/pacman.d/mirrorlist`.

## The VM

`cargo xtask vm` starts QEMU with KVM, UEFI (OVMF) and virtio devices. Every run starts with an empty
40 GB disk and fresh firmware variables in `work/vm/`, so the machine boots the newest ISO in `out/`.
The disk comes first in the boot order: once something is installed, a restart boots it.
`cargo xtask vm --keep` keeps the disk and firmware variables of the last run.

The terminal is the guest's serial console, with a root shell on the live system; `Ctrl-A X` quits and
`Ctrl-A C` switches to QEMU's monitor. Other arguments go to QEMU; a `-display` of your own replaces
the window, and it must support OpenGL: `cargo xtask vm -display egl-headless`
keeps the acceleration without one.

The graphics are `virtio-vga-gl`, so the guest renders on the host's GPU through virgl. The pointer is a virtio tablet, so it moves in and out of the window without being captured.
Press `Ctrl+Alt+G` in the window to send keys such as `Super` to the guest when the host's compositor
takes them.
