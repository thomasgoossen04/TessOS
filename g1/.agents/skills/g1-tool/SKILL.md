---
name: g1-tool
description: The `g1` command (run as `cargo g1` in its repository) that prints g1's API, guides, examples, source and skills in small parts for AI agents - docs, search, example, src, skill. Use to look up anything in g1 without opening whole files, and when changing anything in tool/.
---

# g1-tool

`cargo g1 skill` explains the commands; [the guide](../../../docs/tool/index.md) says how it works.
In the repository it is `cargo g1 <command>`; elsewhere the installed program is `g1`.

## How it's built

- `lex.rs`: tokens with byte ranges; every opening bracket knows its closing one.
- `parse.rs`: `Item`s in one flat list per crate, linked by index. Declarations inside `error!` and
  `bitflags!` are read as items (`Item::declared_by`).
- `library.rs`: reads all crates in parallel, resolves names through `use`, links impls to their
  types and collects each block's `Export`s. Item 0 of a crate is its root module.
- `markdown.rs`: guides and skills, their sections, and the "What's in it" tables.
- `find.rs`: what a path on the command line names, and suggestions.
- `docs.rs`, `search.rs`, `example.rs`, `source.rs`: one command each, returning text.
- `output.rs` cuts answers into pages; `locate.rs` finds the checkout; `session.md` is the text of
  `g1 skill`, with the blocks filled in.

Invariants:

- Nothing fails on odd source. The scanner steps over what it doesn't know.
- A name can resolve to several items, such as a trait and its derive macro.
- `MAX_DEPTH` ends `use` cycles: `pub use image::image` looks up `image` in the module it is in.

## Changing it

- Every line printed costs an agent tokens. Leave out what the reader can do without.
- `session.md` is read in every session of every project that uses g1: keep it short, and link to
  `g1 skill writing-g1` instead of copying rules.
- `repo_tests.rs` runs on this repository. It fails when a `g1::..` path or a `g1 docs ..` command in
  a guide or skill names something that doesn't exist, or a `pub use` can't be followed. A path
  that shows what not to write goes in `COUNTEREXAMPLES`.
- `tests/commands.rs` runs the program. After a change, also read a few real answers:
  `cargo g1 docs ui`, `cargo g1 docs cli::Args`, `cargo g1 src gpu`.
- A new macro in g1 that declares public items needs a case in `Parser::other`.
