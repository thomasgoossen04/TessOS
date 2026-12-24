//! Copy-on-write B+tree with Merkle-verified pointers, overflow chains, and free-page reuse.

use std::collections::BTreeMap;
use std::ops::Bound;

use crate::crc::crc32c;
use crate::error::Error;
use crate::pager::{
    PAGE_SIZE, PagePtr, Pager, ReadOutcome, Superblock, read_u16, read_u32, read_u64,
};
use crate::store::ScrubReport;

pub(crate) const MAX_KEY_LEN: usize = 1024;
pub(crate) type KvEntry = (Vec<u8>, Vec<u8>);
const MAX_INLINE_VAL: usize = 512;

const HEADER_LEN: usize = 16;
const KIND_LEAF: u8 = 1;
const KIND_INTERNAL: u8 = 2;
const KIND_OVERFLOW: u8 = 3;
const KIND_FREE_LIST: u8 = 4;

const VAL_INLINE: u8 = 0;
const VAL_OVERFLOW: u8 = 1;

const OVERFLOW_HEADER_LEN: usize = HEADER_LEN + PagePtr::ENCODED_LEN;
const OVERFLOW_PAYLOAD_CAP: usize = PAGE_SIZE - OVERFLOW_HEADER_LEN;

const FREE_HEADER_LEN: usize = 40;
const FREE_IDS_PER_PAGE: usize = (PAGE_SIZE - FREE_HEADER_LEN) / 8;

#[derive(Clone)]
enum LeafValue {
    Inline(Vec<u8>),
    Overflow { total_len: u32, head: PagePtr },
}

#[derive(Clone)]
struct LeafEntry {
    key: Vec<u8>,
    value: LeafValue,
}

impl LeafEntry {
    fn encoded_len(&self) -> usize {
        let val_len = match &self.value {
            LeafValue::Inline(bytes) => 2 + bytes.len(),
            LeafValue::Overflow { .. } => 4 + PagePtr::ENCODED_LEN,
        };
        2 + 1 + self.key.len() + val_len
    }
}

struct LeafNode {
    entries: Vec<LeafEntry>,
}

impl LeafNode {
    fn encoded_len(&self) -> usize {
        HEADER_LEN
            + self
                .entries
                .iter()
                .map(LeafEntry::encoded_len)
                .sum::<usize>()
    }

    fn encode(&self, generation: u64) -> [u8; PAGE_SIZE] {
        let mut buf = [0u8; PAGE_SIZE];
        write_header(&mut buf, KIND_LEAF, self.entries.len() as u16, generation);
        let mut pos = HEADER_LEN;
        for entry in &self.entries {
            pos = encode_leaf_entry(&mut buf, pos, &entry.key, &entry.value);
        }
        buf
    }

    fn decode(buf: &[u8; PAGE_SIZE], page_id: u64) -> Result<Self, Error> {
        let count = read_u16(buf, 2) as usize;
        let mut pos = HEADER_LEN;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if pos + 3 > PAGE_SIZE {
                return Err(corrupt_page(page_id, "truncated leaf entry header"));
            }
            let key_len = read_u16(buf, pos) as usize;
            let val_kind = buf[pos + 2];
            pos += 3;
            if pos + key_len > PAGE_SIZE {
                return Err(corrupt_page(page_id, "truncated leaf key"));
            }
            let key = buf[pos..pos + key_len].to_vec();
            pos += key_len;
            let value = match val_kind {
                VAL_INLINE => {
                    if pos + 2 > PAGE_SIZE {
                        return Err(corrupt_page(page_id, "truncated inline value length"));
                    }
                    let val_len = read_u16(buf, pos) as usize;
                    pos += 2;
                    if pos + val_len > PAGE_SIZE {
                        return Err(corrupt_page(page_id, "truncated inline value"));
                    }
                    let bytes = buf[pos..pos + val_len].to_vec();
                    pos += val_len;
                    LeafValue::Inline(bytes)
                }
                VAL_OVERFLOW => {
                    if pos + 4 + PagePtr::ENCODED_LEN > PAGE_SIZE {
                        return Err(corrupt_page(page_id, "truncated overflow pointer"));
                    }
                    let total_len = read_u32(buf, pos);
                    let head = PagePtr::decode(&buf[pos + 4..pos + 4 + PagePtr::ENCODED_LEN]);
                    pos += 4 + PagePtr::ENCODED_LEN;
                    LeafValue::Overflow { total_len, head }
                }
                _ => return Err(corrupt_page(page_id, "unknown leaf value kind")),
            };
            entries.push(LeafEntry { key, value });
        }
        Ok(Self { entries })
    }
}

struct InternalNode {
    keys: Vec<Vec<u8>>,
    children: Vec<PagePtr>,
}

impl InternalNode {
    fn encoded_len(&self) -> usize {
        HEADER_LEN
            + PagePtr::ENCODED_LEN
            + self
                .keys
                .iter()
                .map(|k| 2 + k.len() + PagePtr::ENCODED_LEN)
                .sum::<usize>()
    }

    fn encode(&self, generation: u64) -> [u8; PAGE_SIZE] {
        let mut buf = [0u8; PAGE_SIZE];
        write_header(&mut buf, KIND_INTERNAL, self.keys.len() as u16, generation);
        let mut pos = HEADER_LEN;
        self.children[0].encode(&mut buf[pos..pos + PagePtr::ENCODED_LEN]);
        pos += PagePtr::ENCODED_LEN;
        for (idx, key) in self.keys.iter().enumerate() {
            buf[pos..pos + 2].copy_from_slice(&(key.len() as u16).to_le_bytes());
            pos += 2;
            buf[pos..pos + key.len()].copy_from_slice(key);
            pos += key.len();
            self.children[idx + 1].encode(&mut buf[pos..pos + PagePtr::ENCODED_LEN]);
            pos += PagePtr::ENCODED_LEN;
        }
        buf
    }

    fn decode(buf: &[u8; PAGE_SIZE], page_id: u64) -> Result<Self, Error> {
        let count = read_u16(buf, 2) as usize;
        if count == 0 || HEADER_LEN + PagePtr::ENCODED_LEN > PAGE_SIZE {
            return Err(corrupt_page(page_id, "invalid internal node header"));
        }
        let mut pos = HEADER_LEN;
        let mut children = Vec::with_capacity(count + 1);
        let mut keys = Vec::with_capacity(count);
        children.push(PagePtr::decode(&buf[pos..pos + PagePtr::ENCODED_LEN]));
        pos += PagePtr::ENCODED_LEN;
        for _ in 0..count {
            if pos + 2 > PAGE_SIZE {
                return Err(corrupt_page(page_id, "truncated internal key length"));
            }
            let key_len = read_u16(buf, pos) as usize;
            pos += 2;
            if pos + key_len + PagePtr::ENCODED_LEN > PAGE_SIZE {
                return Err(corrupt_page(page_id, "truncated internal entry"));
            }
            keys.push(buf[pos..pos + key_len].to_vec());
            pos += key_len;
            children.push(PagePtr::decode(&buf[pos..pos + PagePtr::ENCODED_LEN]));
            pos += PagePtr::ENCODED_LEN;
        }
        Ok(Self { keys, children })
    }

    fn child_index(&self, key: &[u8]) -> usize {
        self.keys.partition_point(|sep| sep.as_slice() <= key)
    }
}

/// Writes one leaf entry at `pos` and returns the position after it.
fn encode_leaf_entry(
    buf: &mut [u8; PAGE_SIZE],
    pos: usize,
    key: &[u8],
    value: &LeafValue,
) -> usize {
    let mut pos = pos;
    buf[pos..pos + 2].copy_from_slice(&(key.len() as u16).to_le_bytes());
    buf[pos + 2] = match value {
        LeafValue::Inline(_) => VAL_INLINE,
        LeafValue::Overflow { .. } => VAL_OVERFLOW,
    };
    pos += 3;
    buf[pos..pos + key.len()].copy_from_slice(key);
    pos += key.len();
    match value {
        LeafValue::Inline(bytes) => {
            buf[pos..pos + 2].copy_from_slice(&(bytes.len() as u16).to_le_bytes());
            pos += 2;
            buf[pos..pos + bytes.len()].copy_from_slice(bytes);
            pos + bytes.len()
        }
        LeafValue::Overflow { total_len, head } => {
            buf[pos..pos + 4].copy_from_slice(&total_len.to_le_bytes());
            head.encode(&mut buf[pos + 4..pos + 4 + PagePtr::ENCODED_LEN]);
            pos + 4 + PagePtr::ENCODED_LEN
        }
    }
}

fn leaf_entry_len(key: &[u8], value: &LeafValue) -> usize {
    let val_len = match value {
        LeafValue::Inline(bytes) => 2 + bytes.len(),
        LeafValue::Overflow { .. } => 4 + PagePtr::ENCODED_LEN,
    };
    3 + key.len() + val_len
}

/// Byte ranges of one entry inside an encoded leaf.
struct RawEntry {
    start: usize,
    key: std::ops::Range<usize>,
    kind: u8,
    value: std::ops::Range<usize>,
}

impl RawEntry {
    fn end(&self) -> usize {
        self.value.end
    }

    fn value(&self, buf: &[u8; PAGE_SIZE]) -> LeafValue {
        leaf_value_at(buf, self.kind, self.value.clone())
    }
}

/// Decodes the value of kind `kind` stored at `range`, which the caller has bounds-checked.
fn leaf_value_at(buf: &[u8; PAGE_SIZE], kind: u8, range: std::ops::Range<usize>) -> LeafValue {
    if kind == VAL_INLINE {
        LeafValue::Inline(buf[range.start + 2..range.end].to_vec())
    } else {
        LeafValue::Overflow {
            total_len: read_u32(buf, range.start),
            head: PagePtr::decode(&buf[range.start + 4..range.end]),
        }
    }
}

fn raw_leaf_entry(buf: &[u8; PAGE_SIZE], page_id: u64, pos: usize) -> Result<RawEntry, Error> {
    if pos + 3 > PAGE_SIZE {
        return Err(corrupt_page(page_id, "truncated leaf entry header"));
    }
    let key_len = read_u16(buf, pos) as usize;
    let kind = buf[pos + 2];
    let key = pos + 3..pos + 3 + key_len;
    let value_start = key.end;
    let value_len = match kind {
        VAL_INLINE => {
            if value_start + 2 > PAGE_SIZE {
                return Err(corrupt_page(page_id, "truncated inline value length"));
            }
            2 + read_u16(buf, value_start) as usize
        }
        VAL_OVERFLOW => 4 + PagePtr::ENCODED_LEN,
        _ => return Err(corrupt_page(page_id, "unknown leaf value kind")),
    };
    if value_start + value_len > PAGE_SIZE {
        return Err(corrupt_page(page_id, "truncated leaf entry"));
    }
    Ok(RawEntry {
        start: pos,
        key,
        kind,
        value: value_start..value_start + value_len,
    })
}

/// Finds `key` in an encoded leaf, decoding only the matching entry's value.
fn leaf_lookup(
    buf: &[u8; PAGE_SIZE],
    page_id: u64,
    key: &[u8],
) -> Result<Option<LeafValue>, Error> {
    let count = read_u16(buf, 2) as usize;
    let mut pos = HEADER_LEN;
    for _ in 0..count {
        if pos + 3 > PAGE_SIZE {
            return Err(corrupt_page(page_id, "truncated leaf entry header"));
        }
        let key_len = read_u16(buf, pos) as usize;
        let kind = buf[pos + 2];
        pos += 3;
        let Some(entry_key) = buf.get(pos..pos + key_len) else {
            return Err(corrupt_page(page_id, "truncated leaf key"));
        };
        pos += key_len;
        let value_len = match kind {
            VAL_INLINE if pos + 2 <= PAGE_SIZE => 2 + read_u16(buf, pos) as usize,
            VAL_INLINE => return Err(corrupt_page(page_id, "truncated inline value length")),
            VAL_OVERFLOW => 4 + PagePtr::ENCODED_LEN,
            _ => return Err(corrupt_page(page_id, "unknown leaf value kind")),
        };
        if pos + value_len > PAGE_SIZE {
            return Err(corrupt_page(page_id, "truncated leaf entry"));
        }
        match entry_key.cmp(key) {
            std::cmp::Ordering::Less => pos += value_len,
            std::cmp::Ordering::Greater => return Ok(None),
            std::cmp::Ordering::Equal => {
                return Ok(Some(leaf_value_at(buf, kind, pos..pos + value_len)));
            }
        }
    }
    Ok(None)
}

/// A leaf rewritten in place, and the value it replaced if the key was present.
struct Upserted {
    page: [u8; PAGE_SIZE],
    replaced: Option<LeafValue>,
}

/// A leaf page with `key` set to `value`, built by splicing bytes, plus the value it replaced.
/// `None` when the result would not fit in one page and the leaf has to split.
fn leaf_upsert_in_place(
    buf: &[u8; PAGE_SIZE],
    page_id: u64,
    key: &[u8],
    value: &LeafValue,
    generation: u64,
) -> Result<Option<Upserted>, Error> {
    let count = read_u16(buf, 2) as usize;
    let mut pos = HEADER_LEN;
    let mut slot: Option<(usize, usize)> = None;
    let mut old = None;
    for _ in 0..count {
        let entry = raw_leaf_entry(buf, page_id, pos)?;
        if slot.is_none() {
            match buf[entry.key.clone()].cmp(key) {
                std::cmp::Ordering::Less => {}
                std::cmp::Ordering::Equal => {
                    slot = Some((entry.start, entry.end()));
                    old = Some(entry.value(buf));
                }
                std::cmp::Ordering::Greater => slot = Some((entry.start, entry.start)),
            }
        }
        pos = entry.end();
    }
    let used = pos;
    let (start, old_end) = slot.unwrap_or((used, used));
    let new_used = used - (old_end - start) + leaf_entry_len(key, value);
    if new_used > PAGE_SIZE {
        return Ok(None);
    }
    let mut out = [0u8; PAGE_SIZE];
    out[..start].copy_from_slice(&buf[..start]);
    let after = encode_leaf_entry(&mut out, start, key, value);
    out[after..after + (used - old_end)].copy_from_slice(&buf[old_end..used]);
    let new_count = if old.is_some() { count } else { count + 1 };
    write_header(&mut out, KIND_LEAF, new_count as u16, generation);
    Ok(Some(Upserted {
        page: out,
        replaced: old,
    }))
}

/// Picks the child of an encoded internal node that covers `key`, without decoding the node.
fn internal_child(buf: &[u8; PAGE_SIZE], page_id: u64, key: &[u8]) -> Result<PagePtr, Error> {
    Ok(internal_child_slot(buf, page_id, key)?.1)
}

/// Like `internal_child`, also returning the byte offset of the chosen child pointer.
fn internal_child_slot(
    buf: &[u8; PAGE_SIZE],
    page_id: u64,
    key: &[u8],
) -> Result<(usize, PagePtr), Error> {
    let count = read_u16(buf, 2) as usize;
    if count == 0 {
        return Err(corrupt_page(page_id, "invalid internal node header"));
    }
    let mut pos = HEADER_LEN;
    let mut slot = pos;
    let mut child = PagePtr::decode(&buf[pos..pos + PagePtr::ENCODED_LEN]);
    pos += PagePtr::ENCODED_LEN;
    for _ in 0..count {
        if pos + 2 > PAGE_SIZE {
            return Err(corrupt_page(page_id, "truncated internal key length"));
        }
        let key_len = read_u16(buf, pos) as usize;
        pos += 2;
        let Some(separator) = buf.get(pos..pos + key_len) else {
            return Err(corrupt_page(page_id, "truncated internal entry"));
        };
        if separator > key {
            break;
        }
        pos += key_len;
        let Some(ptr) = buf.get(pos..pos + PagePtr::ENCODED_LEN) else {
            return Err(corrupt_page(page_id, "truncated internal entry"));
        };
        child = PagePtr::decode(ptr);
        slot = pos;
        pos += PagePtr::ENCODED_LEN;
    }
    Ok((slot, child))
}

pub(crate) trait PageSource {
    fn fetch_page(&mut self, ptr: PagePtr) -> Result<[u8; PAGE_SIZE], Error>;
}

impl PageSource for Pager {
    fn fetch_page(&mut self, ptr: PagePtr) -> Result<[u8; PAGE_SIZE], Error> {
        Ok(self.read_verified(ptr)?.into_bytes())
    }
}

pub(crate) fn tree_get<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    key: &[u8],
) -> Result<Option<Vec<u8>>, Error> {
    if root.is_none() {
        return Ok(None);
    }
    let mut current = root;
    loop {
        let buf = fetch_checked(source, current)?;
        match buf[0] {
            KIND_LEAF => {
                let Some(value) = leaf_lookup(&buf, current.page_id, key)? else {
                    return Ok(None);
                };
                return Ok(Some(resolve_value(source, &value)?));
            }
            KIND_INTERNAL => {
                current = internal_child(&buf, current.page_id, key)?;
            }
            _ => {
                return Err(corrupt_page(
                    current.page_id,
                    "unexpected page kind in tree",
                ));
            }
        }
    }
}

pub(crate) fn tree_scan<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    start: Bound<&[u8]>,
    end: Bound<&[u8]>,
    out: &mut Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<(), Error> {
    tree_scan_limit(source, root, start, end, usize::MAX, out)
}

/// Appends entries in `start..end` to `out` until `out` holds `limit` entries.
pub(crate) fn tree_scan_limit<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    start: Bound<&[u8]>,
    end: Bound<&[u8]>,
    limit: usize,
    out: &mut Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<(), Error> {
    if root.is_none() || out.len() >= limit {
        return Ok(());
    }
    scan_node(source, root, start, end, limit, out)?;
    Ok(())
}

pub(crate) type EntryVisitor<'a> = dyn FnMut(&[u8], &[u8]) -> Result<(), Error> + 'a;

/// Calls `f` for every entry whose key starts with `prefix`, reading `CHUNK` entries at a time.
pub(crate) fn for_each_prefixed<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    prefix: &[u8],
    f: &mut EntryVisitor<'_>,
) -> Result<(), Error> {
    const CHUNK: usize = 256;
    let end = prefix_end(prefix);
    let end = end.as_deref().map_or(Bound::Unbounded, Bound::Excluded);
    let mut cursor = prefix.to_vec();
    let mut first = true;
    let mut chunk = Vec::with_capacity(CHUNK);
    loop {
        let start = if first {
            Bound::Included(cursor.as_slice())
        } else {
            Bound::Excluded(cursor.as_slice())
        };
        chunk.clear();
        tree_scan_limit(source, root, start, end, CHUNK, &mut chunk)?;
        for (key, value) in &chunk {
            f(key, value)?;
        }
        let Some((last, _)) = chunk.last() else {
            return Ok(());
        };
        if chunk.len() < CHUNK {
            return Ok(());
        }
        cursor.clone_from(last);
        first = false;
    }
}

pub(crate) fn prefix_end(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < u8::MAX {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

fn scan_node<S: PageSource>(
    source: &mut S,
    ptr: PagePtr,
    start: Bound<&[u8]>,
    end: Bound<&[u8]>,
    limit: usize,
    out: &mut Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<bool, Error> {
    let buf = fetch_checked(source, ptr)?;
    match buf[0] {
        KIND_LEAF => {
            let leaf = LeafNode::decode(&buf, ptr.page_id)?;
            for entry in &leaf.entries {
                if !above_start(&entry.key, start) {
                    continue;
                }
                if !below_end(&entry.key, end) {
                    return Ok(true);
                }
                let val = resolve_value(source, &entry.value)?;
                out.push((entry.key.clone(), val));
                if out.len() >= limit {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        KIND_INTERNAL => {
            let internal = InternalNode::decode(&buf, ptr.page_id)?;
            let first = match start {
                Bound::Unbounded => 0,
                Bound::Included(k) | Bound::Excluded(k) => internal.child_index(k),
            };
            for idx in first..internal.children.len() {
                if idx > 0 && !below_end(&internal.keys[idx - 1], end) {
                    return Ok(true);
                }
                if scan_node(source, internal.children[idx], start, end, limit, out)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(corrupt_page(
            ptr.page_id,
            "unexpected page kind during scan",
        )),
    }
}

fn above_start(key: &[u8], start: Bound<&[u8]>) -> bool {
    match start {
        Bound::Unbounded => true,
        Bound::Included(s) => key >= s,
        Bound::Excluded(s) => key > s,
    }
}

fn below_end(key: &[u8], end: Bound<&[u8]>) -> bool {
    match end {
        Bound::Unbounded => true,
        Bound::Included(e) => key <= e,
        Bound::Excluded(e) => key < e,
    }
}

fn resolve_value<S: PageSource>(source: &mut S, value: &LeafValue) -> Result<Vec<u8>, Error> {
    match value {
        LeafValue::Inline(bytes) => Ok(bytes.clone()),
        LeafValue::Overflow { total_len, head } => {
            let expected = *total_len as usize;
            let mut out = Vec::with_capacity(expected);
            let mut current = *head;
            while !current.is_none() {
                let buf = fetch_checked(source, current)?;
                if buf[0] != KIND_OVERFLOW {
                    return Err(corrupt_page(current.page_id, "expected overflow page"));
                }
                let chunk_len = read_u16(&buf, 2) as usize;
                if chunk_len > OVERFLOW_PAYLOAD_CAP {
                    return Err(corrupt_page(current.page_id, "overflow chunk exceeds page"));
                }
                out.extend_from_slice(&buf[OVERFLOW_HEADER_LEN..OVERFLOW_HEADER_LEN + chunk_len]);
                current = PagePtr::decode(&buf[HEADER_LEN..OVERFLOW_HEADER_LEN]);
            }
            if out.len() != expected {
                return Err(corrupt_page(head.page_id, "overflow length mismatch"));
            }
            Ok(out)
        }
    }
}

fn fetch_checked<S: PageSource>(source: &mut S, ptr: PagePtr) -> Result<[u8; PAGE_SIZE], Error> {
    let buf = source.fetch_page(ptr)?;
    let page_gen = read_u64(&buf, 8);
    if page_gen != ptr.generation {
        return Err(corrupt_page(ptr.page_id, "page generation mismatch"));
    }
    Ok(buf)
}

pub(crate) struct WriteBatch<'a> {
    pager: &'a mut Pager,
    base_sb: Superblock,
    pub(crate) root: PagePtr,
    generation: u64,
    next_page: u64,
    dirty: BTreeMap<u64, [u8; PAGE_SIZE]>,
    reusable_free: Vec<u64>,
    newly_freed: Vec<u64>,
    own_free: Vec<u64>,
    free_list_loaded: bool,
    reuse_pages: bool,
}

impl<'a> WriteBatch<'a> {
    /// Starts a batch on the pager's current root. With `reuse_pages` false, pages freed by earlier
    /// commits stay on the free list and new pages are appended (or reuse pages this batch itself
    /// allocated and freed), so roots pinned by snapshots stay readable.
    pub(crate) fn new(pager: &'a mut Pager, reuse_pages: bool) -> Self {
        let base_sb = pager.superblock;
        Self {
            pager,
            base_sb,
            root: base_sb.root,
            generation: base_sb.generation + 1,
            next_page: base_sb.total_pages,
            dirty: BTreeMap::new(),
            reusable_free: Vec::new(),
            newly_freed: Vec::new(),
            own_free: Vec::new(),
            free_list_loaded: false,
            reuse_pages,
        }
    }

    pub(crate) fn get(&mut self, key: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let root = self.root;
        tree_get(self, root, key)
    }

    pub(crate) fn scan(
        &mut self,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
    ) -> Result<Vec<KvEntry>, Error> {
        let root = self.root;
        let mut out = Vec::new();
        tree_scan(self, root, start, end, &mut out)?;
        Ok(out)
    }

    pub(crate) fn set(&mut self, key: &[u8], value: &[u8]) -> Result<(), Error> {
        if key.len() > MAX_KEY_LEN {
            return Err(Error::KeyTooLarge {
                len: key.len(),
                max: MAX_KEY_LEN,
            });
        }
        let leaf_value = self.store_value(value)?;
        if self.root.is_none() {
            let leaf = LeafNode {
                entries: vec![LeafEntry {
                    key: key.to_vec(),
                    value: leaf_value,
                }],
            };
            self.root = self.alloc_and_write(&leaf.encode(self.generation))?;
            return Ok(());
        }
        let root = self.root;
        match self.insert_node(root, key, leaf_value)? {
            InsertOutcome::Updated(ptr) => self.root = ptr,
            InsertOutcome::Split {
                left,
                separator,
                right,
            } => {
                let internal = InternalNode {
                    keys: vec![separator],
                    children: vec![left, right],
                };
                self.root = self.alloc_and_write(&internal.encode(self.generation))?;
            }
        }
        Ok(())
    }

    pub(crate) fn remove(&mut self, key: &[u8]) -> Result<bool, Error> {
        if self.root.is_none() {
            return Ok(false);
        }
        let root = self.root;
        match self.delete_node(root, key)? {
            DeleteOutcome::Missing => Ok(false),
            DeleteOutcome::Empty => {
                self.root = PagePtr::default();
                Ok(true)
            }
            DeleteOutcome::Updated(ptr) => {
                self.root = ptr;
                Ok(true)
            }
        }
    }

    pub(crate) fn commit(mut self) -> Result<(), Error> {
        if self.dirty.is_empty() && self.newly_freed.is_empty() && self.root == self.base_sb.root {
            return Ok(());
        }
        self.ensure_free_list_loaded()?;
        let free_list_ptr = self.write_free_list()?;
        let next_sb = Superblock {
            mode: self.base_sb.mode,
            redundancy: self.base_sb.redundancy,
            generation: self.generation,
            root: self.root,
            total_pages: self.next_page,
            free_list: free_list_ptr,
        };
        self.pager.commit(&self.dirty, next_sb)
    }

    fn ensure_free_list_loaded(&mut self) -> Result<(), Error> {
        if self.free_list_loaded {
            return Ok(());
        }
        self.free_list_loaded = true;
        let mut current = self.base_sb.free_list;
        while !current.is_none() {
            let buf = fetch_checked(self.pager, current)?;
            if buf[0] != KIND_FREE_LIST {
                return Err(corrupt_page(current.page_id, "expected free list page"));
            }
            let count = read_u16(&buf, 2) as usize;
            if count > FREE_IDS_PER_PAGE {
                return Err(corrupt_page(
                    current.page_id,
                    "free list count out of range",
                ));
            }
            let next = PagePtr::decode(&buf[HEADER_LEN..HEADER_LEN + PagePtr::ENCODED_LEN]);
            for i in 0..count {
                self.reusable_free
                    .push(read_u64(&buf, FREE_HEADER_LEN + i * 8));
            }
            self.newly_freed.push(current.page_id);
            current = next;
        }
        Ok(())
    }

    fn write_free_list(&mut self) -> Result<PagePtr, Error> {
        let mut reusable = std::mem::take(&mut self.reusable_free);
        reusable.append(&mut self.own_free);
        reusable.sort_unstable();
        reusable.dedup();
        let mut newly = std::mem::take(&mut self.newly_freed);
        newly.sort_unstable();
        newly.dedup();
        if reusable.is_empty() && newly.is_empty() {
            return Ok(PagePtr::default());
        }
        let mut fl_pages = Vec::new();
        loop {
            let total_entries = reusable.len() + newly.len();
            let needed = total_entries.div_ceil(FREE_IDS_PER_PAGE);
            if fl_pages.len() >= needed {
                break;
            }
            if self.reuse_pages
                && (reusable.len() > 1 || (reusable.len() == 1 && !newly.is_empty()))
            {
                if let Some(id) = reusable.pop() {
                    fl_pages.push(id);
                }
            } else {
                fl_pages.push(self.next_page);
                self.next_page += 1;
            }
        }
        let mut all_free = reusable;
        all_free.extend(newly);
        all_free.sort_unstable();
        all_free.dedup();
        let mut next = PagePtr::default();
        for (chunk, page_id) in all_free.chunks(FREE_IDS_PER_PAGE).rev().zip(fl_pages) {
            let mut buf = [0u8; PAGE_SIZE];
            write_header(
                &mut buf,
                KIND_FREE_LIST,
                chunk.len() as u16,
                self.generation,
            );
            next.encode(&mut buf[HEADER_LEN..HEADER_LEN + PagePtr::ENCODED_LEN]);
            for (i, &id) in chunk.iter().enumerate() {
                let offset = FREE_HEADER_LEN + i * 8;
                buf[offset..offset + 8].copy_from_slice(&id.to_le_bytes());
            }
            let crc = crc32c(&buf);
            self.dirty.insert(page_id, buf);
            next = PagePtr {
                page_id,
                crc,
                generation: self.generation,
            };
        }
        Ok(next)
    }

    fn alloc_and_write(&mut self, buf: &[u8; PAGE_SIZE]) -> Result<PagePtr, Error> {
        self.ensure_free_list_loaded()?;
        let reused = match self.own_free.pop() {
            Some(id) => Some(id),
            None if self.reuse_pages => self.reusable_free.pop(),
            None => None,
        };
        let page_id = match reused {
            Some(id) => id,
            None => {
                let id = self.next_page;
                self.next_page += 1;
                id
            }
        };
        let crc = crc32c(buf);
        self.dirty.insert(page_id, *buf);
        Ok(PagePtr {
            page_id,
            crc,
            generation: self.generation,
        })
    }

    fn free_page(&mut self, ptr: PagePtr) {
        if ptr.is_none() {
            return;
        }
        if ptr.generation == self.generation {
            self.dirty.remove(&ptr.page_id);
            self.own_free.push(ptr.page_id);
        } else {
            self.newly_freed.push(ptr.page_id);
        }
    }

    fn free_value(&mut self, value: &LeafValue) -> Result<(), Error> {
        let LeafValue::Overflow { head, .. } = value else {
            return Ok(());
        };
        let mut current = *head;
        while !current.is_none() {
            let buf = fetch_checked(self, current)?;
            let next = PagePtr::decode(&buf[HEADER_LEN..OVERFLOW_HEADER_LEN]);
            self.free_page(current);
            current = next;
        }
        Ok(())
    }

    fn store_value(&mut self, value: &[u8]) -> Result<LeafValue, Error> {
        if value.len() <= MAX_INLINE_VAL {
            return Ok(LeafValue::Inline(value.to_vec()));
        }
        let total_len = u32::try_from(value.len()).map_err(|_| Error::Codec {
            detail: "value exceeds 4 GiB limit".into(),
        })?;
        let mut next = PagePtr::default();
        for chunk in value.chunks(OVERFLOW_PAYLOAD_CAP).rev() {
            let mut buf = [0u8; PAGE_SIZE];
            write_header(&mut buf, KIND_OVERFLOW, chunk.len() as u16, self.generation);
            next.encode(&mut buf[HEADER_LEN..OVERFLOW_HEADER_LEN]);
            buf[OVERFLOW_HEADER_LEN..OVERFLOW_HEADER_LEN + chunk.len()].copy_from_slice(chunk);
            next = self.alloc_and_write(&buf)?;
        }
        Ok(LeafValue::Overflow {
            total_len,
            head: next,
        })
    }

    fn insert_node(
        &mut self,
        ptr: PagePtr,
        key: &[u8],
        value: LeafValue,
    ) -> Result<InsertOutcome, Error> {
        let buf = fetch_checked(self, ptr)?;
        match buf[0] {
            KIND_LEAF => {
                if let Some(upserted) =
                    leaf_upsert_in_place(&buf, ptr.page_id, key, &value, self.generation)?
                {
                    if let Some(old) = &upserted.replaced {
                        self.free_value(old)?;
                    }
                    self.free_page(ptr);
                    let new_ptr = self.alloc_and_write(&upserted.page)?;
                    return Ok(InsertOutcome::Updated(new_ptr));
                }
                let mut leaf = LeafNode::decode(&buf, ptr.page_id)?;
                match leaf.entries.binary_search_by(|e| e.key.as_slice().cmp(key)) {
                    Ok(idx) => {
                        let old = std::mem::replace(&mut leaf.entries[idx].value, value);
                        self.free_value(&old)?;
                    }
                    Err(idx) => {
                        leaf.entries.insert(
                            idx,
                            LeafEntry {
                                key: key.to_vec(),
                                value,
                            },
                        );
                    }
                }
                self.free_page(ptr);
                if leaf.encoded_len() <= PAGE_SIZE {
                    let new_ptr = self.alloc_and_write(&leaf.encode(self.generation))?;
                    return Ok(InsertOutcome::Updated(new_ptr));
                }
                let split_idx = choose_leaf_split(&leaf.entries);
                let right_entries = leaf.entries.split_off(split_idx);
                let separator = right_entries[0].key.clone();
                let left_ptr = self.alloc_and_write(&leaf.encode(self.generation))?;
                let right_leaf = LeafNode {
                    entries: right_entries,
                };
                let right_ptr = self.alloc_and_write(&right_leaf.encode(self.generation))?;
                Ok(InsertOutcome::Split {
                    left: left_ptr,
                    separator,
                    right: right_ptr,
                })
            }
            KIND_INTERNAL => {
                let (slot, child) = internal_child_slot(&buf, ptr.page_id, key)?;
                let outcome = self.insert_node(child, key, value)?;
                if let InsertOutcome::Updated(new_child) = outcome {
                    let mut page = buf;
                    new_child.encode(&mut page[slot..slot + PagePtr::ENCODED_LEN]);
                    page[8..16].copy_from_slice(&self.generation.to_le_bytes());
                    self.free_page(ptr);
                    return Ok(InsertOutcome::Updated(self.alloc_and_write(&page)?));
                }
                let mut internal = InternalNode::decode(&buf, ptr.page_id)?;
                let idx = internal.child_index(key);
                match outcome {
                    InsertOutcome::Updated(new_child) => {
                        internal.children[idx] = new_child;
                    }
                    InsertOutcome::Split {
                        left,
                        separator,
                        right,
                    } => {
                        internal.children[idx] = left;
                        internal.keys.insert(idx, separator);
                        internal.children.insert(idx + 1, right);
                    }
                }
                self.free_page(ptr);
                if internal.encoded_len() <= PAGE_SIZE {
                    let new_ptr = self.alloc_and_write(&internal.encode(self.generation))?;
                    return Ok(InsertOutcome::Updated(new_ptr));
                }
                let mid = internal.keys.len() / 2;
                let promoted = internal.keys[mid].clone();
                let right_keys = internal.keys.split_off(mid + 1);
                internal.keys.pop();
                let right_children = internal.children.split_off(mid + 1);
                let left_ptr = self.alloc_and_write(&internal.encode(self.generation))?;
                let right_node = InternalNode {
                    keys: right_keys,
                    children: right_children,
                };
                let right_ptr = self.alloc_and_write(&right_node.encode(self.generation))?;
                Ok(InsertOutcome::Split {
                    left: left_ptr,
                    separator: promoted,
                    right: right_ptr,
                })
            }
            _ => Err(corrupt_page(ptr.page_id, "unexpected page kind on insert")),
        }
    }

    fn delete_node(&mut self, ptr: PagePtr, key: &[u8]) -> Result<DeleteOutcome, Error> {
        let buf = fetch_checked(self, ptr)?;
        match buf[0] {
            KIND_LEAF => {
                let mut leaf = LeafNode::decode(&buf, ptr.page_id)?;
                let Ok(idx) = leaf.entries.binary_search_by(|e| e.key.as_slice().cmp(key)) else {
                    return Ok(DeleteOutcome::Missing);
                };
                let removed = leaf.entries.remove(idx);
                self.free_value(&removed.value)?;
                self.free_page(ptr);
                if leaf.entries.is_empty() {
                    return Ok(DeleteOutcome::Empty);
                }
                let new_ptr = self.alloc_and_write(&leaf.encode(self.generation))?;
                Ok(DeleteOutcome::Updated(new_ptr))
            }
            KIND_INTERNAL => {
                let mut internal = InternalNode::decode(&buf, ptr.page_id)?;
                let idx = internal.child_index(key);
                let child = internal.children[idx];
                match self.delete_node(child, key)? {
                    DeleteOutcome::Missing => return Ok(DeleteOutcome::Missing),
                    DeleteOutcome::Updated(new_child) => {
                        internal.children[idx] = new_child;
                    }
                    DeleteOutcome::Empty => {
                        internal.children.remove(idx);
                        if idx == 0 {
                            internal.keys.remove(0);
                        } else {
                            internal.keys.remove(idx - 1);
                        }
                    }
                }
                self.free_page(ptr);
                if internal.keys.is_empty() {
                    return Ok(DeleteOutcome::Updated(internal.children[0]));
                }
                let new_ptr = self.alloc_and_write(&internal.encode(self.generation))?;
                Ok(DeleteOutcome::Updated(new_ptr))
            }
            _ => Err(corrupt_page(ptr.page_id, "unexpected page kind on delete")),
        }
    }
}

impl PageSource for WriteBatch<'_> {
    fn fetch_page(&mut self, ptr: PagePtr) -> Result<[u8; PAGE_SIZE], Error> {
        if let Some(buf) = self.dirty.get(&ptr.page_id) {
            return Ok(*buf);
        }
        Ok(self.pager.read_verified(ptr)?.into_bytes())
    }
}

enum InsertOutcome {
    Updated(PagePtr),
    Split {
        left: PagePtr,
        separator: Vec<u8>,
        right: PagePtr,
    },
}

enum DeleteOutcome {
    Missing,
    Empty,
    Updated(PagePtr),
}

fn choose_leaf_split(entries: &[LeafEntry]) -> usize {
    let target = entries.iter().map(LeafEntry::encoded_len).sum::<usize>() / 2;
    let mut acc = 0usize;
    for (idx, entry) in entries.iter().enumerate() {
        acc += entry.encoded_len();
        if acc >= target && idx > 0 {
            return idx;
        }
    }
    (entries.len() / 2).max(1)
}

pub(crate) fn scrub_store(pager: &mut Pager) -> Result<ScrubReport, Error> {
    let mut report = ScrubReport::default();
    report.repaired += pager.scrub_superblocks()?;
    let sb = pager.superblock;
    if !sb.root.is_none() {
        scrub_tree_node(pager, sb.root, &mut report)?;
    }
    let mut free = sb.free_list;
    while !free.is_none() {
        match scrub_page(pager, free, &mut report)? {
            Some(buf) => {
                if buf[0] != KIND_FREE_LIST {
                    report.unrecoverable += 1;
                    break;
                }
                free = PagePtr::decode(&buf[HEADER_LEN..HEADER_LEN + PagePtr::ENCODED_LEN]);
            }
            None => break,
        }
    }
    report.repaired += pager.scrub_redundancy()?;
    pager.sync()?;
    Ok(report)
}

fn scrub_tree_node(pager: &mut Pager, ptr: PagePtr, report: &mut ScrubReport) -> Result<(), Error> {
    let Some(buf) = scrub_page(pager, ptr, report)? else {
        return Ok(());
    };
    match buf[0] {
        KIND_LEAF => {
            let Ok(leaf) = LeafNode::decode(&buf, ptr.page_id) else {
                report.unrecoverable += 1;
                return Ok(());
            };
            for entry in &leaf.entries {
                if let LeafValue::Overflow { head, .. } = entry.value {
                    let mut cur = head;
                    while !cur.is_none() {
                        match scrub_page(pager, cur, report)? {
                            Some(obuf) if obuf[0] == KIND_OVERFLOW => {
                                cur = PagePtr::decode(&obuf[HEADER_LEN..OVERFLOW_HEADER_LEN]);
                            }
                            Some(_) => {
                                report.unrecoverable += 1;
                                break;
                            }
                            None => break,
                        }
                    }
                }
            }
        }
        KIND_INTERNAL => {
            let Ok(internal) = InternalNode::decode(&buf, ptr.page_id) else {
                report.unrecoverable += 1;
                return Ok(());
            };
            for child in internal.children {
                scrub_tree_node(pager, child, report)?;
            }
        }
        _ => report.unrecoverable += 1,
    }
    Ok(())
}

fn scrub_page(
    pager: &mut Pager,
    ptr: PagePtr,
    report: &mut ScrubReport,
) -> Result<Option<[u8; PAGE_SIZE]>, Error> {
    report.pages_checked += 1;
    let buf = match pager.read_verified_from_disk(ptr) {
        Ok(ReadOutcome::Clean(buf)) => buf,
        Ok(ReadOutcome::Healed(buf)) => {
            report.repaired += 1;
            buf
        }
        Err(Error::Corrupt { .. }) => {
            report.unrecoverable += 1;
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    if read_u64(&buf, 8) != ptr.generation {
        report.unrecoverable += 1;
        return Ok(None);
    }
    if pager.verify_mirror_page(ptr.page_id, &buf)? {
        report.repaired += 1;
    }
    Ok(Some(buf))
}

fn write_header(buf: &mut [u8; PAGE_SIZE], kind: u8, count: u16, generation: u64) {
    buf[0] = kind;
    buf[1] = 0;
    buf[2..4].copy_from_slice(&count.to_le_bytes());
    buf[4..8].copy_from_slice(&0u32.to_le_bytes());
    buf[8..16].copy_from_slice(&generation.to_le_bytes());
}

fn corrupt_page(page_id: u64, reason: &str) -> Error {
    Error::Corrupt {
        detail: format!("page {page_id}: {reason}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{LeafEntry, LeafNode, LeafValue, leaf_lookup, leaf_upsert_in_place};
    use crate::pager::{PAGE_SIZE, PagePtr};

    fn inline(bytes: &[u8]) -> LeafValue {
        LeafValue::Inline(bytes.to_vec())
    }

    fn leaf(entries: &[(&[u8], LeafValue)]) -> LeafNode {
        LeafNode {
            entries: entries
                .iter()
                .map(|(key, value)| LeafEntry {
                    key: key.to_vec(),
                    value: value.clone(),
                })
                .collect(),
        }
    }

    fn same_value(a: &LeafValue, b: &LeafValue) -> bool {
        match (a, b) {
            (LeafValue::Inline(x), LeafValue::Inline(y)) => x == y,
            (
                LeafValue::Overflow {
                    total_len: l1,
                    head: h1,
                },
                LeafValue::Overflow {
                    total_len: l2,
                    head: h2,
                },
            ) => l1 == l2 && h1 == h2,
            _ => false,
        }
    }

    #[test]
    fn in_place_upsert_matches_decode_and_encode() {
        let overflow = LeafValue::Overflow {
            total_len: 9000,
            head: PagePtr {
                page_id: 42,
                crc: 7,
                generation: 3,
            },
        };
        let base: Vec<(&[u8], LeafValue)> = vec![
            (b"b", inline(b"1")),
            (b"d", inline(b"22")),
            (b"f", overflow.clone()),
        ];
        let cases: Vec<(&[u8], LeafValue)> = vec![
            (b"a", inline(b"front")),
            (b"c", inline(b"middle")),
            (b"z", inline(b"end")),
            (b"d", inline(b"replaced and longer")),
            (b"d", inline(b"")),
            (b"b", overflow.clone()),
            (b"f", inline(b"inline now")),
        ];
        for (key, value) in cases {
            let before = leaf(&base).encode(5);
            let upserted = leaf_upsert_in_place(&before, 9, key, &value, 6)
                .expect("valid leaf")
                .expect("fits in one page");
            let (page, old) = (upserted.page, upserted.replaced);

            let mut expected = leaf(&base);
            let replaced = match expected
                .entries
                .binary_search_by(|e| e.key.as_slice().cmp(key))
            {
                Ok(idx) => Some(std::mem::replace(
                    &mut expected.entries[idx].value,
                    value.clone(),
                )),
                Err(idx) => {
                    expected.entries.insert(
                        idx,
                        LeafEntry {
                            key: key.to_vec(),
                            value: value.clone(),
                        },
                    );
                    None
                }
            };
            assert!(page == expected.encode(6), "key {key:?}");
            assert_eq!(old.is_some(), replaced.is_some());
            if let (Some(a), Some(b)) = (&old, &replaced) {
                assert!(same_value(a, b));
            }
            let found = leaf_lookup(&page, 9, key).expect("valid").expect("present");
            assert!(same_value(&found, &value));
        }
    }

    #[test]
    fn in_place_upsert_declines_when_the_leaf_would_overflow() {
        let big = vec![7u8; 500];
        let entries: Vec<(Vec<u8>, LeafValue)> =
            (0..8u8).map(|i| (vec![b'k', i], inline(&big))).collect();
        let refs: Vec<(&[u8], LeafValue)> = entries
            .iter()
            .map(|(k, v)| (k.as_slice(), v.clone()))
            .collect();
        let page = leaf(&refs).encode(1);
        assert!(leaf(&refs).encoded_len() <= PAGE_SIZE);
        let result = leaf_upsert_in_place(&page, 1, b"new", &inline(&big), 2).expect("valid leaf");
        assert!(result.is_none());
    }
}
