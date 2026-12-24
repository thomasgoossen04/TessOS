//! File metadata shared by Linux and macOS.

use std::fs::{File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Changes when the file is written or replaced.
pub(crate) type Stamp = (i64, i64, u64, u64);

pub(crate) fn stamp(file: &Metadata) -> Stamp {
    (file.mtime(), file.mtime_nsec(), file.len(), file.ino())
}

/// Makes a rename in `dir` survive a crash.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}
