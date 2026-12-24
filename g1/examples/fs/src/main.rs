//! Locks a directory, writes files into it, reports what a watcher saw and walks the result.

#![allow(clippy::print_stdout)]

use std::time::Duration;

use g1::fs::{FileLock, Watcher, walk, write_atomic};

fn main() -> Result<(), g1::fs::Error> {
    let dir = std::env::temp_dir().join(format!("g1-example-fs-{}", std::process::id()));
    let content = dir.join("content");
    let lock = FileLock::try_exclusive(dir.join("lock"))?;
    assert!(lock.is_some(), "the directory is this process's own");

    write_atomic(content.join("index.md"), b"# Home")?;
    let mut watcher = Watcher::new(&content)?;
    write_atomic(content.join("index.md"), b"# Home\n\nWelcome.")?;
    write_atomic(content.join("posts/first.md"), b"# First")?;

    while let Some(event) = watcher.wait_timeout(Duration::from_millis(200))? {
        let path = event.path.strip_prefix(&content).unwrap_or(&event.path);
        println!("{:?} {}", event.change, path.display());
    }
    for entry in walk(&content) {
        let entry = entry?;
        let name = entry.path.file_name().unwrap_or_default();
        let indent = entry.depth * 2;
        println!("{:indent$}{}", "", name.display());
    }
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
