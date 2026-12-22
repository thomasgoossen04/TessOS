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

## How it works

The app runs `virt-install`, `virsh` and `virt-viewer`, so the machines are ordinary
[libvirt](https://libvirt.org) ones and `virsh --connect qemu:///session` manages them too.

- **They belong to the owner's session**, not to the system. That takes no root, service or group,
  and QEMU reads an ISO in the owner's home without changing its permissions. The network is QEMU's
  user mode: a machine reaches the internet, and nothing outside reaches it.
- **Every machine has UEFI**, and Windows 11 also gets the TPM 2.0 it asks for. `virt-install` picks
  devices that the installer of the chosen system has drivers for.
- **Disks** are in `~/.local/share/libvirt/images`, in the home subvolume, which root snapshots
  leave out.

`tess-vm --simulate` shows sample machines and changes nothing.
