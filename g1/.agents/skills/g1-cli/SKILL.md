---
name: g1-cli
description: Command line parsing with g1-cli (and g1-cli-macros) - derive Args on a struct and Commands on an enum for options, positionals, subcommands and generated help, parse/try_parse, cli::Error. Use when writing a command line program (instead of clap) or changing anything in crates/cli or crates/cli-macros.
---

# g1-cli

Read [the guide](../../../docs/cli/index.md) for the attributes, field types and command line rules.

## What's in it

- `Args` (trait and derive): `parse()` exits on help and errors, `try_parse(args)` returns them,
  `help()` gives the text. `args` exclude the program's name.
- `Commands` (trait and derive): the subcommands a `#[command]` field holds.
- `Error`: what `try_parse` returns, including `Help`.

## How it's built

- `crates/cli/src/spec.rs`: the constant `Spec`/`Arg`/`Sub` description the derives write.
- `parse.rs`: `match_args` checks the whole line against a `Spec` and collects text per argument;
  `Matches` then converts it. Only the conversion methods are generic.
- `help.rs`: usage and help text from a `Spec`.
- `crates/cli-macros`: `parse.rs` builds the structs in `model.rs` and rejects bad declarations;
  `generate.rs` writes the impls as text and splices the user's types back in as tokens, so type
  errors point at them.

Invariants:

- The derives use the hidden `__private` items and the hidden trait items; change both crates
  together.
- An argument's index in `Spec::args` is its index in `Matches::values` and in generated code.
- `Matches::required` and `command` rely on `check_required` having run.
- `suffix` in `parse.rs` is `unsafe`: split an argument only directly after valid UTF-8.
- A command with subcommands has no positionals, which the derive enforces.

## Changing it

- A new field shape or attribute is checked in `cli-macros/src/parse.rs`, so the parser never sees
  a `Spec` it cannot read. Add a `compile_fail` doc test on `Args` for each rejection.
- Behaviour is tested in `crates/cli/tests/parse.rs`, which pins the full help text of one command.
- Run `cargo test -p g1-cli -p g1-cli-macros` and `cargo run -p example-cli`.
