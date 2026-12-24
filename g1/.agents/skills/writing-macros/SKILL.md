---
name: writing-macros
description: How to write macros in g1 - when a macro is justified, macro_rules first, proc macros written by hand without syn/quote/proc-macro2, the $crate front-end pattern, error spans, and how to test expansions. Use before writing or changing any macro_rules! or proc macro.
---

# Writing macros

Macros are a first-class tool in g1: `parallel_for!` gives Rust Vex's `parallel for`, and `g1-gpu`
turns Rust-like shader code into SPIR-V, MSL, HLSL or GLSL at compile time. A macro earns its place
when it removes boilerplate people write all the time, or makes something possible that plain Rust
can't express.

## Rules

1. **Expansion is code you could have written by hand.** A user who reads the expansion should find
   plain calls into the block's normal public API, not hidden state or surprising control flow.
   Everything a macro does should also be reachable without it, except for language-level features
   like the shader DSL.
2. **`macro_rules!` first.** Use a proc macro only when you need to inspect syntax that
   `macro_rules!` can't match, generate items from parsed input, or translate code (shaders).
3. **No `syn`, `quote` or `proc-macro2`.** They are a large share of Rust build time. Proc macros use
   only the compiler's `proc_macro` crate and parse by hand. This takes more work; it is worth it.
4. **Errors point at the user's code** with a clear message (see below). A macro must never panic on
   bad input.
5. **Proc macros are pure and quick**: no file system, network or environment access except where it
   is the whole point (e.g. a shader include), and no heavy work per call.

## Layout

- A block's proc macros live in `crates/<block>-macros/` (`g1-<block>-macros`, `proc-macro = true`).
  Users never depend on it directly: the block re-exports what it needs.
- When a second macro crate needs the same token-handling helpers, move them into one shared plain
  library crate (`crates/macro-util`, `g1-macro-util`) instead of copying them. A normal library can
  use `extern crate proc_macro;` and be shared by proc-macro crates.

## Naming the runtime crate: the `$crate` front-end

Generated code has to name items of the runtime crate, but users may depend on `g1` (where the block
is `g1::core` or `g1::gpu`) or on the block directly. Hard-coded paths like `::g1_core::...` break one
of the two. Solve this the same way for every function-like macro: the public macro is a
`macro_rules!` front-end in the runtime crate that passes `$crate` to the hidden proc macro.

```rust
// g1-core/src/lib.rs
#[doc(hidden)]
pub use g1_core_macros as __macros;

/// Runs the body for each element in parallel.
#[macro_export]
macro_rules! parallel_for {
    ($($tokens:tt)*) => { $crate::__macros::parallel_for!($crate; $($tokens)*) };
}
```

The proc macro reads everything before the first `;` as the crate path and puts it in front of every
runtime path it generates (`$crate::jobs::run(...)`).

Attribute and derive macros can't have a `macro_rules!` front-end. They default to the umbrella's
path (`::g1::<block>`) and accept an override, `#[gpu::shader(crate = g1_gpu)]`, which g1's own
crates and tests use.

## Parsing by hand

- Turn the `proc_macro::TokenStream` into a small owned tree of your own (identifiers, punctuation,
  literals, groups, each with its `Span`) at the boundary, and parse that with a plain cursor:
  `peek`, `next`, `expect_ident`, `expect_punct(',')`, ...
- Parse into plain structs that describe the input (`ParallelFor { binding, range, body }`). Then
  generate code from those structs. Keep the two steps separate.
- Accept only the syntax you document. Reject everything else with an error instead of guessing.

## Generating code

- Build the output as a `String` with `format!`/`write!` and `parse()` it into a `TokenStream` at
  the end. It is readable and lets you unit test generation without the compiler.
- Pass the user's own tokens (expressions, bodies) through unchanged, as the original tokens, so
  their spans and error messages stay correct. Only the glue you add comes from strings.
- Use fully qualified paths in generated glue (`::core::option::Option`, `$crate::...`) so it doesn't
  depend on what the user imported, and prefix hidden local names with `__g1_`.

## Errors

Report errors as `compile_error!` with the span of the offending token, so the editor underlines the
right place:

```rust
fn error(span: Span, msg: &str) -> TokenStream {
    // Build `::core::compile_error!("msg")` from tokens and give each token `span`.
}
```

Messages say what was expected and what was found: `expected `in` after the loop variable, found `,``.
Stop at the first error unless reporting more is easy and useful.

## Testing

`proc_macro` types only work while the compiler runs a macro, so organize code for testing:

- **Unit tests** cover the parts that don't touch `proc_macro`: code generation from the parsed
  structs (compare the generated string), and parsing if the parser works on your own token tree.
- **Usage tests** live in the runtime crate (`#[cfg(test)]` or `tests/`): they call the public macro
  and check what the generated code does.
- **Error tests** are `compile_fail` doc tests on the public macro, one per error case:

```rust
/// ```compile_fail
/// g1_core::parallel_for!(x, in 0..10 { });
/// ```
```

Look at an expansion with `cargo rustc --profile=check -- -Zunpretty=expanded` (needs a nightly
toolchain); don't add tools or dependencies for it.
