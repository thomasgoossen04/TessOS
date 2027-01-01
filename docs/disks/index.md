# Disk manager

`tess-disks` shows the drives of the computer, changes what is on them and shows what takes up the
space. It is **Disk Manager** in the start menu. `tess-disks /dev/sda` opens it on a drive and
`tess-disks --usage` on the disk usage.

`cargo run -p tess-disks -- --simulate` shows it with sample drives and changes nothing.

## A drive

The sidebar lists the drives with how full they are. The chosen one shows its health, and a map of its
partitions and the free space between them, as wide as they are large. Below the map is the chosen
part, with what can be done with it:

| Action | What it does |
|--------|--------------|
| Mount, Unmount | Makes the files available, or closes them |
| Unlock, Lock | Opens an encrypted volume with its passphrase, or closes it |
| Mount when the computer starts | Adds a line to `/etc/fstab`, with a folder in `/mnt` named after the volume (with part of its id when another line uses that) and `nofail`, so the computer also starts without the drive. For volumes on internal drives that aren't encrypted |
| Resize | Keeps the files. A partition grows into the free space right behind it; its start never moves |
| Check, Repair | Looks for damage in the file system, or repairs it. The volume is unmounted meanwhile |
| Rename | The name of the file system |
| Change passphrase | Of an encrypted volume |
| Format | An empty file system, encrypted if asked for |
| Delete | Removes the partition |
| New partition | In free space, with a size, a name and a file system |
| Erase drive | A new partition table, with one partition for everything or none |
| Eject | Unmounts and locks everything on the drive and turns it off |

A window that is closed while it changes a drive stays until that is done, and longer if it failed, to
say why.

The file systems on offer are btrfs, ext4, exFAT, NTFS and FAT32. A removable drive starts at exFAT,
which other systems read too, and an internal one at btrfs. Encryption is LUKS2, which only Linux opens.
exFAT can't be resized; XFS and F2FS only grow.

The health is what the drive says about itself (SMART): its temperature, time in use, wear, bytes
written and bad sectors. A drive that expects to fail has a warning.

## Disk usage

Counts every folder of a mounted volume and lists the largest first; clicking a folder opens it.
Files with several names count once. On btrfs the other subvolumes, such as `/home`, count along, and
other drives mounted inside don't.

Folders that only the administrator may read, and snapshots, are missing from the count. The page says
how much of the drive that is. Files that btrfs compresses, or that share their contents with a copy,
take less space than their folders show.

## What is protected

Nothing can unmount, lock, shrink, format or delete a volume that

- is mounted at `/` or in a folder of the system, such as `/home`, `/boot` or `/var`,
- is in use as swap,
- carries another volume, such as LVM or RAID,
- is part of a btrfs on several drives.

A drive with one of these can't be erased or ejected. Such a volume can still grow while it is in use,
so the system can take the free space behind it.

Everything that loses files needs a checkbox before its button works, and Enter doesn't confirm it.
Right before a change the app reads the drive again and compares its id, size, place and file system
with what was shown. Linux gives the name of an unplugged drive to the next one, so the name alone could
erase the wrong drive.

## How it works

The changes go through udisks (`udisks2`) on the system's D-Bus, which the
[file browser](../files/index.md) uses too. It runs the tools of each file system and asks for an
administrator's password through polkit when a drive isn't removable. So the app needs no rights of its
own, and removable drives need no password.

Resizing does its steps in the order that never cuts off files. Growing starts with the partition, then
the encryption, then the file system. Shrinking starts with the file system. A file system that can only
be resized mounted or unmounted is brought into that state and back. NTFS has to mount cleanly first:
one that Windows left hibernated or damaged is refused.
