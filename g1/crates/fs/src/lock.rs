//! Locks between processes, held on a lock file.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;

use crate::Error;

/// A lock on a file, released on drop or when the process ends. The file is created if it is
/// missing and stays behind. Use a file that exists only to be locked: Windows denies other
/// handles the contents of a locked file.
#[derive(Debug)]
pub struct FileLock {
    file: File,
}

impl FileLock {
    /// Waits until no one else holds the lock.
    pub fn exclusive(path: impl AsRef<Path>) -> Result<FileLock, Error> {
        lock(path.as_ref(), File::lock)
    }

    /// Waits until no one holds the lock exclusively.
    pub fn shared(path: impl AsRef<Path>) -> Result<FileLock, Error> {
        lock(path.as_ref(), File::lock_shared)
    }

    /// `None` if someone else holds the lock.
    pub fn try_exclusive(path: impl AsRef<Path>) -> Result<Option<FileLock>, Error> {
        try_lock(path.as_ref(), File::try_lock)
    }

    /// `None` if someone holds the lock exclusively.
    pub fn try_shared(path: impl AsRef<Path>) -> Result<Option<FileLock>, Error> {
        try_lock(path.as_ref(), File::try_lock_shared)
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn open(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn lock(path: &Path, how: fn(&File) -> io::Result<()>) -> Result<FileLock, Error> {
    let locked = open(path).and_then(|file| how(&file).map(|()| file));
    locked
        .map(|file| FileLock { file })
        .map_err(|cause| Error::io(path, cause))
}

fn try_lock(
    path: &Path,
    how: fn(&File) -> Result<(), TryLockError>,
) -> Result<Option<FileLock>, Error> {
    let file = open(path).map_err(|cause| Error::io(path, cause))?;
    match how(&file) {
        Ok(()) => Ok(Some(FileLock { file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(cause)) => Err(Error::io(path, cause)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;

    #[test]
    fn exclusive_shuts_out_everyone_and_shared_only_writers() {
        let temp = Temp::new("lock");
        let path = temp.0.join("sub/lock");
        let held = FileLock::exclusive(&path).expect("locks");
        assert!(FileLock::try_exclusive(&path).expect("tries").is_none());
        assert!(FileLock::try_shared(&path).expect("tries").is_none());
        drop(held);

        let _reader = FileLock::shared(&path).expect("locks");
        assert!(FileLock::try_shared(&path).expect("tries").is_some());
        assert!(FileLock::try_exclusive(&path).expect("tries").is_none());
    }

    #[test]
    fn dropping_the_lock_releases_it_while_a_duplicate_of_its_file_is_open() {
        let temp = Temp::new("lock-duplicate");
        let path = temp.0.join("lock");
        let held = FileLock::exclusive(&path).expect("locks");
        let _duplicate = held.file.try_clone().expect("duplicates");
        drop(held);
        assert!(FileLock::try_exclusive(&path).expect("tries").is_some());
    }
}
