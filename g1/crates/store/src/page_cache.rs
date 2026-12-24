//! Bounded cache of checksum-verified pages, evicted with the CLOCK algorithm.
//!
//! A slot holds a page's bytes and the CRC32C they were verified against; a lookup must name the
//! same CRC, so a pointer to a different version of the page never matches. The pager drops a
//! page's slot whenever it writes that page, which is the only way cached bytes could go stale.

use g1_core::HashMap;

use crate::pager::PAGE_SIZE;

const EMPTY: u64 = u64::MAX;

pub(crate) struct PageCache {
    slots: Vec<Slot>,
    index: HashMap<u64, usize>,
    hand: usize,
    capacity: usize,
}

struct Slot {
    page_id: u64,
    crc: u32,
    referenced: bool,
    bytes: Box<[u8; PAGE_SIZE]>,
}

impl PageCache {
    /// A cache holding up to `bytes / PAGE_SIZE` pages; `0` caches nothing.
    pub(crate) fn new(bytes: usize) -> Self {
        Self {
            slots: Vec::new(),
            index: HashMap::default(),
            hand: 0,
            capacity: bytes / PAGE_SIZE,
        }
    }

    pub(crate) fn get(&mut self, page_id: u64, crc: u32) -> Option<[u8; PAGE_SIZE]> {
        let &idx = self.index.get(&page_id)?;
        let slot = &mut self.slots[idx];
        if slot.crc != crc {
            return None;
        }
        slot.referenced = true;
        Some(*slot.bytes)
    }

    pub(crate) fn insert(&mut self, page_id: u64, crc: u32, bytes: &[u8; PAGE_SIZE]) {
        if self.capacity == 0 {
            return;
        }
        if let Some(&idx) = self.index.get(&page_id) {
            let slot = &mut self.slots[idx];
            slot.crc = crc;
            slot.referenced = true;
            *slot.bytes = *bytes;
            return;
        }
        if self.slots.len() < self.capacity {
            self.index.insert(page_id, self.slots.len());
            self.slots.push(Slot {
                page_id,
                crc,
                referenced: true,
                bytes: Box::new(*bytes),
            });
            return;
        }
        let idx = self.evict();
        let slot = &mut self.slots[idx];
        if slot.page_id != EMPTY {
            self.index.remove(&slot.page_id);
        }
        slot.page_id = page_id;
        slot.crc = crc;
        slot.referenced = true;
        *slot.bytes = *bytes;
        self.index.insert(page_id, idx);
    }

    pub(crate) fn forget(&mut self, page_id: u64) {
        if let Some(idx) = self.index.remove(&page_id) {
            let slot = &mut self.slots[idx];
            slot.page_id = EMPTY;
            slot.referenced = false;
        }
    }

    fn evict(&mut self) -> usize {
        loop {
            let idx = self.hand;
            self.hand = (self.hand + 1) % self.slots.len();
            let slot = &mut self.slots[idx];
            if slot.page_id == EMPTY || !slot.referenced {
                return idx;
            }
            slot.referenced = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PageCache;
    use crate::pager::PAGE_SIZE;

    fn page(byte: u8) -> [u8; PAGE_SIZE] {
        [byte; PAGE_SIZE]
    }

    #[test]
    fn get_requires_the_same_crc() {
        let mut cache = PageCache::new(4 * PAGE_SIZE);
        cache.insert(7, 11, &page(1));
        assert_eq!(cache.get(7, 11), Some(page(1)));
        assert_eq!(cache.get(7, 12), None);
        assert_eq!(cache.get(8, 11), None);
    }

    #[test]
    fn forget_drops_the_page() {
        let mut cache = PageCache::new(4 * PAGE_SIZE);
        cache.insert(7, 11, &page(1));
        cache.forget(7);
        assert_eq!(cache.get(7, 11), None);
    }

    #[test]
    fn holds_at_most_its_capacity_and_keeps_recently_used_pages() {
        let mut cache = PageCache::new(2 * PAGE_SIZE);
        cache.insert(1, 1, &page(1));
        cache.insert(2, 2, &page(2));
        cache.insert(3, 3, &page(3));
        let held = [1, 2, 3]
            .iter()
            .filter(|&&id| cache.get(id, id as u32).is_some())
            .count();
        assert_eq!(held, 2);
        assert_eq!(cache.get(3, 3), Some(page(3)));
        cache.insert(4, 4, &page(4));
        assert_eq!(cache.get(3, 3), Some(page(3)));
    }

    #[test]
    fn zero_capacity_caches_nothing() {
        let mut cache = PageCache::new(0);
        cache.insert(1, 1, &page(1));
        assert_eq!(cache.get(1, 1), None);
    }
}
