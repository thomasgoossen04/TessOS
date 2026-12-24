# error!

`error!` declares an error enum together with the message of each variant. It writes the
`Display`, `Debug`, `std::error::Error` and `From` impls that every error type in Rust needs, which
`thiserror` otherwise generates through `syn`. It is a `macro_rules!` macro, so it costs nothing
noticeable to compile.

```rust
g1_core::error! {
    /// What can go wrong while loading a level.
    pub enum LevelError {
        /// The file can't be read.
        Io { source: std::io::Error } => "can't read the level: {source}",
        BadTile { x: u32, y: u32, tile: char } => "unknown tile {tile:?} at {x},{y}",
        Empty => "the level has no tiles",
    }
}

fn parse(text: &str) -> Result<Vec<char>, LevelError> {
    if text.is_empty() {
        return Err(LevelError::Empty);
    }
    let mut tiles = Vec::new();
    for (y, line) in text.lines().enumerate() {
        for (x, tile) in line.chars().enumerate() {
            if !"#.".contains(tile) {
                return Err(LevelError::BadTile { x: x as u32, y: y as u32, tile });
            }
            tiles.push(tile);
        }
    }
    Ok(tiles)
}

fn load(path: &str) -> Result<Vec<char>, LevelError> {
    let text = std::fs::read_to_string(path)?;
    parse(&text)
}

assert_eq!(parse("#.\n.x").unwrap_err().to_string(), "unknown tile 'x' at 1,1");
assert!(matches!(load("/no/such/level"), Err(LevelError::Io { .. })));
```

## Variants

Each variant is followed by `=>` and its message, a format string:

- `Name => "message"`: a variant without data.
- `Name { field: Type, ... } => "message with {field}"`: the message can use any field by name, with
  the usual format specs (`{tile:?}`, `{size:.1}`). Fields the message doesn't use are fine.
- `Name { source: OtherError } => "... {source}"`: a variant with exactly one field named `source`
  wraps another error. It gets a `From<OtherError>` impl, so `?` converts into it, and
  `Error::source()` returns it, so error reporters can show the chain. Two such variants can't wrap
  the same type, as their `From` impls would conflict.

Tuple variants (`Io(std::io::Error)`) aren't accepted: named fields keep the messages readable. Doc
comments and attributes on the enum and on variants are kept, and `#[derive(...)]` on the enum adds to
the `Debug` that `error!` always derives.

## Messages

Messages say what went wrong in the terms of the caller, in lower case without a trailing period, so
they read well when chained: `can't load level 3: can't read the level: No such file or directory`.
How each block designs its error type is in the `writing-g1` skill.
