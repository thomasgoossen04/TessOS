# Arena

An `Arena` is memory for data that is thrown away all at once: everything built while handling one
frame, one request or one compiler pass. Allocating is a pointer bump, freeing is one `reset()`, and
values inside can point at each other with plain references, because they all live exactly as long
as the arena.

```rust
use g1_core::Arena;

#[derive(Clone, Copy)]
struct Node<'a> { name: &'a str, parent: Option<&'a Node<'a>> }

let mut arena = Arena::new();
for frame in 0..3 {
    let root = arena.alloc(Node { name: "root", parent: None });
    let child = arena.alloc(Node { name: arena.alloc_str(&format!("child {frame}")), parent: Some(root) });
    assert_eq!(child.parent.map(|p| p.name), Some("root"));
    arena.reset();
}
```

## What it can hold

| Method | Allocates |
|--------|-----------|
| `alloc(value)` | one value, returned as `&mut T` |
| `alloc_slice_copy(&items)` | a copy of a slice of `Copy` values |
| `alloc_slice_fill(len, value)` | `len` copies of a `Copy` value |
| `alloc_str(s)` | a copy of a string |

All of them take `&self`, so you can hold many allocations at once. `reset()` and dropping the arena
take `&mut self` / ownership, so the borrow checker ensures nothing from the arena is used after it.

An arena only holds types without `Drop`: it never runs destructors, so a `String` or `Vec` inside
it would leak. Store `&str` and `&[T]` from the arena instead. This is checked when the code is
compiled for real (`cargo build`, `cargo test`); `cargo check` alone doesn't report it.

```rust,compile_fail
let arena = g1_core::Arena::new();
arena.alloc(String::from("would leak"));
```

## Memory

The arena allocates blocks from the system, starting at 4 KiB and doubling in size. `reset()` frees
them and keeps one block as large as all of them together, so a workload that needs about the same
memory each round allocates from the system only in the first round. `with_capacity(bytes)` starts
with a block of that size, and `capacity()` tells how many bytes the arena holds.

An `Arena` can be sent to another thread but not shared between threads; give each job its own.
