---
name: tess-vm
description: The virtual machine plugin - creates, opens and deletes QEMU machines through libvirt. Use when using or changing anything in crates/vm or pkg/tess-vm.
---

# tess-vm

What it offers and how the machines are set up: `docs/vm/index.md`. It is a
[plugin](../tess-plugins/SKILL.md): its manifest and Super+W are in `pkg/tess-vm`.

## Modules

- `src/virt.rs`: the commands of `virt-install`, `virsh` and `virt-viewer`, and reading their output.
- `src/cards.rs`: finds the second card and why it can't be used, sets it aside and gives it back.
- `src/bin/tess-vm-hook.rs`: the libvirt hook that frees the card and puts its driver back. Root runs it.
- `src/view.rs`: `Machines`, the window. Commands run on a thread, one at a time, and each is
  followed by a fresh list. Without a home it is a simulation.
- `src/main.rs`: the options and the window.

## Invariants

- Machines use `qemu:///session` and need no root. Only one with a card is in `qemu:///system`.
- Never ask `qemu:///system` anything unless `cards::in_group`: polkit would show a password dialog
  at each refresh.
- The hook knows a machine's card by `managed='yes'` and its memory by `tess-vm-` in the name. The app
  knows its machines of the system by the same name. Keep them equal in both programs.
- The hook never calls libvirt, which waits for it. The last line it writes with `tess-vm: ` is what
  the owner reads. `release` also runs after a start that failed, so it may only undo what is
  written in `/run/tess-vm`.
- What `pkg/tess-vm/hyprland.lua` sets to hide the card is unset by `cards::HIDING` and by games in
  `crates/proton/src/run.rs`.
- Deleting a session machine passes the disks to `virsh undefine --storage` and never `--remove-all-storage`:
  virt-install makes a storage pool of the ISO's folder, so that would delete the ISO as well.
- The disk boots before the ISO, with `--import`. virt-install's own install mode turns the machine
  off at the installer's first restart.
- A comma in a path is doubled in virt-install's options.

## Changing it

`cargo test -p tess-vm` and `cargo run -p tess-vm -- --simulate`. See what virt-install makes of
changed options by adding `--print-xml`. Machines run for real in the VM, which needs nested
virtualization, or on an installed system. A card can only be tried on a computer with two. There,
`journalctl -t libvirtd` and `lspci -nnk` show what the hook said and which driver has the card.
