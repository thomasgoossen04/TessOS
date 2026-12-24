//! The proc macros behind `g1-gpu`. Users reach them through `g1_gpu::shader!`, whose
//! `macro_rules!` front-end passes `$crate` as the first tokens, followed by `;`. The compiler
//! behind it lives in `shader/`; see `docs/gpu/shaders.md`.

use proc_macro::TokenStream;

mod shader;

/// See `g1_gpu::shader!`.
#[proc_macro]
pub fn shader(input: TokenStream) -> TokenStream {
    shader::glue::expand(input)
}
