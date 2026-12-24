//! Replacing a file in one step: write a temporary file beside it, then rename it over.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{Error, sys};

/// Replaces the file at `path` so that readers see the old contents or the new, never a part, also
/// after a crash. Missing directories are created, the permissions of an existing file are kept,
/// and a symbolic link stays one.
pub fn write_atomic(path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), Error> {
    let path = path.as_ref();
    replace(path, bytes).map_err(|cause| Error::io(path, cause))
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(dir)?;
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    name.push(format!(".{}-{count}.tmp", std::process::id()));
    let temporary = dir.join(name);

    let write = || {
        let mut file = fs::File::create_new(&temporary)?;
        if let Ok(old) = fs::metadata(&path) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)
    };
    let written = write();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written?;
    sys::sync_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;

    #[test]
    fn a_write_creates_directories_and_leaves_only_the_file() {
        let temp = Temp::new("atomic");
        let path = temp.0.join("a/b/file");
        write_atomic(&path, b"one").expect("writes");
        write_atomic(&path, b"two").expect("replaces");
        assert_eq!(fs::read(&path).expect("reads"), b"two");
        assert_eq!(fs::read_dir(temp.0.join("a/b")).expect("lists").count(), 1);
    }

    #[test]
    fn a_failed_write_names_the_path_and_cleans_up() {
        let temp = Temp::new("atomic-fail");
        fs::create_dir(temp.0.join("dir")).expect("creates");
        let error = write_atomic(temp.0.join("dir"), b"x").expect_err("is a directory");
        assert!(error.to_string().contains("dir"), "{error}");
        assert_eq!(fs::read_dir(&temp.0).expect("lists").count(), 1);
    }
}
