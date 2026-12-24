//! The shader compiler: text or tokens in, SPIR-V, GLSL and reflection out. Pipeline: `lex` -> `parse`
//! (syntax tree) -> `check` (typed IR) -> `spirv` and `glsl`.

pub(crate) mod ast;
pub(crate) mod check;
pub(crate) mod compile;
pub(crate) mod glsl;
pub(crate) mod glue;
pub(crate) mod intrinsics;
pub(crate) mod ir;
pub(crate) mod layout;
pub(crate) mod lex;
pub(crate) mod parse;
pub(crate) mod rustgen;
pub(crate) mod spirv;
pub(crate) mod spv;
#[cfg(test)]
mod tests;
