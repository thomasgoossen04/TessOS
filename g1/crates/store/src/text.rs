//! Named full-text indexes: documents keyed by `u64` id, ranked with BM25.
//!
//! Keys of index `<name>`:
//! - `fs:<name>` holds `[documents u64][total terms u64]` for BM25's average document length;
//! - `fd:<name>\0<id BE>` holds the document's length and distinct terms, so it can be removed;
//! - `fp:<name>\0<term>\0<id BE>` is one posting, `[term frequency u32][document length u32]`.
//!
//! A term's postings are one contiguous key range, so a query reads only the terms it names and
//! the document frequency is the length of that range.

use g1_core::HashMap;

use crate::btree::{PageSource, WriteBatch, for_each_prefixed, tree_get};
use crate::error::Error;
use crate::pager::{PagePtr, Pager};
use crate::store::Store;
use crate::vector::decode_id;

const MAX_TERM_LEN: usize = 64;
const K1: f32 = 1.2;
const B: f32 = 0.75;

/// One result of a full-text search; a higher score is a better match.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextHit {
    pub id: u64,
    pub score: f32,
}

/// Auto-committing view of a named full-text index, from `Store::text`.
pub struct Text<'a> {
    pub(crate) store: &'a Store,
    pub(crate) name: String,
}

impl Text<'_> {
    /// Indexes `text` as the document `id`, replacing what was indexed under `id` before.
    pub fn set(&self, id: u64, text: &str) -> Result<(), Error> {
        self.store
            .write(|tx| set_doc(tx.batch, &self.name, id, text))
    }

    pub fn remove(&self, id: u64) -> Result<bool, Error> {
        self.store.write(|tx| remove_doc(tx.batch, &self.name, id))
    }

    /// Returns up to `limit` documents containing any term of `query`, best match first.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<TextHit>, Error> {
        self.store
            .read(|tx| search_docs(tx.pager, tx.root, &self.name, query, limit))
    }
}

/// Read-only view of a named full-text index inside `Store::read` or `Snapshot::read`.
pub struct ReadText<'a> {
    pub(crate) pager: &'a mut Pager,
    pub(crate) root: PagePtr,
    pub(crate) name: String,
}

impl ReadText<'_> {
    pub fn search(&mut self, query: &str, limit: usize) -> Result<Vec<TextHit>, Error> {
        search_docs(self.pager, self.root, &self.name, query, limit)
    }
}

/// Read-write view of a named full-text index inside `Store::write`.
pub struct TxText<'a, 'b> {
    pub(crate) batch: &'a mut WriteBatch<'b>,
    pub(crate) name: String,
}

impl TxText<'_, '_> {
    pub fn set(&mut self, id: u64, text: &str) -> Result<(), Error> {
        set_doc(self.batch, &self.name, id, text)
    }

    pub fn remove(&mut self, id: u64) -> Result<bool, Error> {
        remove_doc(self.batch, &self.name, id)
    }

    pub fn search(&mut self, query: &str, limit: usize) -> Result<Vec<TextHit>, Error> {
        let root = self.batch.root;
        search_docs(self.batch, root, &self.name, query, limit)
    }
}

/// Splits `text` into lowercase runs of alphanumeric characters, dropping runs over 64 bytes.
fn tokenize(text: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            current.extend(ch.to_lowercase());
        } else if !current.is_empty() {
            push_term(&mut terms, &mut current);
        }
    }
    if !current.is_empty() {
        push_term(&mut terms, &mut current);
    }
    terms
}

fn push_term(terms: &mut Vec<String>, current: &mut String) {
    let term = std::mem::take(current);
    if term.len() <= MAX_TERM_LEN {
        terms.push(term);
    }
}

#[derive(Default)]
struct Stats {
    docs: u64,
    total_len: u64,
}

fn stats_key(name: &str) -> Vec<u8> {
    let mut key = b"fs:".to_vec();
    key.extend_from_slice(name.as_bytes());
    key
}

fn doc_key(name: &str, id: u64) -> Vec<u8> {
    let mut key = b"fd:".to_vec();
    key.extend_from_slice(name.as_bytes());
    key.push(0);
    key.extend_from_slice(&id.to_be_bytes());
    key
}

fn term_prefix(name: &str, term: &str) -> Vec<u8> {
    let mut key = b"fp:".to_vec();
    key.extend_from_slice(name.as_bytes());
    key.push(0);
    key.extend_from_slice(term.as_bytes());
    key.push(0);
    key
}

fn posting_key(name: &str, term: &str, id: u64) -> Vec<u8> {
    let mut key = term_prefix(name, term);
    key.extend_from_slice(&id.to_be_bytes());
    key
}

fn read_stats<S: PageSource>(source: &mut S, root: PagePtr, name: &str) -> Result<Stats, Error> {
    let Some(bytes) = tree_get(source, root, &stats_key(name))? else {
        return Ok(Stats::default());
    };
    if bytes.len() != 16 {
        return Err(corrupt("text index statistics have an invalid length"));
    }
    Ok(Stats {
        docs: u64::from_le_bytes(bytes[..8].try_into().expect("length checked")),
        total_len: u64::from_le_bytes(bytes[8..].try_into().expect("length checked")),
    })
}

fn write_stats(batch: &mut WriteBatch<'_>, name: &str, stats: &Stats) -> Result<(), Error> {
    let key = stats_key(name);
    if stats.docs == 0 {
        batch.remove(&key)?;
        return Ok(());
    }
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&stats.docs.to_le_bytes());
    bytes[8..].copy_from_slice(&stats.total_len.to_le_bytes());
    batch.set(&key, &bytes)
}

fn set_doc(batch: &mut WriteBatch<'_>, name: &str, id: u64, text: &str) -> Result<(), Error> {
    remove_doc(batch, name, id)?;
    let terms = tokenize(text);
    let doc_len = terms.len() as u32;
    let mut freqs: HashMap<String, u32> = HashMap::default();
    for term in terms {
        *freqs.entry(term).or_insert(0) += 1;
    }
    let mut record = Vec::new();
    record.extend_from_slice(&doc_len.to_le_bytes());
    record.extend_from_slice(&(freqs.len() as u32).to_le_bytes());
    for (term, tf) in &freqs {
        record.push(term.len() as u8);
        record.extend_from_slice(term.as_bytes());
        let mut posting = [0u8; 8];
        posting[..4].copy_from_slice(&tf.to_le_bytes());
        posting[4..].copy_from_slice(&doc_len.to_le_bytes());
        batch.set(&posting_key(name, term, id), &posting)?;
    }
    batch.set(&doc_key(name, id), &record)?;
    let root = batch.root;
    let mut stats = read_stats(batch, root, name)?;
    stats.docs += 1;
    stats.total_len += u64::from(doc_len);
    write_stats(batch, name, &stats)
}

fn remove_doc(batch: &mut WriteBatch<'_>, name: &str, id: u64) -> Result<bool, Error> {
    let key = doc_key(name, id);
    let Some(record) = batch.get(&key)? else {
        return Ok(false);
    };
    let (doc_len, terms) = decode_doc(&record)?;
    for term in terms {
        batch.remove(&posting_key(name, &term, id))?;
    }
    batch.remove(&key)?;
    let root = batch.root;
    let mut stats = read_stats(batch, root, name)?;
    stats.docs = stats.docs.saturating_sub(1);
    stats.total_len = stats.total_len.saturating_sub(u64::from(doc_len));
    write_stats(batch, name, &stats)?;
    Ok(true)
}

fn decode_doc(record: &[u8]) -> Result<(u32, Vec<String>), Error> {
    if record.len() < 8 {
        return Err(corrupt("text document record is truncated"));
    }
    let doc_len = u32::from_le_bytes(record[..4].try_into().expect("length checked"));
    let count = u32::from_le_bytes(record[4..8].try_into().expect("length checked")) as usize;
    let mut terms = Vec::with_capacity(count);
    let mut pos = 8;
    for _ in 0..count {
        let len = *record
            .get(pos)
            .ok_or_else(|| corrupt("text document record is truncated"))?
            as usize;
        let bytes = record
            .get(pos + 1..pos + 1 + len)
            .ok_or_else(|| corrupt("text document record is truncated"))?;
        let term =
            std::str::from_utf8(bytes).map_err(|_| corrupt("text document term is not UTF-8"))?;
        terms.push(term.to_owned());
        pos += 1 + len;
    }
    Ok((doc_len, terms))
}

fn search_docs<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    name: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<TextHit>, Error> {
    let mut terms = tokenize(query);
    terms.sort_unstable();
    terms.dedup();
    let stats = read_stats(source, root, name)?;
    if limit == 0 || terms.is_empty() || stats.docs == 0 {
        return Ok(Vec::new());
    }
    let docs = stats.docs as f32;
    let avg_len = (stats.total_len as f32 / docs).max(1.0);
    let mut scores: HashMap<u64, f32> = HashMap::default();
    let mut postings = Vec::new();
    for term in &terms {
        let prefix = term_prefix(name, term);
        postings.clear();
        for_each_prefixed(source, root, &prefix, &mut |key, value| {
            let id = decode_id(&key[prefix.len()..])?;
            if value.len() != 8 {
                return Err(corrupt("text posting has an invalid length"));
            }
            let tf = u32::from_le_bytes(value[..4].try_into().expect("length checked")) as f32;
            let len = u32::from_le_bytes(value[4..].try_into().expect("length checked")) as f32;
            postings.push((id, tf, len));
            Ok(())
        })?;
        let df = postings.len() as f32;
        let idf = (1.0 + (docs - df + 0.5) / (df + 0.5)).ln();
        for &(id, tf, len) in &postings {
            let norm = tf + K1 * (1.0 - B + B * len / avg_len);
            *scores.entry(id).or_insert(0.0) += idf * tf * (K1 + 1.0) / norm;
        }
    }
    let mut hits: Vec<TextHit> = scores
        .into_iter()
        .map(|(id, score)| TextHit { id, score })
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
    hits.truncate(limit);
    Ok(hits)
}

fn corrupt(detail: &str) -> Error {
    Error::Corrupt {
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::tokenize;

    #[test]
    fn tokenize_lowercases_and_splits_on_non_alphanumerics() {
        assert_eq!(
            tokenize("Hello, WORLD! naïve-café 42"),
            ["hello", "world", "naïve", "café", "42"]
        );
    }

    #[test]
    fn tokenize_drops_terms_over_the_length_limit() {
        let long = "x".repeat(65);
        assert_eq!(tokenize(&format!("a {long} b")), ["a", "b"]);
    }
}
