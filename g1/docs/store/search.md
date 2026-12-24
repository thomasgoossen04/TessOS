# Vector and full-text search

`g1-store` keeps named vector indexes (k-nearest-neighbour search over embeddings) and named
full-text indexes (BM25-ranked keyword search) in the same B+tree as KV and ORM data, so they share
its transactions, snapshots, backups and bitrot protection. Both are keyed by a `u64` id that you
choose, typically the id of an ORM row, which makes "recall the memories most like this one" a
search followed by a `get` on the table.

Both are available in every `StoreMode`, and through the same three views as KV:
`store.vectors(name)` / `store.text(name)` commit each call on its own, `tx.vectors(name)` /
`tx.text(name)` inside `Store::write` join that transaction, and the same calls inside
`Store::read` or `Snapshot::read` search a consistent snapshot.

## Vector indexes

```rust
use g1_store::{Metric, Store, StoreOptions};

let store = Store::in_memory(StoreOptions::default())?;
let memories = store.vectors("memories");
memories.set(1, &[0.9, 0.1, 0.0])?;
memories.set(2, &[0.0, 1.0, 0.0])?;
memories.set(3, &[0.8, 0.3, 0.1])?;

let hits = memories.search(&[1.0, 0.0, 0.0], 2, Metric::Cosine)?;
assert_eq!(hits[0].id, 1);
assert_eq!(hits[1].id, 3);
assert!(hits[0].distance <= hits[1].distance);
# Ok::<(), g1_store::Error>(())
```

- The first vector stored in an index fixes its dimension count. Vectors of another length, empty
  vectors and vectors holding NaN or infinity return `Error::InvalidVector`.
- `search(query, k, metric)` returns up to `k` `Neighbor { id, distance }`, closest first; ties go
  to the smaller id. Every `Metric` is a distance, so smaller is always closer:
  `Cosine` is `1 - cos`, `Dot` is the negated inner product, `L2` is the Euclidean distance.
- `set` replaces the vector stored under an id; `remove` deletes it.

Search is exact: it compares the query with every vector in the index and keeps the best `k`.
That gives perfect recall and needs no training or tuning, at a cost that grows linearly with the
index. Each vector is stored with its norm, so cosine search does one dot product per vector, and
large indexes are scored on every core.

The first search of an index loads it into memory as flat arrays (`count × (dims + 3) × 4` bytes,
plus a hash map from id to slot) and later searches score that copy without touching the tree.
Each index records a version that grows with every change, and the copy is tagged with the version
it holds, so a search can tell whether it is current. Committed `set` and `remove` calls update
the copy in place, so storing a memory and then recalling with it never reloads the index.
Searches that see a different version of the index than the copy (inside a write transaction that
changed it, or through an older `Snapshot`) load that version from the tree for that search. The
copies live as long as the `Store`.

## Full-text indexes

```rust
use g1_store::{Store, StoreOptions};

let store = Store::in_memory(StoreOptions::default())?;
let notes = store.text("notes");
notes.set(1, "The cat sat on the mat")?;
notes.set(2, "A dog chased the cat, and the cat ran")?;
notes.set(3, "Stock prices fell on Monday")?;

let hits = notes.search("cat", 10)?;
assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), [2, 1]);

notes.set(2, "A dog slept")?;
assert_eq!(notes.search("cat", 10)?.len(), 1);
# Ok::<(), g1_store::Error>(())
```

- `set(id, text)` indexes a document, replacing whatever was indexed under `id`; `remove(id)`
  drops it. The index stores terms and counts, not the text itself: keep the text in a table or KV.
- Text is split into lowercase runs of Unicode letters and digits; terms over 64 bytes are dropped.
  There is no stemming and no stop-word list, so `cats` does not match `cat`.
- `search(query, limit)` matches documents containing any query term and returns up to `limit`
  `TextHit { id, score }`, best first, scored with BM25 (`k1 = 1.2`, `b = 0.75`): repeated terms
  count more, rare terms count more than common ones, and long documents are normalized.

Each term's postings are one contiguous key range, so a query only reads the postings of the terms
it names, and the number of documents containing a term is the length of that range.

## Hybrid recall

A common recall pattern runs both searches and merges the ids, for example by reciprocal rank:

```rust
use g1_store::{Metric, Store, StoreOptions};

let store = Store::in_memory(StoreOptions::default())?;
store.write(|tx| {
    tx.vectors("emb").set(7, &[1.0, 0.0])?;
    tx.text("body").set(7, "user prefers dark mode")?;
    tx.vectors("emb").set(8, &[0.0, 1.0])?;
    tx.text("body").set(8, "user lives in Ghent")?;
    Ok(())
})?;

let (near, words) = store.read(|tx| {
    let near = tx.vectors("emb").search(&[0.9, 0.2], 10, Metric::Cosine)?;
    let words = tx.text("body").search("dark mode", 10)?;
    Ok((near, words))
})?;
let mut score = std::collections::HashMap::new();
for (rank, id) in near.iter().map(|n| n.id).chain(words.iter().map(|h| h.id)).enumerate() {
    *score.entry(id).or_insert(0.0) += 1.0 / (60.0 + rank as f64);
}
let best = score.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id);
assert_eq!(best, Some(7));
# Ok::<(), g1_store::Error>(())
```

## Storage layout

| Key | Value |
|---|---|
| `vm:<name>` | `[dimension count u32][version u64]` |
| `v:<name>\0<id BE>` | `[norm f32][components f32...]` |
| `fs:<name>` | `[documents u64][total terms u64]` |
| `fd:<name>\0<id BE>` | document length and its distinct terms, to remove its postings |
| `fp:<name>\0<term>\0<id BE>` | `[term frequency u32][document length u32]` |
