//! Named vector indexes: exact k-nearest-neighbour search over `f32` embeddings keyed by `u64` id.
//!
//! Each index stores `[dims u32][version u64]` under `vm:<name>` and every vector under
//! `v:<name>\0<id BE>` as `[norm f32][components f32...]` (little-endian). `version` grows by one
//! with every change to the index, so in the committed history `(name, version)` names one exact
//! set of vectors.
//!
//! Search runs over a `VectorCache` entry: the whole index decoded into flat arrays, tagged with the
//! version it holds. A search whose index version matches uses it directly; otherwise it scans the
//! index from the tree once and, for committed roots, keeps the result. Committed write
//! transactions apply their changes to matching entries, so inserting and searching in turn never
//! rescans.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use g1_core::{HashMap, Mutex};

use crate::btree::{PageSource, WriteBatch, for_each_prefixed, tree_get};
use crate::error::Error;
use crate::pager::{PagePtr, Pager};
use crate::store::Store;

const PARALLEL_MIN_FLOATS: usize = 1 << 16;

/// How `search` measures the distance between two vectors. Smaller is closer for every metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Metric {
    /// `1 - cos(a, b)`, in `0..=2`. A zero vector is at distance `1` from everything.
    #[default]
    Cosine,
    /// `-dot(a, b)`, for embeddings trained for inner-product search.
    Dot,
    /// Euclidean distance.
    L2,
}

/// One result of a vector search.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Neighbor {
    pub id: u64,
    pub distance: f32,
}

/// Auto-committing view of a named vector index, from `Store::vectors`.
pub struct Vectors<'a> {
    pub(crate) store: &'a Store,
    pub(crate) name: String,
}

impl Vectors<'_> {
    /// Stores `vector` under `id`, replacing any previous one. The first vector fixes the index's
    /// dimension count; later vectors of another length are rejected.
    pub fn set(&self, id: u64, vector: &[f32]) -> Result<(), Error> {
        self.store
            .write(|tx| tx.vectors(&self.name).set(id, vector))
    }

    pub fn get(&self, id: u64) -> Result<Option<Vec<f32>>, Error> {
        self.store.read(|tx| tx.vectors(&self.name).get(id))
    }

    pub fn remove(&self, id: u64) -> Result<bool, Error> {
        self.store.write(|tx| tx.vectors(&self.name).remove(id))
    }

    /// Returns the `k` stored vectors closest to `query`, closest first.
    pub fn search(&self, query: &[f32], k: usize, metric: Metric) -> Result<Vec<Neighbor>, Error> {
        self.store
            .read(|tx| tx.vectors(&self.name).search(query, k, metric))
    }
}

/// Read-only view of a named vector index inside `Store::read` or `Snapshot::read`.
pub struct ReadVectors<'a> {
    pub(crate) pager: &'a mut Pager,
    pub(crate) root: PagePtr,
    pub(crate) cache: &'a VectorCache,
    pub(crate) name: String,
}

impl ReadVectors<'_> {
    pub fn get(&mut self, id: u64) -> Result<Option<Vec<f32>>, Error> {
        get_vector(self.pager, self.root, &self.name, id)
    }

    pub fn search(
        &mut self,
        query: &[f32],
        k: usize,
        metric: Metric,
    ) -> Result<Vec<Neighbor>, Error> {
        let search = Search {
            name: &self.name,
            query,
            k,
            metric,
            cache: self.cache,
            committed: true,
        };
        search.run(self.pager, self.root)
    }
}

/// Read-write view of a named vector index inside `Store::write`.
pub struct TxVectors<'a, 'b> {
    pub(crate) batch: &'a mut WriteBatch<'b>,
    pub(crate) cache: &'a VectorCache,
    pub(crate) log: &'a mut Vec<VectorChange>,
    pub(crate) name: String,
}

impl TxVectors<'_, '_> {
    pub fn set(&mut self, id: u64, vector: &[f32]) -> Result<(), Error> {
        validate(vector)?;
        let meta_key = meta_key(&self.name);
        let root = self.batch.root;
        let mut meta = match tree_get(self.batch, root, &meta_key)? {
            Some(bytes) => Meta::decode(&bytes)?,
            None => Meta {
                dims: vector.len(),
                version: 0,
            },
        };
        if meta.dims != vector.len() {
            return Err(invalid(&format!(
                "index `{}` holds {}-dimensional vectors, got {}",
                self.name,
                meta.dims,
                vector.len()
            )));
        }
        meta.version += 1;
        self.batch.set(&meta_key, &meta.encode())?;
        self.batch
            .set(&vector_key(&self.name, id), &encode_vector(vector))?;
        self.record(meta.version, id, Some(vector));
        Ok(())
    }

    pub fn get(&mut self, id: u64) -> Result<Option<Vec<f32>>, Error> {
        let root = self.batch.root;
        get_vector(self.batch, root, &self.name, id)
    }

    pub fn remove(&mut self, id: u64) -> Result<bool, Error> {
        if !self.batch.remove(&vector_key(&self.name, id))? {
            return Ok(false);
        }
        let meta_key = meta_key(&self.name);
        let root = self.batch.root;
        let Some(bytes) = tree_get(self.batch, root, &meta_key)? else {
            return Err(Error::Corrupt {
                detail: format!("vector index `{}` has vectors but no metadata", self.name),
            });
        };
        let mut meta = Meta::decode(&bytes)?;
        meta.version += 1;
        self.batch.set(&meta_key, &meta.encode())?;
        self.record(meta.version, id, None);
        Ok(true)
    }

    /// Searches the index as this transaction sees it, including its own uncommitted changes.
    pub fn search(
        &mut self,
        query: &[f32],
        k: usize,
        metric: Metric,
    ) -> Result<Vec<Neighbor>, Error> {
        let search = Search {
            name: &self.name,
            query,
            k,
            metric,
            cache: self.cache,
            committed: false,
        };
        let root = self.batch.root;
        search.run(self.batch, root)
    }

    fn record(&mut self, version: u64, id: u64, vector: Option<&[f32]>) {
        if !self.cache.holds(&self.name) {
            return;
        }
        self.log.push(VectorChange {
            name: self.name.clone(),
            version,
            id,
            vector: vector.map(<[f32]>::to_vec),
        });
    }
}

/// One change made by a write transaction, applied to the cache once the transaction commits.
pub(crate) struct VectorChange {
    name: String,
    version: u64,
    id: u64,
    vector: Option<Vec<f32>>,
}

/// Decoded copies of the vector indexes searched so far, one per index name.
#[derive(Default)]
pub(crate) struct VectorCache {
    indexes: Mutex<HashMap<String, CachedIndex>>,
}

impl VectorCache {
    fn holds(&self, name: &str) -> bool {
        self.indexes.lock().contains_key(name)
    }

    /// Applies a committed transaction's changes; an entry that misses one is dropped.
    pub(crate) fn apply(&self, changes: Vec<VectorChange>) {
        if changes.is_empty() {
            return;
        }
        let mut indexes = self.indexes.lock();
        for change in changes {
            let Some(entry) = indexes.get_mut(&change.name) else {
                continue;
            };
            if entry.version + 1 != change.version {
                indexes.remove(&change.name);
                continue;
            }
            entry.version = change.version;
            match change.vector {
                Some(vector) => entry.upsert(change.id, &vector),
                None => entry.remove(change.id),
            }
        }
    }
}

struct CachedIndex {
    version: u64,
    dims: usize,
    ids: Vec<u64>,
    norms: Vec<f32>,
    data: Vec<f32>,
    slots: HashMap<u64, usize>,
}

impl CachedIndex {
    fn new(meta: Meta) -> Self {
        Self {
            version: meta.version,
            dims: meta.dims,
            ids: Vec::new(),
            norms: Vec::new(),
            data: Vec::new(),
            slots: HashMap::default(),
        }
    }

    fn upsert(&mut self, id: u64, vector: &[f32]) {
        let norm = norm(vector);
        if let Some(&slot) = self.slots.get(&id) {
            self.norms[slot] = norm;
            self.data[slot * self.dims..(slot + 1) * self.dims].copy_from_slice(vector);
            return;
        }
        self.slots.insert(id, self.ids.len());
        self.ids.push(id);
        self.norms.push(norm);
        self.data.extend_from_slice(vector);
    }

    fn remove(&mut self, id: u64) {
        let Some(slot) = self.slots.remove(&id) else {
            return;
        };
        let last = self.ids.len() - 1;
        if slot != last {
            let moved = self.ids[last];
            self.ids[slot] = moved;
            self.norms[slot] = self.norms[last];
            self.data
                .copy_within(last * self.dims..(last + 1) * self.dims, slot * self.dims);
            self.slots.insert(moved, slot);
        }
        self.ids.pop();
        self.norms.pop();
        self.data.truncate(last * self.dims);
    }

    fn nearest(&self, query: &[f32], k: usize, metric: Metric) -> Vec<Neighbor> {
        let query_norm = norm(query);
        let score = |range: std::ops::Range<usize>| {
            let mut best = BinaryHeap::with_capacity(k + 1);
            for slot in range {
                let stored = &self.data[slot * self.dims..(slot + 1) * self.dims];
                let distance = distance(metric, query, query_norm, stored, self.norms[slot]);
                push_bounded(&mut best, k, self.ids[slot], distance);
            }
            best
        };
        let heaps = if self.data.len() >= PARALLEL_MIN_FLOATS {
            g1_core::parallel_chunks(0..self.ids.len(), score)
        } else {
            vec![score(0..self.ids.len())]
        };
        let mut best = BinaryHeap::with_capacity(k + 1);
        for candidate in heaps.into_iter().flatten() {
            push_bounded(&mut best, k, candidate.id, candidate.distance);
        }
        let mut out: Vec<Neighbor> = best
            .into_iter()
            .map(|c| Neighbor {
                id: c.id,
                distance: c.distance,
            })
            .collect();
        out.sort_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
        out
    }
}

fn push_bounded(best: &mut BinaryHeap<Candidate>, k: usize, id: u64, distance: f32) {
    let candidate = Candidate { id, distance };
    if best.len() < k {
        best.push(candidate);
    } else if best.peek().is_some_and(|worst| candidate < *worst) {
        best.pop();
        best.push(candidate);
    }
}

struct Search<'a> {
    name: &'a str,
    query: &'a [f32],
    k: usize,
    metric: Metric,
    cache: &'a VectorCache,
    committed: bool,
}

impl Search<'_> {
    fn run<S: PageSource>(&self, source: &mut S, root: PagePtr) -> Result<Vec<Neighbor>, Error> {
        if self.k == 0 {
            return Ok(Vec::new());
        }
        let Some(meta) = tree_get(source, root, &meta_key(self.name))? else {
            return Ok(Vec::new());
        };
        let meta = Meta::decode(&meta)?;
        if meta.dims != self.query.len() {
            return Err(invalid(&format!(
                "index `{}` holds {}-dimensional vectors, query has {}",
                self.name,
                meta.dims,
                self.query.len()
            )));
        }
        if let Some(entry) = self.cache.indexes.lock().get(self.name)
            && entry.version == meta.version
        {
            return Ok(entry.nearest(self.query, self.k, self.metric));
        }
        let entry = load_index(source, root, self.name, meta)?;
        let found = entry.nearest(self.query, self.k, self.metric);
        if self.committed {
            let mut indexes = self.cache.indexes.lock();
            let newer = indexes
                .get(self.name)
                .is_some_and(|cached| cached.version > entry.version);
            if !newer {
                indexes.insert(self.name.to_owned(), entry);
            }
        }
        Ok(found)
    }
}

fn load_index<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    name: &str,
    meta: Meta,
) -> Result<CachedIndex, Error> {
    let prefix = vectors_prefix(name);
    let mut entry = CachedIndex::new(meta);
    for_each_prefixed(source, root, &prefix, &mut |key, value| {
        let id = decode_id(&key[prefix.len()..])?;
        let (norm, components) = decode_vector(value)?;
        if components.len() != entry.dims {
            return Err(Error::Corrupt {
                detail: format!("vector {id} in index `{name}` has the wrong length"),
            });
        }
        entry.slots.insert(id, entry.ids.len());
        entry.ids.push(id);
        entry.norms.push(norm);
        entry
            .data
            .extend(components.iter().map(|c| f32::from_le_bytes(*c)));
        Ok(())
    })?;
    Ok(entry)
}

#[derive(Clone, Copy)]
struct Meta {
    dims: usize,
    version: u64,
}

impl Meta {
    fn encode(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[..4].copy_from_slice(&(self.dims as u32).to_le_bytes());
        out[4..].copy_from_slice(&self.version.to_le_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let Ok(arr) = <[u8; 12]>::try_from(bytes) else {
            return Err(Error::Corrupt {
                detail: "vector index metadata has an invalid length".into(),
            });
        };
        Ok(Self {
            dims: u32::from_le_bytes([arr[0], arr[1], arr[2], arr[3]]) as usize,
            version: u64::from_le_bytes([
                arr[4], arr[5], arr[6], arr[7], arr[8], arr[9], arr[10], arr[11],
            ]),
        })
    }
}

fn meta_key(name: &str) -> Vec<u8> {
    let mut key = b"vm:".to_vec();
    key.extend_from_slice(name.as_bytes());
    key
}

fn vectors_prefix(name: &str) -> Vec<u8> {
    let mut key = b"v:".to_vec();
    key.extend_from_slice(name.as_bytes());
    key.push(0);
    key
}

fn vector_key(name: &str, id: u64) -> Vec<u8> {
    let mut key = vectors_prefix(name);
    key.extend_from_slice(&id.to_be_bytes());
    key
}

fn validate(vector: &[f32]) -> Result<(), Error> {
    if vector.is_empty() {
        return Err(invalid("vector is empty"));
    }
    if vector.iter().any(|x| !x.is_finite()) {
        return Err(invalid("vector contains NaN or infinity"));
    }
    Ok(())
}

fn get_vector<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    name: &str,
    id: u64,
) -> Result<Option<Vec<f32>>, Error> {
    let Some(bytes) = tree_get(source, root, &vector_key(name, id))? else {
        return Ok(None);
    };
    let (_, components) = decode_vector(&bytes)?;
    Ok(Some(
        components.iter().map(|c| f32::from_le_bytes(*c)).collect(),
    ))
}

fn distance(metric: Metric, query: &[f32], query_norm: f32, stored: &[f32], norm: f32) -> f32 {
    match metric {
        Metric::Cosine => {
            let denom = query_norm * norm;
            if denom == 0.0 {
                return 1.0;
            }
            1.0 - dot(query, stored) / denom
        }
        Metric::Dot => -dot(query, stored),
        Metric::L2 => squared_l2(query, stored).sqrt(),
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    lanes(a, b, |x, y| x * y)
}

fn squared_l2(a: &[f32], b: &[f32]) -> f32 {
    lanes(a, b, |x, y| (x - y) * (x - y))
}

/// Sums `f` over paired components with eight independent accumulators, which lets the compiler
/// keep them in vector registers.
#[inline(always)]
fn lanes(a: &[f32], b: &[f32], f: impl Fn(f32, f32) -> f32) -> f32 {
    let (a8, a_rest) = a.as_chunks::<8>();
    let (b8, b_rest) = b.as_chunks::<8>();
    let mut acc = [0.0f32; 8];
    for (x, y) in a8.iter().zip(b8) {
        for lane in 0..8 {
            acc[lane] += f(x[lane], y[lane]);
        }
    }
    let mut sum = acc.iter().sum::<f32>();
    for (x, y) in a_rest.iter().zip(b_rest) {
        sum += f(*x, *y);
    }
    sum
}

fn norm(v: &[f32]) -> f32 {
    dot(v, v).sqrt()
}

fn encode_vector(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + vector.len() * 4);
    out.extend_from_slice(&norm(vector).to_le_bytes());
    for x in vector {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

fn decode_vector(bytes: &[u8]) -> Result<(f32, &[[u8; 4]]), Error> {
    let (chunks, rest) = bytes.as_chunks::<4>();
    let Some((norm, components)) = chunks.split_first() else {
        return Err(corrupt_vector());
    };
    if !rest.is_empty() {
        return Err(corrupt_vector());
    }
    Ok((f32::from_le_bytes(*norm), components))
}

fn corrupt_vector() -> Error {
    Error::Corrupt {
        detail: "vector record has an invalid length".into(),
    }
}

pub(crate) fn decode_id(bytes: &[u8]) -> Result<u64, Error> {
    let arr: [u8; 8] = bytes.try_into().map_err(|_| Error::Corrupt {
        detail: "index key has an invalid id".into(),
    })?;
    Ok(u64::from_be_bytes(arr))
}

fn invalid(detail: &str) -> Error {
    Error::InvalidVector {
        detail: detail.into(),
    }
}

struct Candidate {
    id: u64,
    distance: f32,
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Candidate {}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.distance
            .total_cmp(&other.distance)
            .then(self.id.cmp(&other.id))
    }
}
