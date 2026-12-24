# parallel_for!

`parallel_for!` is a `for` loop that runs on every core. It is the main way to use the
[job pool](jobs.md): write the loop as you would sequentially, and the macro splits it into chunks,
runs each chunk as a job and waits for all of them.

```rust
use g1_core::parallel_for;

struct Particle { pos: f32, vel: f32, mass: f32 }

fn step(particles: &mut [Particle], dt: f32) {
    parallel_for!(p in &mut *particles {
        p.pos += p.vel * dt;
    });
}

fn mass_stats(particles: &[Particle]) -> (f32, f32) {
    let mut total = 0.0;
    let mut heaviest = 0.0;
    parallel_for!(p in particles reduce(+: total, max: heaviest) {
        total += p.mass;
        if p.mass > heaviest { heaviest = p.mass; }
    });
    (total, heaviest)
}

let mut ps: Vec<Particle> = (0..1000).map(|i| Particle { pos: 0.0, vel: 1.0, mass: i as f32 }).collect();
step(&mut ps, 0.5);
assert_eq!(ps[10].pos, 0.5);
assert_eq!(mass_stats(&ps), (499_500.0, 999.0));
```

## What it loops over

| Form | The loop variable is |
|------|----------------------|
| `i in 0..n` | each `usize` in the range |
| `x in &items` or `x in slice` | `&T` for each item of a slice, `Vec` or array |
| `x in &mut items` | `&mut T` for each item |
| `i, x in &items` / `i, x in &mut items` | the item's index, then the item |

The macro tells the forms apart by their tokens: a source with `..` in it is a range of `usize`,
one that starts with `&mut` is looped over mutably, and anything else must be something a `&[T]` can
be borrowed from (`&items`, or a `&[T]` parameter as is). A `&mut [T]` parameter is written
`&mut *items`. The loop variable is a pattern, as in a normal `for`: `&(a, b) in &pairs` works.

## Reductions

The body may write only to the loop variable (through `&mut`) and to the variables listed in
`reduce(op: variable, ...)`. Anything else is a compile error, because two chunks could write it at
the same time. Each listed variable must be a `mut` local declared before the loop.

| Op | Types | Each chunk starts at |
|----|-------|----------------------|
| `+`, `*` | numbers | `0`, `1` |
| `^` | integers, `bool` | `0` / `false` |
| `min`, `max` | numbers (anything `PartialOrd + Copy`) | the variable's value before the loop |
| `&`, `\|` | integers, `bool` | the variable's value before the loop |
| `&&`, `\|\|` | `bool` | the variable's value before the loop |

Each chunk works on its own copy of the variable, and afterwards the copies are combined into the
variable **in chunk order**. A floating-point sum therefore gives the same result on every run with
the same number of workers. It can differ in the last bits from a sequential loop, which adds in a
different order.

Inside the body the variable is the chunk's copy: write `total += x`, not something that depends on
other chunks.

## Control flow

`continue` skips to the next item, as usual. `break` and `return` can't leave the body, since every
chunk runs as its own job; the macro rejects them with an error. Loops and closures inside the body
may use them freely.

## How it splits the work

The items are split into contiguous chunks, at most `min(len, 4 × (workers + 1), 256)` of them, so
each thread gets a few chunks and a slow one can be balanced out by the others. With
`G1_WORKERS=0` the whole loop runs on the calling thread, in order.

The body should do enough work per item to be worth a job: a loop of a few thousand additions is
faster sequentially.

## Without the macro

The macro expands to plain function calls you can use directly when it fits better:

- `parallel_for_each(range, |i| ...)` and `parallel_for_each_mut(&mut items, |i, x| ...)`;
- `parallel_map(&items, |x| ...)`, which returns a `Vec` in the order of `items`;
- `parallel_chunks(range, |chunk_range| ...)` and `parallel_chunks_mut(&mut items, |start, chunk| ...)`,
  which return one result per chunk in chunk order; `parallel_for!` expands to these two.

```rust
let squares = g1_core::parallel_map(&[1, 2, 3, 4], |x| x * x);
assert_eq!(squares, [1, 4, 9, 16]);
```
