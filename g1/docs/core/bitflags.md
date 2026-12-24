# bitflags!

`bitflags!` declares a set of named bit flags stored in one unsigned integer: options, permissions,
input buttons, dirty markers. It replaces the `bitflags` crate with a short `macro_rules!` macro.

```rust
g1_core::bitflags! {
    /// Which buttons are held this frame.
    pub struct Buttons: u16 {
        const A = 1 << 0;
        const B = 1 << 1;
        const START = 1 << 2;
        const FACE = Self::A.bits() | Self::B.bits();
    }
}

let mut held = Buttons::A | Buttons::START;
assert!(held.contains(Buttons::A));
assert!(held.intersects(Buttons::FACE));
held.set(Buttons::START, false);
held |= Buttons::B;
assert!(held.contains(Buttons::FACE));
assert_eq!(format!("{held:?}"), "Buttons(A | B | FACE)");
```

## What it generates

The struct wraps the integer type given after `:` (`u8` to `u128`) and derives `Clone`, `Copy`,
`PartialEq`, `Eq`, `Hash` and `Default` (no flags set). Each `const` becomes an associated constant;
a value may combine earlier flags, as `FACE` does above.

| Method or operator | Does |
|--------------------|------|
| `empty()`, `all()` | no flags, every declared flag |
| `contains(f)`, `intersects(f)` | all of `f` set, any of `f` set |
| `insert(f)`, `remove(f)`, `toggle(f)`, `set(f, on)` | change flags in place |
| `\|`, `&`, `^`, `-`, `!` (and `\|=`, `&=`, `^=`, `-=`) | union, intersection, symmetric difference, difference, complement |
| `bits()` | the integer |
| `from_bits(n)` | `None` if `n` has a bit no flag declares |
| `from_bits_truncate(n)` | drops undeclared bits |
| `Debug` | `Name(A \| B)`, or `Name(empty)` |

A value only ever holds declared bits: `!` and `from_bits_truncate` mask the rest away, and
`from_bits` rejects them. To store flags in a file or send them over a network, write `bits()` and read
back with `from_bits`, so data from a newer version with unknown flags is noticed.
