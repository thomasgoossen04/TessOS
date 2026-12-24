# Random numbers

`Rng` is a small, fast random number generator (wyrand: 8 bytes of state, a few instructions per
number). It covers what games, simulations, tests and sampling need, without the `rand` crate and its
dependency tree. It is **not** for cryptography: keys, tokens and passwords need a cryptographic
generator.

```rust
use g1_core::Rng;

let mut rng = Rng::from_entropy();
let damage = rng.range(10..20);
let crit = rng.f32() < 0.1;
let mut deck: Vec<u32> = (0..52).collect();
rng.shuffle(&mut deck);
let card = rng.pick(&deck);
assert!((10..20).contains(&damage) && card.is_some() && (crit || !crit));
```

## Seeds

- `Rng::new(seed)` gives the same sequence for the same seed, on every platform and in every
  version of `g1-core` (a test pins it). Use it for replays, procedural generation and tests.
- `Rng::from_entropy()` seeds from the OS, so every run differs.

Give each thread or job its own `Rng`, for example `Rng::new(base_seed + job_index)`: an `Rng` is
plain data, not shared state.

## Methods

| Method | Returns |
|--------|---------|
| `u64()`, `u32()` | any value of the type |
| `f64()`, `f32()` | a value in `[0, 1)` |
| `bool()` | `true` or `false` |
| `range(a..b)` | a value in `[a, b)`, for every integer type up to 64 bits and for floats; panics if empty |
| `pick(&items)` | a random item, `None` if `items` is empty |
| `shuffle(&mut items)` | puts the items in a random order |

Integer ranges are unbiased: every value is equally likely, however large the range.
