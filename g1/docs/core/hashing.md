# Fast hash maps

`g1::HashMap` and `g1::HashSet` are std's `HashMap` and `HashSet` with a faster hasher. std hashes
keys with SipHash, which keeps an attacker who controls the keys from forcing collisions but costs
several times more per key. Most maps never see attacker-chosen keys, and for them `FastHasher` (the
multiply-rotate scheme of rustc's FxHash) makes lookups noticeably faster.

```rust
use g1_core::HashMap;

let mut ages: HashMap<&str, u32> = HashMap::default();
ages.insert("ada", 36);
*ages.entry("ada").or_default() += 1;
assert_eq!(ages["ada"], 37);
```

They are the std types, so every std method works. The one difference: create them with
`HashMap::default()` (or `with_capacity_and_hasher(n, FastState)`), since std only provides `new()`
for its own default hasher.

Keep std's `std::collections::HashMap` for maps whose keys come from untrusted input, such as a
server indexing request headers.

Hashes are the same on every run (there is no random seed), so iteration order is too, for the same
inserts on the same pointer width. Don't rely on it beyond that.
