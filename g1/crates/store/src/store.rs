//! Public `Store` handle, options, ACID transactions, and key-value interfaces.

use std::marker::PhantomData;
use std::ops::{Bound, RangeBounds};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use g1_core::{Mutex, RwLock};

use crate::btree::{WriteBatch, prefix_end, scrub_store, tree_get, tree_scan};
use crate::codec::Codec;
use crate::error::Error;
use crate::model::Model;
use crate::orm::{ReadTable, Table, TxTable};
use crate::pager::{DEFAULT_PARITY_STRIPE, PagePtr, Pager};
use crate::snapshot::{BackupOptions, BackupReport, Snapshot};
use crate::text::{ReadText, Text, TxText};
use crate::vector::{ReadVectors, TxVectors, VectorCache, VectorChange, Vectors};

/// A key-value pair returned by range and prefix scans.
pub type KvPair = (Vec<u8>, Vec<u8>);

/// Which interfaces a `Store` exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoreMode {
    #[default]
    Both,
    Kv,
    Orm,
}

/// Bitrot protection level. `DetectOnly` uses a single file; `Mirror` and `Parity` use a directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Redundancy {
    #[default]
    DetectOnly,
    Mirror,
    Parity {
        /// Number of data pages per XOR parity page (2..=64).
        stripe: u16,
    },
}

impl Redundancy {
    pub const fn parity_default() -> Self {
        Self::Parity {
            stripe: DEFAULT_PARITY_STRIPE,
        }
    }
}

/// Disk flush policy applied on commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Durability {
    #[default]
    Full,
    Relaxed,
}

/// Configuration passed to `Store::open` or `Store::in_memory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreOptions {
    pub mode: StoreMode,
    pub redundancy: Redundancy,
    pub durability: Durability,
    /// Memory for checksum-verified pages kept between reads of a file-backed store, in bytes;
    /// `0` reads every page from disk. In-memory stores ignore it.
    pub cache_bytes: usize,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            mode: StoreMode::default(),
            redundancy: Redundancy::default(),
            durability: Durability::default(),
            cache_bytes: 64 << 20,
        }
    }
}

/// Summary returned by `Store::scrub`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrubReport {
    pub pages_checked: u64,
    pub repaired: u64,
    pub unrecoverable: u64,
}

struct Head {
    mode: StoreMode,
    redundancy: Redundancy,
    root: PagePtr,
    generation: u64,
}

/// Embedded, transactional, bitrot-resistant store supporting KV and ORM access.
pub struct Store {
    head: RwLock<Head>,
    pub(crate) pager: Mutex<Pager>,
    pub(crate) pinned: AtomicUsize,
    pub(crate) vector_cache: VectorCache,
}

impl Store {
    /// Opens an existing store or creates one at `path`.
    ///
    /// Existing stores retain their stored `StoreMode` and `Redundancy`.
    pub fn open(path: impl AsRef<Path>, options: StoreOptions) -> Result<Self, Error> {
        open_inner(path.as_ref(), options)
    }

    pub fn in_memory(options: StoreOptions) -> Result<Self, Error> {
        let pager = Pager::in_memory(options)?;
        Ok(from_pager(pager))
    }

    pub fn mode(&self) -> StoreMode {
        self.head.read().mode
    }

    pub fn redundancy(&self) -> Redundancy {
        self.head.read().redundancy
    }

    pub fn kv(&self) -> Result<Kv<'_>, Error> {
        self.require_kv()?;
        Ok(Kv {
            store: self,
            prefix: b"k:".to_vec(),
        })
    }

    pub fn bucket(&self, name: &str) -> Result<Kv<'_>, Error> {
        self.require_kv()?;
        Ok(Kv {
            store: self,
            prefix: bucket_prefix(name),
        })
    }

    pub fn table<T: Model>(&self) -> Result<Table<'_, T>, Error> {
        self.require_orm()?;
        Ok(Table {
            store: self,
            _marker: PhantomData,
        })
    }

    /// Opens the named vector index, which exists once a vector is stored in it.
    pub fn vectors(&self, name: &str) -> Vectors<'_> {
        Vectors {
            store: self,
            name: name.to_owned(),
        }
    }

    /// Opens the named full-text index, which exists once a document is stored in it.
    pub fn text(&self, name: &str) -> Text<'_> {
        Text {
            store: self,
            name: name.to_owned(),
        }
    }

    /// Pins the latest commit as a long-lived, read-only `Snapshot`.
    pub fn snapshot(&self) -> Snapshot<'_> {
        let head = self.head.read();
        Snapshot::pin(self, head.mode, head.redundancy, head.root, head.generation)
    }

    /// Copies the latest commit into a new store at `path` while writes go on.
    /// See `Snapshot::backup`.
    pub fn backup(
        &self,
        path: impl AsRef<Path>,
        options: BackupOptions,
    ) -> Result<BackupReport, Error> {
        self.snapshot().backup(path, options)
    }

    /// The generation of the latest commit; each committed write transaction adds one.
    pub fn generation(&self) -> u64 {
        self.head.read().generation
    }

    /// Runs a consistent, read-only snapshot transaction.
    pub fn read<R>(&self, f: impl FnOnce(&mut ReadTx<'_>) -> Result<R, Error>) -> Result<R, Error> {
        let snap = self.head.read();
        let mut pager = self.pager.lock();
        let mut tx = ReadTx {
            mode: snap.mode,
            root: snap.root,
            pager: &mut pager,
            vector_cache: &self.vector_cache,
        };
        f(&mut tx)
    }

    /// Runs an atomic read-write transaction. Returning `Err` discards all writes.
    pub fn write<R>(
        &self,
        f: impl FnOnce(&mut WriteTx<'_, '_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let mut snap = self.head.write();
        let mut pager = self.pager.lock();
        let reuse_pages = self.pinned.load(Ordering::Acquire) == 0;
        let mut batch = WriteBatch::new(&mut pager, reuse_pages);
        let mut vector_log = Vec::new();
        let result = {
            let mut tx = WriteTx {
                mode: snap.mode,
                batch: &mut batch,
                vector_cache: &self.vector_cache,
                vector_log: &mut vector_log,
            };
            f(&mut tx)
        };
        match result {
            Ok(value) => {
                batch.commit()?;
                self.vector_cache.apply(vector_log);
                snap.root = pager.superblock.root;
                snap.generation = pager.superblock.generation;
                Ok(value)
            }
            Err(err) => Err(err),
        }
    }

    /// Verifies every live page, superblock, and redundancy block, repairing what it can.
    pub fn scrub(&self) -> Result<ScrubReport, Error> {
        let _snap = self.head.write();
        let mut pager = self.pager.lock();
        scrub_store(&mut pager)
    }

    pub fn sync(&self) -> Result<(), Error> {
        let mut pager = self.pager.lock();
        pager.sync()
    }

    fn require_kv(&self) -> Result<(), Error> {
        if matches!(self.mode(), StoreMode::Orm) {
            return Err(Error::ModeDisabled { mode: "kv" });
        }
        Ok(())
    }

    fn require_orm(&self) -> Result<(), Error> {
        if matches!(self.mode(), StoreMode::Kv) {
            return Err(Error::ModeDisabled { mode: "orm" });
        }
        Ok(())
    }
}

fn open_inner(path: &Path, options: StoreOptions) -> Result<Store, Error> {
    let pager = Pager::open(path, options)?;
    Ok(from_pager(pager))
}

fn from_pager(pager: Pager) -> Store {
    let sb = pager.superblock;
    Store {
        head: RwLock::new(Head {
            mode: sb.mode,
            redundancy: sb.redundancy,
            root: sb.root,
            generation: sb.generation,
        }),
        pager: Mutex::new(pager),
        pinned: AtomicUsize::new(0),
        vector_cache: VectorCache::default(),
    }
}

/// Snapshot read transaction passed to `Store::read`.
pub struct ReadTx<'a> {
    pub(crate) mode: StoreMode,
    pub(crate) root: PagePtr,
    pub(crate) pager: &'a mut Pager,
    pub(crate) vector_cache: &'a VectorCache,
}

impl ReadTx<'_> {
    pub fn kv(&mut self) -> Result<ReadKv<'_>, Error> {
        if matches!(self.mode, StoreMode::Orm) {
            return Err(Error::ModeDisabled { mode: "kv" });
        }
        Ok(ReadKv {
            pager: self.pager,
            root: self.root,
            prefix: b"k:".to_vec(),
        })
    }

    pub fn bucket(&mut self, name: &str) -> Result<ReadKv<'_>, Error> {
        if matches!(self.mode, StoreMode::Orm) {
            return Err(Error::ModeDisabled { mode: "kv" });
        }
        Ok(ReadKv {
            pager: self.pager,
            root: self.root,
            prefix: bucket_prefix(name),
        })
    }

    pub fn vectors(&mut self, name: &str) -> ReadVectors<'_> {
        ReadVectors {
            pager: self.pager,
            root: self.root,
            cache: self.vector_cache,
            name: name.to_owned(),
        }
    }

    pub fn text(&mut self, name: &str) -> ReadText<'_> {
        ReadText {
            pager: self.pager,
            root: self.root,
            name: name.to_owned(),
        }
    }

    pub fn table<T: Model>(&mut self) -> Result<ReadTable<'_, '_, T>, Error> {
        if matches!(self.mode, StoreMode::Kv) {
            return Err(Error::ModeDisabled { mode: "orm" });
        }
        Ok(ReadTable {
            pager: self.pager,
            root: self.root,
            _marker: PhantomData,
        })
    }
}

/// Atomic read-write transaction passed to `Store::write`.
pub struct WriteTx<'a, 'b> {
    mode: StoreMode,
    pub(crate) batch: &'a mut WriteBatch<'b>,
    vector_cache: &'a VectorCache,
    vector_log: &'a mut Vec<VectorChange>,
}

impl<'b> WriteTx<'_, 'b> {
    pub fn kv(&mut self) -> Result<TxKv<'_, 'b>, Error> {
        if matches!(self.mode, StoreMode::Orm) {
            return Err(Error::ModeDisabled { mode: "kv" });
        }
        Ok(TxKv {
            batch: self.batch,
            prefix: b"k:".to_vec(),
        })
    }

    pub fn bucket(&mut self, name: &str) -> Result<TxKv<'_, 'b>, Error> {
        if matches!(self.mode, StoreMode::Orm) {
            return Err(Error::ModeDisabled { mode: "kv" });
        }
        Ok(TxKv {
            batch: self.batch,
            prefix: bucket_prefix(name),
        })
    }

    pub fn vectors(&mut self, name: &str) -> TxVectors<'_, 'b> {
        TxVectors {
            batch: self.batch,
            cache: self.vector_cache,
            log: self.vector_log,
            name: name.to_owned(),
        }
    }

    pub fn text(&mut self, name: &str) -> TxText<'_, 'b> {
        TxText {
            batch: self.batch,
            name: name.to_owned(),
        }
    }

    pub fn table<T: Model>(&mut self) -> Result<TxTable<'_, 'b, T>, Error> {
        if matches!(self.mode, StoreMode::Kv) {
            return Err(Error::ModeDisabled { mode: "orm" });
        }
        Ok(TxTable {
            batch: self.batch,
            _marker: PhantomData,
        })
    }
}

/// Auto-committing key-value view over a `Store` or named bucket.
pub struct Kv<'a> {
    store: &'a Store,
    prefix: Vec<u8>,
}

impl Kv<'_> {
    pub fn get(&self, key: impl AsRef<[u8]>) -> Result<Option<Vec<u8>>, Error> {
        let full = join_key(&self.prefix, key.as_ref());
        self.store.read(|tx| tree_get(tx.pager, tx.root, &full))
    }

    pub fn set(&self, key: impl AsRef<[u8]>, value: impl AsRef<[u8]>) -> Result<(), Error> {
        let full = join_key(&self.prefix, key.as_ref());
        let val = value.as_ref();
        self.store.write(|tx| tx.batch.set(&full, val))
    }

    pub fn remove(&self, key: impl AsRef<[u8]>) -> Result<bool, Error> {
        let full = join_key(&self.prefix, key.as_ref());
        self.store.write(|tx| tx.batch.remove(&full))
    }

    pub fn get_typed<V: Codec>(&self, key: impl AsRef<[u8]>) -> Result<Option<V>, Error> {
        let Some(bytes) = self.get(key)? else {
            return Ok(None);
        };
        Ok(Some(V::decode(&bytes)?))
    }

    pub fn set_typed<V: Codec>(&self, key: impl AsRef<[u8]>, value: &V) -> Result<(), Error> {
        let bytes = value.to_bytes()?;
        self.set(key, bytes)
    }

    pub fn scan_prefix(&self, prefix: impl AsRef<[u8]>) -> Result<Vec<KvPair>, Error> {
        let full = join_key(&self.prefix, prefix.as_ref());
        let end = prefix_end(&full);
        let strip = self.prefix.len();
        self.store.read(|tx| {
            let mut out = Vec::new();
            tree_scan(
                tx.pager,
                tx.root,
                Bound::Included(&full),
                end.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
                &mut out,
            )?;
            Ok(strip_prefix(out, strip))
        })
    }

    pub fn scan_range<K, R>(&self, range: R) -> Result<Vec<KvPair>, Error>
    where
        K: AsRef<[u8]>,
        R: RangeBounds<K>,
    {
        let (start, end) = prefixed_bounds(&self.prefix, range);
        let strip = self.prefix.len();
        self.store.read(|tx| {
            let mut out = Vec::new();
            tree_scan(
                tx.pager,
                tx.root,
                as_slice_bound(&start),
                as_slice_bound(&end),
                &mut out,
            )?;
            Ok(strip_prefix(out, strip))
        })
    }
}

/// Read-only key-value view inside `Store::read`.
pub struct ReadKv<'a> {
    pager: &'a mut Pager,
    root: PagePtr,
    prefix: Vec<u8>,
}

impl ReadKv<'_> {
    pub fn get(&mut self, key: impl AsRef<[u8]>) -> Result<Option<Vec<u8>>, Error> {
        let full = join_key(&self.prefix, key.as_ref());
        tree_get(self.pager, self.root, &full)
    }

    pub fn get_typed<V: Codec>(&mut self, key: impl AsRef<[u8]>) -> Result<Option<V>, Error> {
        let Some(bytes) = self.get(key)? else {
            return Ok(None);
        };
        Ok(Some(V::decode(&bytes)?))
    }

    pub fn scan_prefix(&mut self, prefix: impl AsRef<[u8]>) -> Result<Vec<KvPair>, Error> {
        let full = join_key(&self.prefix, prefix.as_ref());
        let end = prefix_end(&full);
        let mut out = Vec::new();
        tree_scan(
            self.pager,
            self.root,
            Bound::Included(&full),
            end.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
            &mut out,
        )?;
        Ok(strip_prefix(out, self.prefix.len()))
    }
}

/// Read-write key-value view inside `Store::write`.
pub struct TxKv<'a, 'b> {
    batch: &'a mut WriteBatch<'b>,
    prefix: Vec<u8>,
}

impl TxKv<'_, '_> {
    pub fn get(&mut self, key: impl AsRef<[u8]>) -> Result<Option<Vec<u8>>, Error> {
        let full = join_key(&self.prefix, key.as_ref());
        self.batch.get(&full)
    }

    pub fn set(&mut self, key: impl AsRef<[u8]>, value: impl AsRef<[u8]>) -> Result<(), Error> {
        let full = join_key(&self.prefix, key.as_ref());
        self.batch.set(&full, value.as_ref())
    }

    pub fn remove(&mut self, key: impl AsRef<[u8]>) -> Result<bool, Error> {
        let full = join_key(&self.prefix, key.as_ref());
        self.batch.remove(&full)
    }

    pub fn get_typed<V: Codec>(&mut self, key: impl AsRef<[u8]>) -> Result<Option<V>, Error> {
        let Some(bytes) = self.get(key)? else {
            return Ok(None);
        };
        Ok(Some(V::decode(&bytes)?))
    }

    pub fn set_typed<V: Codec>(&mut self, key: impl AsRef<[u8]>, value: &V) -> Result<(), Error> {
        let bytes = value.to_bytes()?;
        self.set(key, bytes)
    }
}

fn bucket_prefix(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 + name.len());
    out.extend_from_slice(b"b:");
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out
}

fn join_key(prefix: &[u8], key: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(prefix.len() + key.len());
    out.extend_from_slice(prefix);
    out.extend_from_slice(key);
    out
}

fn strip_prefix(entries: Vec<(Vec<u8>, Vec<u8>)>, len: usize) -> Vec<(Vec<u8>, Vec<u8>)> {
    entries
        .into_iter()
        .map(|(k, v)| (k[len..].to_vec(), v))
        .collect()
}

fn prefixed_bounds<K: AsRef<[u8]>, R: RangeBounds<K>>(
    prefix: &[u8],
    range: R,
) -> (Bound<Vec<u8>>, Bound<Vec<u8>>) {
    let start = match range.start_bound() {
        Bound::Included(k) => Bound::Included(join_key(prefix, k.as_ref())),
        Bound::Excluded(k) => Bound::Excluded(join_key(prefix, k.as_ref())),
        Bound::Unbounded => Bound::Included(prefix.to_vec()),
    };
    let end = match range.end_bound() {
        Bound::Included(k) => Bound::Included(join_key(prefix, k.as_ref())),
        Bound::Excluded(k) => Bound::Excluded(join_key(prefix, k.as_ref())),
        Bound::Unbounded => prefix_end(prefix).map_or(Bound::Unbounded, Bound::Excluded),
    };
    (start, end)
}

fn as_slice_bound(bound: &Bound<Vec<u8>>) -> Bound<&[u8]> {
    match bound {
        Bound::Included(v) => Bound::Included(v.as_slice()),
        Bound::Excluded(v) => Bound::Excluded(v.as_slice()),
        Bound::Unbounded => Bound::Unbounded,
    }
}
