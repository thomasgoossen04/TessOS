# g1-fs

`g1-fs` does the file system work `std` leaves out: watching for changes, replacing a file in one
step, walking a directory tree and locking files between processes. It does the job of `notify`,
`atomicwrites`, `walkdir` and `fs2`.

```rust
use g1::fs::{EntryKind, FileLock, walk, write_atomic};

# let dir = std::env::temp_dir().join(format!("g1-fs-docs-{}", std::process::id()));
let _lock = FileLock::exclusive(dir.join("lock"))?;
write_atomic(dir.join("notes/today.txt"), b"water the plants")?;

for entry in walk(&dir) {
    let entry = entry?;
    if entry.kind == EntryKind::File {
        assert!(entry.path.starts_with(&dir));
    }
}
# std::fs::remove_dir_all(&dir).ok();
# Ok::<(), g1::fs::Error>(())
```

## Watching

```rust,no_run
use g1::fs::{Change, Watcher};

let mut watcher = Watcher::new("content")?;
loop {
    let event = watcher.wait()?;
    if event.change != Change::Removed {
        println!("rebuild {}", event.path.display());
    }
}
# #[allow(unreachable_code)]
# Ok::<(), g1::fs::Error>(())
```

`Watcher::new(path)` watches a file, or a directory with everything below it. Events are read with
`wait`, `wait_timeout` or `try_next`; no thread is needed, and changes made between calls are kept
by the operating system.

- An `Event` is a path and `Created`, `Modified` or `Removed`. A rename is a removal and a
  creation. Only files and links are `Modified`.
- Events compare what is there now with what was there before, so several quick changes can arrive
  as one, and a file created and removed between two looks is not reported.
- Links inside a watched directory are reported as themselves and not followed.
- A watched file may be replaced, as `write_atomic` and most editors do, or removed and made
  again. A watched directory that is removed or renamed reports its contents removed, and nothing
  after that.

The watcher remembers every entry below the path and reads a directory again when something in it
changes, so its memory grows with the tree. On Linux it uses one inotify watch per directory; a
tree with more directories than `fs.inotify.max_user_watches` allows is an error. macOS uses
FSEvents and Windows `ReadDirectoryChangesW`.

## Atomic writes

`write_atomic(path, bytes)` writes a temporary file beside `path`, flushes it and renames it over,
so readers see the old contents or the new, never a part, also after a crash. It creates missing
directories, keeps the permissions of the file it replaces and writes through a symbolic link.

## Walking

`walk(root)` yields an `Entry` (`path`, `kind`, `depth`) for everything below `root`, each
directory before its contents and names in order. It reads directories as it goes. `skip_dir()`
after a directory leaves its contents out, which is how to ignore `target` or `.git`. An entry that
is an `Err` concerns one directory; the walk goes on.

`walk_with(root, options)` takes `WalkOptions`: `max_depth`, and `follow_links`, which treats links
as what they point to and does not enter a directory already on the way down.

## File locks

`FileLock::exclusive` and `FileLock::shared` wait for the lock; `try_exclusive` and `try_shared`
return `None` when it is taken. Dropping the value releases it, and so does the end of the process,
so a crash leaves no stale lock. The drop unlocks the file as well as closing it, because a duplicate
of it, such as the one a child process holds while it is being started, would keep the lock. The
locks are those of `std::fs::File`: between cooperating programs, on a file made for the purpose.
