//! Long-lived point-in-time snapshots and online backups.
//!
//! A `Snapshot` pins the root of one committed generation. While any snapshot is alive, commits
//! append new pages instead of reusing freed ones, so every page the pinned root reaches stays
//! unchanged on disk. A backup walks a snapshot in chunks, taking the pager lock once per chunk,
//! and writes the entries into a fresh store that is renamed into place once complete.

use std::fs;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::btree::tree_scan_limit;
use crate::error::Error;
use crate::pager::PagePtr;
use crate::store::{Durability, ReadTx, Redundancy, Store, StoreMode, StoreOptions};

const BACKUP_CHUNK: usize = 1024;

/// Options for `Store::backup` and `Snapshot::backup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackupOptions {
    /// Redundancy of the backup; `None` keeps the source store's.
    pub redundancy: Option<Redundancy>,
}

/// Summary returned by a finished backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackupReport {
    /// The source generation the backup holds.
    pub generation: u64,
    /// Number of B+tree entries copied (KV pairs, rows, index entries, vectors, postings).
    pub entries: u64,
}

/// A consistent, read-only view of the store as of one commit, from `Store::snapshot`.
///
/// Writes to the store go on while a snapshot is held and are not visible through it. Pages freed
/// while any snapshot is alive are not reused until the last one is dropped, so the file grows
/// meanwhile.
pub struct Snapshot<'a> {
    store: &'a Store,
    mode: StoreMode,
    redundancy: Redundancy,
    root: PagePtr,
    generation: u64,
}

impl<'a> Snapshot<'a> {
    pub(crate) fn pin(
        store: &'a Store,
        mode: StoreMode,
        redundancy: Redundancy,
        root: PagePtr,
        generation: u64,
    ) -> Self {
        store.pinned.fetch_add(1, Ordering::AcqRel);
        Self {
            store,
            mode,
            redundancy,
            root,
            generation,
        }
    }
}

impl Snapshot<'_> {
    /// The commit generation this snapshot sees; each committed write transaction adds one.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Runs a read transaction against this snapshot. Only blocks writers for the duration of
    /// individual page reads.
    pub fn read<R>(&self, f: impl FnOnce(&mut ReadTx<'_>) -> Result<R, Error>) -> Result<R, Error> {
        let mut pager = self.store.pager.lock();
        let mut tx = ReadTx {
            mode: self.mode,
            root: self.root,
            pager: &mut pager,
            vector_cache: &self.store.vector_cache,
        };
        f(&mut tx)
    }

    /// Copies this snapshot into a new store at `path`, which must not exist yet.
    ///
    /// The copy is built next to `path` under `<name>.partial` and renamed to `path` once it is
    /// complete and synced, so `path` only ever holds a whole backup. Writers to the source store
    /// are blocked only while each chunk of entries is read.
    pub fn backup(
        &self,
        path: impl AsRef<Path>,
        options: BackupOptions,
    ) -> Result<BackupReport, Error> {
        backup_inner(self, path.as_ref(), options)
    }
}

impl Drop for Snapshot<'_> {
    fn drop(&mut self) {
        self.store.pinned.fetch_sub(1, Ordering::AcqRel);
    }
}

fn backup_inner(
    snapshot: &Snapshot<'_>,
    path: &Path,
    options: BackupOptions,
) -> Result<BackupReport, Error> {
    if path.exists() {
        return Err(Error::InvalidOption {
            detail: format!("backup destination `{}` already exists", path.display()),
        });
    }
    let partial = partial_path(path)?;
    remove_path(&partial)?;
    let result = copy_into(snapshot, &partial, options);
    if result.is_err() {
        let _ = remove_path(&partial);
        return result;
    }
    fs::rename(&partial, path)?;
    result
}

fn copy_into(
    snapshot: &Snapshot<'_>,
    dest_path: &Path,
    options: BackupOptions,
) -> Result<BackupReport, Error> {
    let dest = Store::open(
        dest_path,
        StoreOptions {
            mode: snapshot.mode,
            redundancy: options.redundancy.unwrap_or(snapshot.redundancy),
            durability: Durability::Relaxed,
            cache_bytes: 0,
        },
    )?;
    let mut entries = 0u64;
    let mut cursor: Option<Vec<u8>> = None;
    let mut chunk = Vec::with_capacity(BACKUP_CHUNK);
    loop {
        chunk.clear();
        {
            let mut pager = snapshot.store.pager.lock();
            let start = cursor.as_deref().map_or(Bound::Unbounded, Bound::Excluded);
            tree_scan_limit(
                &mut *pager,
                snapshot.root,
                start,
                Bound::Unbounded,
                BACKUP_CHUNK,
                &mut chunk,
            )?;
        }
        if chunk.is_empty() {
            break;
        }
        dest.write(|tx| {
            for (key, value) in &chunk {
                tx.batch.set(key, value)?;
            }
            Ok(())
        })?;
        entries += chunk.len() as u64;
        if chunk.len() < BACKUP_CHUNK {
            break;
        }
        cursor = chunk.pop().map(|(key, _)| key);
    }
    dest.sync()?;
    Ok(BackupReport {
        generation: snapshot.generation,
        entries,
    })
}

fn partial_path(path: &Path) -> Result<PathBuf, Error> {
    let Some(name) = path.file_name() else {
        return Err(Error::InvalidOption {
            detail: format!("backup destination `{}` has no file name", path.display()),
        });
    };
    let mut partial = name.to_os_string();
    partial.push(".partial");
    Ok(path.with_file_name(partial))
}

fn remove_path(path: &Path) -> Result<(), Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
        Ok(_) => fs::remove_file(path)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(Error::Io { source: err }),
    }
    Ok(())
}
