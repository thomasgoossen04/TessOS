//! Embedded, bitrot-resistant transactional database with key-value and ORM modes.
//!
//! Backed by a single copy-on-write B+tree with CRC32C Merkle-verified pointers, dual superblocks,
//! and optional mirror or XOR parity self-healing. The same tree holds named vector indexes
//! (exact k-NN), BM25 full-text indexes, and serves long-lived snapshots and online backups. See `docs/store/` for the full guide.

mod btree;
mod codec;
mod crc;
mod error;
mod model;
mod orm;
mod page_cache;
mod pager;
mod snapshot;
mod store;
mod text;
mod vector;

pub use codec::{Codec, FieldKind, FieldValue, Value, decode_row, encode_row};
pub use error::Error;
pub use g1_store_macros::Model;
pub use model::{Field, FieldArg, FieldDef, Id, IndexKind, Model, TableSchema};
pub use orm::{Filter, Order, Query, ReadTable, Table, TxTable};
pub use snapshot::{BackupOptions, BackupReport, Snapshot};
pub use store::{
    Durability, Kv, KvPair, ReadKv, ReadTx, Redundancy, ScrubReport, Store, StoreMode,
    StoreOptions, TxKv, WriteTx,
};
pub use text::{ReadText, Text, TextHit, TxText};
pub use vector::{Metric, Neighbor, ReadVectors, TxVectors, Vectors};

#[doc(hidden)]
pub use model::find_field as __find_field;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/store/index.md")]
struct DocsStore;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/store/search.md")]
struct DocsSearch;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/store/backup.md")]
struct DocsBackup;
