---
name: g1-store
description: Working with g1-store (and g1-store-macros) - embedded, synchronous, bitrot-resistant transactional database with CoW B+tree storage, CRC32C Merkle checks, DetectOnly/Mirror/Parity redundancy, KV (with buckets and typed Codec helpers), and ORM (Model, #[derive(Model)], typed Field filters, Query, secondary/unique indexes), vector indexes (exact k-NN over embeddings), BM25 full-text search, snapshots and online backup. Use when using g1::store or changing anything in crates/store or crates/store-macros.
---

# g1-store

Embedded, synchronous, transactional database with zero external dependencies. Users reach it as
`g1::store` (behind the optional `store` feature) or directly via `g1-store`. User-facing docs live
in `docs/store/index.md`.

## What's in it

| Item | For | File | Docs |
|---|---|---|---|
| `Store`, `StoreOptions`, `StoreMode`, `Durability`, `Redundancy`, `ScrubReport` | store handle, configuration, transactions, scrubbing | `store/src/store.rs` | `index.md` |
| `ReadTx`, `WriteTx` | snapshot read and atomic write transactions | `store/src/store.rs` | `index.md` |
| `Kv`, `ReadKv`, `TxKv` | raw and typed key-value access, named buckets, scans | `store/src/store.rs` | `index.md` |
| `Table`, `ReadTable`, `TxTable`, `Query`, `Filter`, `Order` | ORM tables and index-aware query builder | `store/src/orm.rs` | `index.md` |
| `Model`, `Id`, `Field`, `FieldArg`, `FieldDef`, `TableSchema`, `IndexKind` | ORM traits, schema metadata, typed column handles | `store/src/model.rs` | `index.md` |
| `Codec`, `FieldKind`, `FieldValue`, `Value`, `encode_row`, `decode_row` | binary row codec and order-preserving key encoding | `store/src/codec.rs` | `index.md` |
| `#[derive(Model)]` | derives `Model`, `Codec`, and `Field` constants | `store-macros/src/lib.rs` | `index.md` |
| `Vectors`, `ReadVectors`, `TxVectors`, `Metric`, `Neighbor` | named vector indexes, exact k-NN search | `store/src/vector.rs` | `search.md` |
| `Text`, `ReadText`, `TxText`, `TextHit` | named full-text indexes, BM25 search | `store/src/text.rs` | `search.md` |
| `Snapshot`, `BackupOptions`, `BackupReport` | pinned point-in-time views, online backup | `store/src/snapshot.rs` | `backup.md` |
| `Error` | crate error enum via `g1_core::error!` | `store/src/error.rs` | `index.md` |

## When to use what

- Memory recall by meaning: `store.vectors(name)` with the ORM row id as the vector id, then load
  the rows. By keywords: `store.text(name)`. Both, merged by rank: see `docs/store/search.md`.
- Keep vector/text index updates in the same `Store::write` as the row they describe
  (`tx.table::<T>()`, `tx.vectors(..)`, `tx.text(..)`) so they never drift apart.
- A view that must outlive several commits (a long export, a consistent multi-step read):
  `Store::snapshot`. A copy on disk: `Store::backup`, or `Snapshot::backup` for an exact instant.

## How it's built

- **Pager & redundancy (`pager.rs`).** Fixed 4 KiB pages (`PAGE_SIZE = 4096`). Pages 0 and 1 are
  alternating superblocks (`generation % 2`) containing magic, version, mode, redundancy,
  generation, root pointer, `total_pages`, free-list pointer, and a CRC32C checksum. `DetectOnly`
  uses a single file; `Mirror` uses a folder (`data.g1s` + `mirror.g1s`); `Parity { stripe }`
  (`2..=64`) uses a folder (`data.g1s` + `parity.g1s`, where `parity.g1s` pages 0–1 mirror the
  superblocks and page `2 + s` holds the XOR parity of data pages in stripe `s`). Uses
  `std::fs::File::try_lock` for exclusive cross-process locking. `LockedFile` unlocks on drop:
  the lock belongs to the open file description, which a child shares from `fork` until `exec`, so
  closing the handle alone can leave the path `Locked` for the next open.
- **Checksums (`crc.rs`).** CRC32C via SSE4.2 (`_mm_crc32_u64`) or AArch64 `__crc32cd`, chosen by
  runtime feature detection, falling back to slicing-by-8 tables. `#[cfg(target_arch)]` lives only
  there (it is not OS-specific, so it is not a `sys/` concern). A unit test checks the hardware
  and portable paths agree on every length class.
- **Page cache (`page_cache.rs`).** CLOCK cache of verified pages keyed by `page_id`, each slot
  tagged with the CRC it was verified against; `get` must name the same CRC. `Pager::read_verified`
  consults it; `read_verified_from_disk` bypasses it and is what `scrub` uses. `raw_write_data`
  forgets the page, and `Pager::commit` inserts every dirty page it writes. Sized by
  `StoreOptions::cache_bytes` (default 64 MiB, set in `Pager::open`; in-memory and backup
  destination stores use 0).
- **CoW B+tree (`btree.rs`).** Every pointer (`PagePtr`) stores `(page_id, crc, generation)`.
  Reads verify CRC32C (healing transparently on `Mirror`/`Parity` mismatches) and page generation.
  Keys are capped at 1024 bytes; values over 512 bytes spill into checksummed overflow page chains.
  `WriteBatch` buffers dirty pages in a `BTreeMap` and never reuses pages freed during the active
  generation (protecting the previous superblock generation on crash). Free page IDs are persisted
  in a CoW linked list (`KIND_FREE_LIST`). Pages the batch itself allocated and then freed go to
  `own_free` and are always reusable (no reader can see them).
- **Hot paths (`btree.rs`).** `tree_get` walks raw page bytes (`internal_child`, `leaf_lookup`)
  without decoding nodes. `insert_node` splices a leaf in place (`leaf_upsert_in_place`) when the
  result fits, and patches the child pointer plus header generation of an internal node in place
  when the child did not split; both produce byte-for-byte what `LeafNode::encode` /
  `InternalNode::encode` would (a unit test checks the leaf case). Splits and deletes decode.
- **Keyspace prefixes.** Default KV uses `k:`; named buckets use `b:<name>\0`; table schemas use
  `ms:<table>`; auto-increment counters use `mq:<table>`; rows use `t:<table>\0<pk>`; secondary
  indexes use `i:<table>\0<field>\0<ordered_val><pk>` with `<pk>` as the value; vector indexes use `vm:`
  and `v:`, full-text indexes `fs:`, `fd:` and `fp:` (see `docs/store/search.md`).
- **Vector indexes (`vector.rs`).** Values are `[norm f32][components f32...]`; `vm:<name>` holds
  `[dims u32][version u64]`, written by the first `set`, bumped by every `set` and successful
  `remove`, and never deleted (an emptied index keeps it). Search is exact over a
  `VectorCache` entry (flat `ids`/`norms`/`data` arrays + id→slot map, tagged with a version),
  scored with 8-lane accumulators and `g1_core::parallel_chunks` above 64 Ki floats; a bounded
  max-heap per chunk keeps the best `k` (ties: smaller id wins).
  Cache invariants: committed history is linear and each change bumps the version by one, so a
  committed `(name, version)` names one exact vector set. Entries are only *inserted* by searches
  on committed roots (`ReadVectors`, `committed: true`), never by `TxVectors` (its uncommitted
  versions may be rolled back and reused). `TxVectors` logs `VectorChange`s (only for indexes the
  cache holds) into `WriteTx::vector_log`; `Store::write` applies them after a successful commit,
  and an entry whose version is not exactly `change.version - 1` is dropped. A search never
  replaces a cached entry with an older version (snapshots).
- **Full-text indexes (`text.rs`).** `fp:<name>\0<term>\0<id BE>` postings carry `[tf][doc len]`
  so BM25 needs no per-document lookups; df is the posting range's length. `fd:` doc records list
  the doc's distinct terms so `set`/`remove` can delete its postings; `fs:` holds doc count and
  total length and is removed when the last doc goes. Terms are alphanumeric runs, lowercased,
  at most 64 bytes, so they never contain the `\0` separator.
- **Snapshots (`snapshot.rs`).** `Store::pinned` counts live `Snapshot`s. `Store::write` reads it
  under the `head` write lock (snapshots are created under the `head` read lock, so no race) and
  passes `reuse_pages = pinned == 0` to `WriteBatch::new`. With reuse off, `alloc_and_write` and
  `write_free_list` only append, so no page reachable from a pinned root is overwritten; freed ids
  stay on the free list and become reusable after the last snapshot drops. `Snapshot::read` takes
  only the pager lock.
- **Backup (`snapshot.rs`).** Logical copy: `tree_scan_limit` reads 1024 entries per pager-lock
  hold, inserts them into a fresh `Durability::Relaxed` store at `<path>.partial`, syncs, drops it
  (releasing its file lock) and renames it to `path`. `path` must not exist.
- **Concurrency (`store.rs`).** `head: g1_core::RwLock<Head>` guards the active root and generation;
  `pager: g1_core::Mutex<Pager>` guards I/O and read-time healing; the vector cache has its own
  mutex. Lock order is always `head`, then `pager`, then the vector cache.
- **ORM & codec (`codec.rs`, `model.rs`, `orm.rs`).** Rows are stored as tagged `(name, Value)`
  pairs for additive schema evolution. Index keys use order-preserving encoding (sign-flipped BE
  `i64`, sortable IEEE-754 `f64`, NUL-escaped strings/bytes). `FieldArg<V>` lets unsuffixed integer
  literals infer exact integer types (`User::AGE.ge(18)`) and lets `&str` match `String`.
  `Query<T>` is a single non-recursive struct so compile times stay low.
- **Derive macro (`store-macros`).** Hand-written against `proc_macro` with no `syn`/`quote`/
  `proc-macro2`. Defaults to `::g1::store` and accepts `#[store(crate = <path>)]`. Uses
  `std::sync::OnceLock` + `Box::leak` once per model type to return `TableSchema` by value.
  Calls hidden `__find_field` on the store crate root.

## Changing it

- Keep `#[cfg(target_os = ...)]` out of `g1-store` (or isolate it under `src/sys/`).
- Keep `docs/store/index.md` included as a doctest in `crates/store/src/lib.rs`.
- Do not change the keyspace prefix format, superblock offsets, or `Value::encode_ordered` without
  updating format version handling and tests.
- `std::sync::Mutex` is unfair: a thread committing in a tight loop can starve a backup's
  per-chunk lock acquisitions. Tests that race a writer against a backup bound the writer's rounds.
- Benchmark in a release build and A/B against the previous code in the same run: the machine is
  often shared, and absolute timings drift by 30% or more. Range-indexed slices in the per-entry
  lookup loop measured ~25% slower than `buf.get(..)` with explicit offsets.
- A change to the leaf or internal page format must update the in-place paths and their test.
- Any new reader that holds a root across commits must go through `Snapshot` (or bump `pinned`);
  otherwise freed pages it still reads can be reused under it.
- Run the checks that fit the change before committing (see [build-and-test](../build-and-test/SKILL.md)).
