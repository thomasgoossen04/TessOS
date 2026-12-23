# Memory

Settings → Memory shows how full the memory and the swap are, and changes what happens when the
memory fills up. `tess-memory` does the same from a terminal.

| Command | What it does |
|---------|--------------|
| `tess-memory report` | Prints the state |
| `sudo tess-memory compressed off\|auto\|half\|full` | Sets the size of the compressed memory |
| `sudo tess-memory page-file <GB>` | Makes a page file of that size, or deletes it with 0 |
| `sudo tess-memory protection on\|off` | Closes the largest program when the memory runs out, or doesn't |

Changes apply at once and stay after a restart. They are refused in a system that was started from a
snapshot, where nothing stays.

## Compressed memory

Swap that lives compressed in memory (zram). *Automatic*, which the installer sets, is half the memory
and 8 GB at most. The sizes are how much fits in it before compression, so *All of the memory* takes
about a third of the memory once it is full. The size is in `/etc/systemd/zram-generator.conf`; one of
the owner's own shows as *Your own size*.

`/etc/sysctl.d/90-tessos-swap.conf` has the kernel swap early (`vm.swappiness = 180`), as this is
cheap. Without compressed memory it is 60, because a disk is slow.

## The page file

A file on the system drive that is used once the compressed memory is full: that has priority 100, the
file 10. It leaves at least 5 GB free on the disk. On an encrypted disk it is encrypted like the rest.

It is `/var/swap/pagefile`, on the btrfs subvolume `@swap` beside `@`. Btrfs takes no snapshot of a
subvolume that holds active swap, so a page file on `@` would stop the
[snapshots](../store/snapshots.md) around package changes. `btrfs filesystem mkswapfile` makes it
without copy-on-write and compression, which swap can't have. The units `var-swap.mount` and
`var-swap-pagefile.swap` in `/etc/systemd/system` turn it on at start. They are not in `/etc/fstab`,
and nothing waits for them, so a system that starts without the file still starts.

Another size means a new file. Making swap smaller brings what is in it back to memory, so it is
refused while that doesn't fit.

## When the memory runs out

The kernel only closes a program when there is no memory at all. Long before that the computer spends
its time moving pages, and stands still for minutes. `earlyoom` acts earlier: when less than 5% of the
memory is available and the swap is nearly full, it asks the program that uses the most to stop, and
at half of those limits it ends it. `systembus-notify` shows its message as a notification.

How full the swap has to be depends on what it is on:

| Swap | Acts when free swap is below |
|------|------------------------------|
| None, or compressed memory only | 10% |
| With a page file | The size of half the page file, at most 50% |

A big page file would otherwise keep the computer slow for a long time before it is full.
`tess-memory` writes the limit to `/etc/tessos/memory.conf` with each change. The drop-in
`/usr/lib/systemd/system/earlyoom.service.d/tessos.conf` reads it, and names the programs that are
spared: Hyprland, the login screen, sound and the `tess-` apps. `/etc/default/earlyoom` has no effect;
`sudo systemctl edit earlyoom` changes the limits.

earlyoom was chosen over `systemd-oomd`, which closes a whole control group: programs started from the
desktop share Hyprland's, so it would end the session.
