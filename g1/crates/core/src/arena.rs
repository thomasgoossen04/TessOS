//! `Arena`: a bump allocator for data that is freed all at once. Allocation moves a pointer through
//! the current block; when it is full, a block twice the size is added. `reset` frees everything
//! and keeps one block as large as all of them together, so a steady workload stops allocating.
//! Only types without `Drop` may be stored, so nothing ever needs to be dropped one by one.

use std::alloc::{self, Layout};
use std::cell::{Cell, UnsafeCell};
use std::ptr::{self, NonNull};

const MIN_BLOCK: usize = 4096;
const BLOCK_ALIGN: usize = 16;

struct Block {
    start: NonNull<u8>,
    size: usize,
}

impl Block {
    fn new(size: usize) -> Block {
        let layout = block_layout(size);
        // SAFETY: `layout` has a non-zero size.
        let start = unsafe { alloc::alloc(layout) };
        let Some(start) = NonNull::new(start) else {
            alloc::handle_alloc_error(layout);
        };
        Block { start, size }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: `start` was allocated in `Block::new` with this same layout.
        unsafe { alloc::dealloc(self.start.as_ptr(), block_layout(self.size)) };
    }
}

fn block_layout(size: usize) -> Layout {
    Layout::from_size_align(size, BLOCK_ALIGN).expect("arena block sizes are far below isize::MAX")
}

/// Memory for values that all live until the arena is reset or dropped. Allocating takes `&self`,
/// so many values can be allocated and used at the same time.
///
/// ```
/// let arena = g1_core::Arena::new();
/// let name = arena.alloc_str("player");
/// let scores = arena.alloc_slice_copy(&[3, 1, 2]);
/// scores.sort();
/// assert_eq!((name, &scores[..]), ("player", &[1, 2, 3][..]));
/// ```
pub struct Arena {
    blocks: UnsafeCell<Vec<Block>>,
    next: Cell<*mut u8>,
    end: Cell<*mut u8>,
}

// SAFETY: the arena owns its blocks, and moving it needs `&mut`/ownership, so no reference into the
// blocks is alive while it moves. The values in it have no `Drop` and are never touched by the arena
// itself, so which thread frees the blocks doesn't matter.
unsafe impl Send for Arena {}

impl Default for Arena {
    fn default() -> Self {
        Arena {
            blocks: UnsafeCell::new(Vec::new()),
            next: Cell::new(ptr::null_mut()),
            end: Cell::new(ptr::null_mut()),
        }
    }
}

impl Arena {
    pub fn new() -> Arena {
        Arena::default()
    }

    /// An arena whose first block holds at least `bytes`.
    pub fn with_capacity(bytes: usize) -> Arena {
        let arena = Arena::new();
        if bytes > 0 {
            arena.add_block(bytes);
        }
        arena
    }

    /// Moves `value` into the arena. `T` must not implement `Drop` (checked at compile time).
    #[expect(
        clippy::mut_from_ref,
        reason = "every allocation is new, unaliased memory"
    )]
    pub fn alloc<T>(&self, value: T) -> &mut T {
        const {
            assert!(
                !std::mem::needs_drop::<T>(),
                "an Arena only holds types without Drop"
            )
        };
        let p = self.alloc_raw(Layout::new::<T>()).cast::<T>();
        // SAFETY: `p` is fresh memory, aligned and large enough for a `T`, that nothing else
        // refers to; it stays valid until `reset` or drop, which need `&mut self`.
        unsafe {
            p.write(value);
            &mut *p
        }
    }

    /// Copies `items` into the arena.
    #[expect(
        clippy::mut_from_ref,
        reason = "every allocation is new, unaliased memory"
    )]
    pub fn alloc_slice_copy<T: Copy>(&self, items: &[T]) -> &mut [T] {
        let layout = Layout::for_value(items);
        let p = self.alloc_raw(layout).cast::<T>();
        // SAFETY: as in `alloc`, for `items.len()` values; `items` can't overlap fresh memory.
        unsafe {
            ptr::copy_nonoverlapping(items.as_ptr(), p, items.len());
            std::slice::from_raw_parts_mut(p, items.len())
        }
    }

    /// A slice of `len` copies of `value`.
    #[expect(
        clippy::mut_from_ref,
        reason = "every allocation is new, unaliased memory"
    )]
    pub fn alloc_slice_fill<T: Copy>(&self, len: usize, value: T) -> &mut [T] {
        let layout = Layout::array::<T>(len).expect("arena slice too large");
        let p = self.alloc_raw(layout).cast::<T>();
        // SAFETY: as in `alloc`, for `len` values, each written before the slice is made.
        unsafe {
            for i in 0..len {
                p.add(i).write(value);
            }
            std::slice::from_raw_parts_mut(p, len)
        }
    }

    pub fn alloc_str(&self, s: &str) -> &str {
        let bytes = self.alloc_slice_copy(s.as_bytes());
        // SAFETY: the bytes were copied from a `str`, so they are valid UTF-8.
        unsafe { std::str::from_utf8_unchecked(bytes) }
    }

    /// Frees every value at once. Keeps one block as large as all current blocks together.
    pub fn reset(&mut self) {
        let blocks = self.blocks.get_mut();
        if blocks.len() > 1 {
            let total = blocks.iter().map(|b| b.size).sum();
            blocks.clear();
            blocks.push(Block::new(total));
        }
        let (start, size) = blocks
            .last()
            .map_or((ptr::null_mut(), 0), |b| (b.start.as_ptr(), b.size));
        self.use_block(start, size);
    }

    /// The total size of the arena's blocks, in bytes.
    pub fn capacity(&self) -> usize {
        // SAFETY: `blocks` is only changed by `add_block` and `reset`, neither of which can run
        // during this call (no reentrancy, and the arena is not `Sync`).
        unsafe { (*self.blocks.get()).iter().map(|b| b.size).sum() }
    }

    fn alloc_raw(&self, layout: Layout) -> *mut u8 {
        if layout.size() == 0 {
            return ptr::without_provenance_mut(layout.align());
        }
        if let Some(p) = self.bump(layout) {
            return p;
        }
        self.add_block(layout.size() + layout.align());
        self.bump(layout)
            .expect("a new block is large enough for the allocation that needed it")
    }

    fn bump(&self, layout: Layout) -> Option<*mut u8> {
        let next = self.next.get();
        let padding = next.align_offset(layout.align());
        let available = (self.end.get() as usize).checked_sub(next as usize)?;
        if padding.checked_add(layout.size())? > available {
            return None;
        }
        let p = next.wrapping_add(padding);
        self.next.set(p.wrapping_add(layout.size()));
        Some(p)
    }

    fn add_block(&self, min_size: usize) {
        // SAFETY: no reference into `blocks` is held anywhere: values point into the blocks' memory,
        // not into the Vec, and the arena is not `Sync`.
        let blocks = unsafe { &mut *self.blocks.get() };
        let last = blocks.last().map_or(0, |b| b.size);
        let size = min_size.max(last * 2).max(MIN_BLOCK);
        let block = Block::new(size);
        self.use_block(block.start.as_ptr(), size);
        blocks.push(block);
    }

    fn use_block(&self, start: *mut u8, size: usize) {
        self.next.set(start);
        self.end.set(start.wrapping_add(size));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_their_contents() {
        let arena = Arena::new();
        let a = arena.alloc(1u8);
        let b = arena.alloc(2u64);
        let c = arena.alloc([3u16; 3]);
        *a += 10;
        assert_eq!((*a, *b, *c), (11, 2, [3, 3, 3]));
    }

    #[test]
    fn allocations_are_aligned() {
        #[repr(align(64))]
        struct Big(#[expect(dead_code, reason = "only the alignment matters")] u8);
        let arena = Arena::new();
        arena.alloc(1u8);
        let big = arena.alloc(Big(0));
        assert_eq!(std::ptr::from_mut(big) as usize % 64, 0);
    }

    #[test]
    fn grows_past_the_first_block() {
        let arena = Arena::new();
        let slices: Vec<&mut [u32]> = (0..100).map(|i| arena.alloc_slice_fill(1000, i)).collect();
        assert!(
            slices
                .iter()
                .enumerate()
                .all(|(i, s)| s.iter().all(|&x| x == i as u32))
        );
        assert!(arena.capacity() >= 400_000);
    }

    #[test]
    fn reset_keeps_one_block_large_enough_for_everything() {
        let mut arena = Arena::new();
        for _ in 0..100 {
            arena.alloc_slice_fill(1000, 0u32);
        }
        let capacity = arena.capacity();
        arena.reset();
        assert_eq!(arena.capacity(), capacity);
        for _ in 0..100 {
            arena.alloc_slice_fill(1000, 0u32);
        }
        assert_eq!(arena.capacity(), capacity);
    }

    #[test]
    fn zero_sized_values_take_no_space() {
        let arena = Arena::new();
        arena.alloc(());
        arena.alloc_slice_copy::<u64>(&[]);
        assert_eq!(arena.capacity(), 0);
    }
}
