---
name: g1-fs
description: File system work with g1-fs - Watcher (inotify, FSEvents, ReadDirectoryChangesW), write_atomic, walk/walk_with and FileLock. Use when watching files, replacing a file safely, walking a tree or locking between processes (instead of notify, walkdir, atomicwrites or fs2), or when changing anything in crates/fs.
---

# g1-fs

Read [the guide](../../../docs/fs/index.md) for behaviour.

## What's in it

| Item | For | File |
| --- | --- | --- |
| `Watcher`, `Event`, `Change` | changes to a file or tree | `src/watch.rs`, `src/sys/*` |
| `write_atomic` | replace a file in one step | `src/atomic.rs` |
| `walk`, `walk_with`, `Walk`, `WalkOptions`, `Entry`, `EntryKind` | tree traversal | `src/walk.rs` |
| `FileLock` | advisory locks between processes | `src/lock.rs` |

`g1-app` uses `write_atomic` for its settings file.

## How it's built

- A backend (`sys::Backend`) only names what to look at again: `Dirty::Dir` or `Dirty::Tree`,
  relative to the watched directory. `watch.rs` compares that with its `BTreeMap` of known entries
  and makes the events, so their meaning is the same everywhere. Keep event logic out of `sys/`.
- `Dirty` values are applied in order, parents first. `scan` ignores a directory it does not know,
  as scanning its parent reports it whole.
- A watched file watches its parent, without recursion, and looks at that one name.
- Linux and Windows read in the caller's thread; macOS receives on a dispatch queue.
- Linux adds a watch before it reports a new directory, so files made in between are found by the
  scan, and removes the watches of a directory that moved away.

## Changing it

- Only Linux runs tests. `sys/macos.rs` and `sys/windows.rs` are type-checked by
  `cargo xtask check`, which does not link: check `extern` signatures and framework names by hand.
- `tests/watch.rs` waits for the watcher to go quiet; assert whole event lists where the order is
  determined, and only the first event where one write can be seen in two halves.
- Run `cargo test -p g1-fs` and `cargo run -p example-fs`.
