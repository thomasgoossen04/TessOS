# File system

The fs block watches files, replaces them in one step, walks directory trees and locks files
between processes, with one API on Linux, macOS and Windows.

- Taking an exclusive lock on a directory.
- Writing files atomically.
- Printing the changes a watcher reports, including those in a new subdirectory.
- Walking the tree that results.

Run `cargo run -p example-fs`. It works in a temporary directory and removes it.

See the [fs guide](../../docs/fs/index.md).
