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

`cargo xtask iso` writes `out/tessos-<date>-x86_64.iso`. `mkarchiso` builds the live system in
`work/archiso/`, and `xorriso` then adds [Arch's packages](#offline-installation) to its ISO. It
needs the `archiso` package and no root: `mkarchiso` runs in a user namespace, which takes a range of
subordinate ids for the user in `/etc/subuid` and `/etc/subgid`. Packages the
system's cache lacks are kept in `work/pkg/`. They come from the mirrors in the build machine's
`/etc/pacman.d/mirrorlist`. The ISOs of the last two dates stay, and the build removes older ones.

The packages of TessOS on it have a [signature](../packages/index.md#signatures) from the development
key of the checkout, which the live and the installed system trust. An ISO for other people comes from
`cargo xtask iso --release`, with the release key's, and those on GitHub from
[a workflow](../repo/releasing.md).

`cargo xtask iso --thin` also writes the [thin ISO](../creator/index.md#thin-isos) to `out/thin/`, which
`tess-creator` makes the same ISO from.

## Offline installation

The build resolves the [installer](../installer/index.md) package list against an empty pacman
database, including every graphics driver and the optional llama.cpp runtime. This increases the
size of the image and lets installation run without a mirror. Model weights download after boot.
The live system initializes the keyring with the local clock while network time sync runs in
the background. Check the firmware clock before installing offline.

The ISO holds the selected Arch archives, detached signatures and matching core, extra and multilib databases in
`/tessos/arch/`, beside the image of the live system and not in it, so that they can be cut out of a thin
ISO. The live system finds them in `/run/archiso/bootmnt/tessos/arch/`. Its boot entry has `copytoram=n`:
otherwise archiso copies the live system to memory where there is enough, and lets go of the USB stick
with the packages. A CD drive never does that, so test a change of this with the ISO as a disk.

The installer passes `/etc/tessos/install.conf` to pacstrap. It points
only to local files and requires a signature on every package. The installed system keeps
the sync databases and uses the regular mirror list for Arch updates.

## The VM

`cargo xtask vm` starts QEMU with KVM, UEFI (OVMF) and virtio devices. The firmware knows Secure Boot
and starts in Setup Mode, and `swtpm` gives the machine a TPM 2.0, so that
[both](../setup/boot.md) work as on a computer. Every run starts with an empty
200 GB disk and fresh firmware variables in `work/vm/`, so the machine boots the newest ISO in `out/`.
The image grows only as the guest writes, and has room for a model that Strata downloads.
The disk comes first in the boot order: once something is installed, a restart boots it.
`cargo xtask vm` keeps the disk and firmware variables of the last run; pass `--fresh` to wipe
them and start clean from the ISO.
`--two-monitors` gives the machine a second monitor, under **View** in QEMU's window.

The terminal is the guest's serial console, with a root shell on the live system; `Ctrl-A X` quits and
`Ctrl-A C` switches to QEMU's monitor. Other arguments go to QEMU; a `-display` of your own replaces
the window, and it must support OpenGL: `cargo xtask vm -display egl-headless`
keeps the acceleration without one.

The graphics are `virtio-vga-gl`, so the guest renders on the host's GPU through virgl. The pointer is a virtio tablet, so it moves in and out of the window without being captured.
Press `Ctrl+Alt+G` in the window to send keys such as `Super` to the guest when the host's compositor
takes them.

## With the graphics card

`cargo xtask vm --gpu` passes the host's NVIDIA card to the guest, to try the driver and a model on
real hardware; `--fresh` works as above. It needs another GPU for the host's screens, `virt-viewer`,
and membership of the `libvirt` group.

Binding the card to VFIO needs root, so libvirt runs this VM, named `tessos-gpu`, and the host's
`/etc/libvirt/hooks/qemu` has to unbind the card from its driver when that domain starts and give it
back when it stops. The command refuses to start while the hook does not name the domain, or while
another VM has the card. Nothing on the host may be using the card either.

- The live system boots with nouveau blacklisted, so only the installed system drives the card.
- A card that stops answering after the VM ends shows as "fallen off the bus" in the host's kernel
  log, and only a reboot of the host brings it back.
- The guest has 16 GB of memory and also a virtual display, shown by virt-viewer.
- The disk, firmware variables and a copy of the ISO are in `/var/tmp/tessos-vm`, or in
  `$TESSOS_VM_DIR`, because libvirt's user can't read a private home folder.
- The terminal is the serial console. `Ctrl-]` leaves it and shuts the guest down, powering it off
  only if it has not stopped after 90 seconds. Shut it down this way or from inside: powering off a
  guest that is using the card (`virsh destroy`) can leave the card dead until the host reboots.
- The guest caps the card at 270 W and 2800 MHz at each boot, before Strata starts. Host limits do
  not reach a passed-through card. The units come from the VM's definition, as systemd
  credentials, so the installed system holds nothing of this.

