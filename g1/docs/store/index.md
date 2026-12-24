# g1-store

`g1-store` is an embedded, synchronous, transactional database with zero external dependencies. It
supports both key-value (KV) and ORM access in the same store, and protects stored data against
silent corruption (bitrot) using CRC32C Merkle-verified pointers, dual superblocks, and optional
mirror or XOR parity self-healing.

Enable it through the umbrella `g1` crate with `features = ["store"]` (`g1::store`), or depend on
`g1-store` directly.

This page covers the storage engine, KV, ORM and transactions. The other pages:

- [search.md](search.md): named vector indexes (exact k-NN over embeddings) and BM25 full-text
  indexes, for memory recall and keyword search.
- [backup.md](backup.md): long-lived snapshots and online backups taken while writes go on.

## Storage engine and layout

Both KV and ORM data share one copy-on-write (CoW) B+tree with 4 KiB pages, separated by internal
key prefixes. Commits write fresh pages, flush according to `Durability`, and atomically flip
between two alternating superblocks (pages 0 and 1). An exclusive advisory file lock prevents two
processes from opening the same store at once. Dropping the `Store` releases it, so the path can be
opened again right away, even while the program is starting child processes.

The on-disk layout follows `Redundancy`:

| `Redundancy` | On-disk layout | Overhead | Behavior on corruption |
|---|---|---|---|
| `DetectOnly` | Single file (e.g. `app.g1s`) | 0% | Returns `Error::Corrupt` on read; `scrub()` reports it. |
| `Mirror` | Directory (`data.g1s`, `mirror.g1s`) | 2x | Transparently reads and heals from the healthy copy. |
| `Parity { stripe }` | Directory (`data.g1s`, `parity.g1s`) | `1 / stripe` | Heals one corrupt page per stripe (`stripe` in `2..=64`). |

Reopening an existing path preserves its stored `StoreMode` and `Redundancy`. Every B+tree pointer
stores `(page_id, crc32c, generation)`, so every page read from disk is verified against the
checksum its parent recorded, from the superblock down. Checksums use the CPU's CRC32C instructions
where available (SSE4.2 on x86-64, the CRC extension on AArch64) and a portable table otherwise.
Call `store.scrub()` to verify all live pages, superblocks, and redundancy blocks against the disk
and repair any recoverable mismatch.

## Page cache

A file-backed store keeps recently read and written pages in memory, up to
`StoreOptions::cache_bytes` (64 MiB by default; `0` turns it off; in-memory stores ignore it).
Only pages that passed their checksum enter the cache, and a cached page is used only for a pointer
that names the same checksum, so a hit returns exactly the bytes a disk read would have verified.
A page leaves the cache whenever the store writes it. Corruption that reaches the disk while a page
is cached is found by the next read after it is evicted, or by `scrub()`, which always reads the
disk.

```rust
use g1_store::StoreOptions;

let small = StoreOptions {
    cache_bytes: 8 << 20,
    ..Default::default()
};
assert_eq!(StoreOptions::default().cache_bytes, 64 << 20);
# let _ = small;
```

## Modes and key-value API

`StoreMode` defaults to `Both` (KV and ORM coexist cleanly), and can be restricted to `Kv` or `Orm`
when creating a store. Values larger than 512 bytes spill automatically into checksummed overflow
page chains.

```rust
use g1_store::{Store, StoreOptions};

let store = Store::in_memory(StoreOptions::default())?;
let kv = store.kv()?;
kv.set("theme", b"dark")?;
assert_eq!(kv.get("theme")?.as_deref(), Some(&b"dark"[..]));

kv.set_typed("count", &42u64)?;
assert_eq!(kv.get_typed::<u64>("count")?, Some(42));

let cache = store.bucket("cache")?;
cache.set("k", b"v")?;
assert_eq!(kv.get("k")?, None);

store.write(|tx| {
    let mut tkv = tx.kv()?;
    tkv.set("a", b"1")?;
    tkv.set("b", b"2")?;
    Ok(())
})?;
# Ok::<(), g1_store::Error>(())
```

## ORM API

Derive `Model` on a named-field struct to generate its `Model` implementation, `Codec`
implementation (so models also work with `Kv::get_typed` / `Kv::set_typed`), and typed column
constants (`User::AGE`, `User::EMAIL`, ...). When depending on `g1-store` directly rather than
`g1`, pass `crate = g1_store`.

- `#[store(table = "name")]` overrides the default `snake_case` table name.
- `#[store(id)]` marks the primary key (`u64`, `i64`, or `String`). A `u64` id of `0` is
  auto-assigned on insert.
- `#[store(index)]` creates a secondary index used by `eq`, `lt`, `le`, `gt`, `ge`, and
  `starts_with`.
- `#[store(unique)]` creates a secondary index and rejects duplicate non-null values.
- `#[store(default)]` supplies `Default::default()` when decoding older rows that omit the field;
  `Option<T>` fields default to `None` automatically.

```rust
use g1_store::{Filter, Model, Order, Store, StoreOptions};

#[derive(Model, Debug, Clone)]
#[store(table = "users", crate = g1_store)]
struct User {
    #[store(id)]
    id: u64,
    #[store(unique)]
    email: String,
    #[store(index)]
    age: u32,
    active: bool,
    bio: Option<String>,
}

let store = Store::in_memory(StoreOptions::default())?;
let users = store.table::<User>()?;
let id = users.insert(User {
    id: 0,
    email: "alice@example.com".into(),
    age: 30,
    active: true,
    bio: None,
})?;

let found = users
    .query()
    .filter(User::AGE.ge(18))
    .filter(Filter::or([User::ACTIVE.eq(true), User::BIO.is_not_null()]))
    .order_by(User::AGE, Order::Desc)
    .limit(10)
    .all()?;
assert_eq!(found.len(), 1);
assert_eq!(found[0].id, id);
# Ok::<(), g1_store::Error>(())
```

## Durability and transactions

- `Store::read` runs a consistent snapshot read transaction.
- `Store::write` runs an atomic read-write transaction; returning `Err` discards all uncommitted
  writes.
- `Durability::Full` (default) calls `sync_data` before and after flipping the superblock.
  `Durability::Relaxed` defers flushing until `Store::sync` is called.
