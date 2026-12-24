# g1-store example

`g1-store` is an embedded, synchronous, transactional database with zero external dependencies. It
combines key-value storage, a typed ORM query API, vector and full-text search, snapshots, online
backups, and CRC32C bitrot detection with optional mirror
or XOR parity self-healing.

This example demonstrates:

- Opening a mirrored store in a temporary directory and writing raw and typed KV entries.
- Defining an ORM model with `#[derive(Model)]`, auto-assigned IDs, unique and secondary indexes.
- Running typed, index-aware queries with filters, ordering, and pagination.
- Recalling rows by embedding similarity (`vectors`) and by keywords with BM25 ranking (`text`).
- Reading an older commit through a `Snapshot` while the live store changes.
- Taking an online backup of that snapshot into a new single-file store.
- Verifying store integrity with `scrub()`.

Run it with:

```sh
cargo run -p example-store
```

See [docs/store/index.md](../../docs/store/index.md) for the full guide.
