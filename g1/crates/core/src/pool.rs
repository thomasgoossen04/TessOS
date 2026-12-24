//! `Pool<T>` stores values in slots and hands out `Handle<T>`s: an index plus a generation that
//! changes whenever a slot is freed, so a handle to a removed value is detected instead of quietly
//! pointing at whatever reused its slot. Freed slots are reused, newest first.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};

/// Refers to a value in a [`Pool<T>`]. Copyable, comparable and hashable, whatever `T` is.
pub struct Handle<T> {
    index: u32,
    generation: u32,
    _type: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// The slot index, which stays below the largest number of values the pool ever held at once.
    /// Use it to index side tables that live next to the pool.
    pub fn index(self) -> usize {
        self.index as usize
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Handle<T> {}

impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.generation == other.generation
    }
}

impl<T> Eq for Handle<T> {}

impl<T> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(u64::from(self.index) | u64::from(self.generation) << 32);
    }
}

impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handle({}v{})", self.index, self.generation)
    }
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Values of one type, each reachable through the [`Handle`] returned when it was inserted.
pub struct Pool<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    len: usize,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Pool {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Pool<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, value: T) -> Handle<T> {
        self.len += 1;
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                let index =
                    u32::try_from(self.slots.len()).expect("a Pool holds at most u32::MAX values");
                self.slots.push(Slot {
                    generation: 0,
                    value: None,
                });
                index
            }
        };
        let slot = &mut self.slots[index as usize];
        slot.value = Some(value);
        Handle {
            index,
            generation: slot.generation,
            _type: PhantomData,
        }
    }

    /// Removes the value and returns it, or `None` if the handle's value was already removed.
    /// Every other handle to it becomes stale.
    pub fn remove(&mut self, handle: Handle<T>) -> Option<T> {
        let slot = self.slots.get_mut(handle.index as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        let value = slot.value.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(handle.index);
        self.len -= 1;
        Some(value)
    }

    /// The value, or `None` if it was removed.
    pub fn get(&self, handle: Handle<T>) -> Option<&T> {
        let slot = self.slots.get(handle.index as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        slot.value.as_ref()
    }

    pub fn get_mut(&mut self, handle: Handle<T>) -> Option<&mut T> {
        let slot = self.slots.get_mut(handle.index as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        slot.value.as_mut()
    }

    pub fn contains(&self, handle: Handle<T>) -> bool {
        self.get(handle).is_some()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Removes every value; all handles become stale.
    pub fn clear(&mut self) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.value.take().is_some() {
                slot.generation = slot.generation.wrapping_add(1);
                self.free.push(index as u32);
            }
        }
        self.len = 0;
    }

    /// Every value with its handle, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            let value = slot.value.as_ref()?;
            Some((handle(index, slot.generation), value))
        })
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Handle<T>, &mut T)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(index, slot)| {
                let value = slot.value.as_mut()?;
                Some((handle(index, slot.generation), value))
            })
    }
}

fn handle<T>(index: usize, generation: u32) -> Handle<T> {
    Handle {
        index: index as u32,
        generation,
        _type: PhantomData,
    }
}

impl<T> Index<Handle<T>> for Pool<T> {
    type Output = T;

    /// Panics if the value was removed.
    fn index(&self, handle: Handle<T>) -> &T {
        self.get(handle)
            .unwrap_or_else(|| panic!("{handle:?} refers to a removed value"))
    }
}

impl<T> IndexMut<Handle<T>> for Pool<T> {
    fn index_mut(&mut self, handle: Handle<T>) -> &mut T {
        self.get_mut(handle)
            .unwrap_or_else(|| panic!("{handle:?} refers to a removed value"))
    }
}

impl<T: fmt::Debug> fmt::Debug for Pool<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserted_values_are_reachable() {
        let mut pool = Pool::new();
        let a = pool.insert("a");
        let b = pool.insert("b");
        assert_eq!((pool[a], pool[b]), ("a", "b"));
        assert_eq!(pool.len(), 2);
    }

    #[test]
    fn a_removed_value_makes_its_handle_stale() {
        let mut pool = Pool::new();
        let a = pool.insert(1);
        assert_eq!(pool.remove(a), Some(1));
        assert_eq!(pool.get(a), None);
        assert_eq!(pool.remove(a), None);
        assert!(pool.is_empty());
    }

    #[test]
    fn a_reused_slot_does_not_answer_to_the_old_handle() {
        let mut pool = Pool::new();
        let old = pool.insert(1);
        pool.remove(old);
        let new = pool.insert(2);
        assert_eq!(old.index(), new.index());
        assert_ne!(old, new);
        assert_eq!(pool.get(old), None);
        assert_eq!(pool[new], 2);
    }

    #[test]
    fn clear_makes_every_handle_stale() {
        let mut pool = Pool::new();
        let handles: Vec<_> = (0..5).map(|i| pool.insert(i)).collect();
        pool.clear();
        assert!(handles.iter().all(|&h| !pool.contains(h)));
        let h = pool.insert(9);
        assert_eq!(pool.iter().collect::<Vec<_>>(), [(h, &9)]);
    }

    #[test]
    fn iter_mut_changes_values() {
        let mut pool = Pool::new();
        let a = pool.insert(1);
        let b = pool.insert(2);
        pool.remove(a);
        for (_, v) in pool.iter_mut() {
            *v *= 10;
        }
        assert_eq!(pool[b], 20);
    }

    #[test]
    #[should_panic(expected = "refers to a removed value")]
    fn indexing_with_a_stale_handle_panics() {
        let mut pool = Pool::new();
        let a = pool.insert(1);
        pool.remove(a);
        let _ = pool[a];
    }
}
