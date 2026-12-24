# Pool and Handle

`Pool<T>` stores values and gives back a `Handle<T>` for each. Handles replace references between
objects: they are `Copy`, carry no lifetime, and can be stored anywhere, so a graph of objects that
point at each other needs no `Rc<RefCell<..>>` and no fight with the borrow checker.

```rust
use g1_core::{Handle, Pool};

struct Unit { name: String, target: Option<Handle<Unit>> }

let mut units = Pool::new();
let orc = units.insert(Unit { name: "orc".into(), target: None });
let elf = units.insert(Unit { name: "elf".into(), target: Some(orc) });
units[orc].target = Some(elf);

let target = units[elf].target.expect("the elf has a target");
assert_eq!(units[target].name, "orc");

units.remove(orc);
assert!(units.get(target).is_none());
```

## Stale handles

A handle is a slot index plus a generation. Removing a value bumps its slot's generation, so every
handle to it becomes *stale*: `get` returns `None`, `contains` returns `false`, and indexing with
`pool[handle]` panics. When a new value reuses the slot it gets the new generation, so an old handle
never reaches the new value by accident.

Use `pool[handle]` when the value must exist (a stale handle there is a bug), and `get` when it may
have been removed.

## Side tables

`handle.index()` is the slot index, which stays below the most values the pool has ever held at
once. Data that only some systems need can live in a separate `Vec` indexed by it, next to the pool,
instead of in `T`.

## Iterating

`iter()` and `iter_mut()` visit every value with its handle, in slot order. They skip empty slots,
but still have to step over them: their cost follows the most values the pool has held at once, not
how many it holds now.
