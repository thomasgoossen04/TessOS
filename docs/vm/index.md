# Virtual machines

`tess-vm` is a [plugin](../plugins/index.md) that runs Windows or another Linux in a window. It opens
with Super+W or from Spotlight.

## Making a machine

Choose **New machine**, name it and pick an ISO; the ones in `~/Downloads` are listed. The system is
guessed from the file's name. Memory, processor cores and the most the disk can grow to have
defaults that suit Windows. The machine starts from the ISO and its window opens for the installer.
Restarts during installation work by themselves, because a machine starts from its disk once
something is on it.

Windows installs without extra drivers. Its ISO asks to press a key at the first start. For a
shared clipboard and a screen that follows the window, install the
[SPICE guest tools](https://www.spice-space.org/download.html) in Windows, or `spice-vdagent` in
Linux.

**Shut down** asks the system in the machine to, which an installer ignores; **Force off** is
pulling the plug. **Delete** removes the machine and its disk and leaves the ISO.

## A graphics card for a machine

A machine can have a second graphics card for itself, for games and 3D programs at nearly full
speed. The form for a new machine offers it, or says why it can't:

- The computer has two cards **of different makes**, such as a Ryzen's own graphics and an NVIDIA
  card. The desktop stays on the one the firmware starts with, so choose the processor's graphics as
  the first display there and plug the screens into the mainboard.
- The card is **alone in its IOMMU group**. The IOMMU is a setting of the firmware. On Intel the
  kernel also needs `intel_iommu=on`.

1. Choose **Set it aside for machines**, then log out and in. From then on the desktop leaves the
   card alone: screens plugged into it stay dark and programs draw with the other card.
2. Make the machine with the card chosen. It opens in the usual window, the setup window.
3. In Windows, install the driver of the card and the
   [Looking Glass host](https://looking-glass.io/downloads), version B7 like the client here. The card
   needs a screen, a dummy plug or a virtual display driver, or Windows has nothing to draw on.
4. Shut the machine down and choose **Use Looking Glass**. The machine then has only the screen of
   the card, which Looking Glass shows in a window. Scroll Lock gives keyboard and mouse back. **Use
   the setup window** returns to the first kind, for when Windows doesn't get that far.

While no machine has the card, programs can use it. Windows games from the
[games plugin](../proton/index.md) do so by themselves. Others start with `tess-vm with-card --
PROGRAM`, or in Steam with `tess-vm with-card -- %command%` as the launch options of a game.
CUDA and the [model on this computer](../strata/index.md) see the card as always.

A start fails when a program still uses the card, and says which. Close it and start again.
The model is stopped by itself while a machine has the card.

**Shut down** such a machine rather than forcing it off: a card cut off while in use may not answer
until the computer restarts.

**Give it back to the desktop** undoes the first step from the next login, and so does turning the
plugin off. If the desktop doesn't appear after cards were moved to other slots, run `sudo loginctl
flush-devices` on a console (Ctrl+Alt+F3).

## How it works

The app runs `virt-install`, `virsh` and `virt-viewer`, so the machines are ordinary
[libvirt](https://libvirt.org) ones and `virsh --connect qemu:///session` manages them too.

- **They belong to the owner's session**, not to the system, unless they have a graphics card. That takes no root, service or group,
  and QEMU reads an ISO in the owner's home without changing its permissions. The network is QEMU's
  user mode: a machine reaches the internet, and nothing outside reaches it.
- **Every machine has UEFI**, and Windows 11 also gets the TPM 2.0 it asks for. `virt-install` picks
  devices that the installer of the chosen system has drivers for.
- **Disks** are in `~/.local/share/libvirt/images`, in the home subvolume, which root snapshots
  leave out.

### Machines with a graphics card

Only the system's libvirt (`qemu:///system`) can hand over a card, so the plugin starts its socket
and adds the owner to the group `libvirt`. That group has as much control as an administrator. The app
shows only the machines of the system it made, which it knows by their shared memory `tess-vm-NAME`.
Their disks are with the others: the app lets QEMU's user pass through the folders on the way to the
disk and the ISO, without letting it list them, and libvirt lends it the files while the machine runs.

A card can only leave when nothing has it open, and NVIDIA's driver only when it can be unloaded. So
two things keep a card that is set aside free:

- **A seat of its own** (`loginctl attach seat-tessvm`, a udev rule). Hyprland opens every card of its
  seat, also one that appears later, as this one does whenever a machine stops.
- **Hidden drivers.** Vulkan and EGL programs open every card they have a driver for, even to draw on
  another. The plugin's `hyprland.lua` reads `~/.config/tessos/vm-card.conf` and leaves the card's
  driver out for the session. That works by driver, hence the different makes.

libvirt moves the card between its driver and `vfio-pci`. Around that it runs
`/etc/libvirt/hooks/qemu.d/tess-vm`, which stops the services that hold the card, waits up to five
seconds for other programs, unloads NVIDIA's driver and makes the shared memory. It puts everything
back when the machine stops or can't start. It does this for every machine whose card libvirt manages
(`managed='yes'`), also one made with another program.

`tess-vm --simulate` shows sample machines and changes nothing.
