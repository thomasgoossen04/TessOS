---
name: tess-vm
description: The virtual machine plugin - creates, opens and deletes QEMU machines through libvirt. Use when using or changing anything in crates/vm or pkg/tess-vm.
---

# tess-vm

What it offers and how the machines are set up: `docs/vm/index.md`. It is a
[plugin](../tess-plugins/SKILL.md): its manifest and Super+W are in `pkg/tess-vm`.

## Modules

- `src/virt.rs`: the commands of `virt-install`, `virsh` and `virt-viewer`, and reading their output.
- `src/view.rs`: `Machines`, the window. Commands run on a thread, one at a time, and each is
  followed by a fresh list. Without a home it is a simulation.
- `src/main.rs`: the options and the window.

## Invariants

- Everything uses `qemu:///session`. Nothing asks for root.
- Deleting passes the disks to `virsh undefine --storage` and never `--remove-all-storage`:
  virt-install makes a storage pool of the ISO's folder, so that would delete the ISO as well.
- The disk boots before the ISO, with `--import`. virt-install's own install mode turns the machine
  off at the installer's first restart.
- A comma in a path is doubled in virt-install's options.

## Changing it

`cargo test -p tess-vm` and `cargo run -p tess-vm -- --simulate`. See what virt-install makes of
changed options by adding `--print-xml`. Machines run for real in the VM, which needs nested
virtualization, or on an installed system.
