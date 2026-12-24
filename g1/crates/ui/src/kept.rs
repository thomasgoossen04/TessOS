//! `Kept`: what elements remember from frame to frame, by id. Ids come and go with an app's data,
//! so the ones no frame has used for the longest are forgotten once there are many.

use g1_core::HashMap;

use crate::event::ElementId;

/// How many ids are kept at least.
pub(crate) const LIMIT: usize = 4096;

#[derive(Debug)]
pub(crate) struct Kept<T> {
    /// The values with the frame that last used them.
    map: HashMap<ElementId, (T, u64)>,
    limit: usize,
}

impl<T> Default for Kept<T> {
    fn default() -> Kept<T> {
        Kept {
            map: HashMap::default(),
            limit: LIMIT,
        }
    }
}

impl<T: Copy> Kept<T> {
    /// The value of `id`, noting that `frame` used it.
    pub(crate) fn get(&mut self, id: ElementId, frame: u64) -> Option<T> {
        let (value, used) = self.map.get_mut(&id)?;
        *used = frame;
        Some(*value)
    }

    pub(crate) fn peek(&self, id: ElementId) -> Option<T> {
        self.map.get(&id).map(|&(value, _)| value)
    }

    pub(crate) fn insert(&mut self, id: ElementId, value: T, frame: u64) {
        if self.map.len() >= self.limit && !self.map.contains_key(&id) {
            self.forget(frame);
        }
        self.map.insert(id, (value, frame));
    }

    /// Drops the half unused for longest, sparing what this frame or the one before used.
    fn forget(&mut self, frame: u64) {
        let in_use = frame.saturating_sub(1);
        let mut unused: Vec<u64> = self.map.values().map(|&(_, used)| used).collect();
        unused.retain(|&used| used < in_use);
        if !unused.is_empty() {
            let middle = unused.len() / 2;
            let cutoff = *unused.select_nth_unstable(middle).1;
            self.map.retain(|_, (_, used)| *used > cutoff);
        }
        // With most of them in use, looking again at every insert would be slow.
        self.limit = (self.map.len() * 2).max(LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(i: u64) -> ElementId {
        ElementId::new("kept").child(i)
    }

    #[test]
    fn stays_bounded_and_keeps_what_is_in_use() {
        let mut kept = Kept::default();
        for frame in 0..100_000 {
            kept.insert(id(frame), 1.0, frame);
            if frame == 0 {
                kept.insert(id(u64::MAX), 7.0, frame);
            }
            assert_eq!(kept.get(id(u64::MAX), frame), Some(7.0));
        }
        assert!(kept.map.len() <= LIMIT);
        assert_eq!(kept.peek(id(99_999)), Some(1.0));
        assert_eq!(kept.peek(id(0)), None);
    }

    #[test]
    fn more_than_the_limit_can_be_in_use_at_once() {
        let mut kept = Kept::default();
        let count = LIMIT as u64 * 3;
        for frame in 0..3 {
            for i in 0..count {
                kept.insert(id(i), i, frame);
            }
        }
        assert!((0..count).all(|i| kept.peek(id(i)) == Some(i)));
    }
}
