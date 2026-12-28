# Snapshots

The system before each change of packages, what that change did, and going back. The page is in the
App Store (`tess-store --page snapshots`) and in Settings (`tess-settings --page snapshots`), and
`tess-snapshots` does the same from a terminal.

A snapshot holds the root subvolume: the programs, `/etc` and the users. Home folders, logs, the
package cache and the [models](../models/index.md) are subvolumes of their own, so they stay as they
are when the system goes back.

## Using it

- **What changed** lists the packages of the pacman transaction after a snapshot, and what rolling
  back would change now.
- **Roll back** asks for the account password. The system it goes back to starts with the next
  restart, and changes to the system before that restart are lost. Passwords go back too; the disk
  passphrase does not.
- **Take a snapshot** keeps the system as it is now.

snap-pac takes a snapshot before and after every transaction. The page shows the pair as one entry.
Snapper keeps the last 20, and 10 marked as important.

| Command | What it does |
|---------|--------------|
| `sudo tess-snapshots list` | Lists the snapshots |
| `sudo tess-snapshots rollback <number>` | Goes back to one with the next restart |

When the system doesn't start, choose **TessOS snapshots** in the boot menu and start one. With systemd-boot the entry is
[**Snapshots**](../setup/boot.md#snapshots), and the number is asked for next. Nothing
done to the system there stays, but its page and `tess-snapshots` can roll back to any snapshot.

## How it goes back

The boot menu starts the subvolume `@` by name, so `snapper rollback`, which sets the default
subvolume, has no effect. `tess-snapshots rollback` does this instead:

1. It keeps `@` as a new snapshot, "Before going back to snapshot N", so a rollback can be undone.
2. It makes a writable copy of the chosen snapshot, without the pacman lock that a snapshot from the
   start of a transaction holds.
3. With [partial encryption](../installer/index.md#encryption) it copies that copy's kernel and
   initramfs to the EFI partition, beside the ones in use. With systemd-boot `tess-boot build` makes a
   signed image of them there, and the [TPM setting](../setup/boot.md) stays as it is, because the
   key it is about is on the disk and not in the snapshot. They have to fit the modules in the root.
4. It swaps the copy with `@` in one step and renames the kernel files into place. When that fails,
   the old root returns. If it can't, the rollback stands and the error says so; the roots are left
   as they are, since the running system is one of them.

The running system stays on the old root, renamed to `@old-1`, until the restart. Then
`tess-snapshots-clean.service` or the next rollback removes it. One that holds subvolumes with content, such as
containers, stays on the disk.

## Reading without a password

Snapshots are only readable by root, as they hold old versions of programs. A rule in
`/etc/sudoers.d/20-tess-snapshots` lets administrators run `tess-snapshots report`, which prints the
list for the pages and changes nothing, without a password.
