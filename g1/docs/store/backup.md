# Snapshots and online backup

A `Snapshot` is a long-lived, read-only view of the store as of one commit. A backup copies a
snapshot into a new store on disk while the source keeps accepting writes.

## Snapshots

```rust
use g1_store::{Store, StoreOptions};

let store = Store::in_memory(StoreOptions::default())?;
let kv = store.kv()?;
kv.set("theme", "dark")?;

let snapshot = store.snapshot();
kv.set("theme", "light")?;

let old = snapshot.read(|tx| tx.kv()?.get("theme"))?;
assert_eq!(old.as_deref(), Some(&b"dark"[..]));
assert_eq!(snapshot.generation() + 1, store.generation());
# Ok::<(), g1_store::Error>(())
```

`Store::snapshot` pins the latest committed root. `Snapshot::read` gives the same `ReadTx` as
`Store::read` (KV, tables, vector and text indexes), always against that root, however many commits
happen meanwhile. `generation()` names the commit: each committed write transaction adds one.

The store is copy-on-write, so a commit never changes a page an older root reaches; it only frees
them for later reuse. While any snapshot is alive, commits stop reusing pages freed by earlier
commits and append new ones instead, so a pinned root stays readable without copying anything.
(A transaction still reuses pages it allocated and freed itself, which no snapshot can see.) The cost is that the file
grows while a snapshot is held; once the last snapshot is dropped, freed pages are reused again and
the file stops growing. Hold snapshots for as long as a task needs them, not indefinitely.

`Snapshot::read` holds the pager lock for the duration of the closure, like `Store::read`. A write
transaction holds that lock while it runs, so reads and writes still take turns; what a snapshot
changes is what a read sees, not when it runs.

## Online backup

```rust,no_run
use g1_store::{BackupOptions, Redundancy, Store, StoreOptions};

let store = Store::open("app.g1s", StoreOptions::default())?;
let report = store.backup("backups/app-2026-12-18.g1s", BackupOptions::default())?;
println!("copied {} entries at generation {}", report.entries, report.generation);

store.backup("backups/app-mirrored", BackupOptions {
    redundancy: Some(Redundancy::Mirror),
})?;
# Ok::<(), g1_store::Error>(())
```

`Store::backup(path, options)` takes a snapshot and calls `Snapshot::backup`, which:

1. refuses a `path` that already exists (`Error::InvalidOption`);
2. creates a fresh store at `<path>.partial` with the source's `StoreMode` and, unless
   `BackupOptions::redundancy` says otherwise, its `Redundancy`;
3. walks the snapshot in chunks of 1024 entries, taking the pager lock only while it reads each
   chunk, so writers to the source interleave with the copy;
4. syncs the copy and renames `<path>.partial` to `path`.

`path` therefore only ever holds a complete backup; a backup that fails or is interrupted leaves at
most a `.partial` file or folder, which the next backup to the same path removes.

A backup is a logical copy: entries are re-inserted into a new tree, so the result is compacted
(no free pages) and every source page is checksum-verified on the way. It is a normal store; open it
with `Store::open`. To take several backups of the same instant, or to back up the state a task
just read, call `backup` on one `Snapshot`.
