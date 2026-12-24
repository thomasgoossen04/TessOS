//! The compiler driver: tokens in, the pieces `shader!` expands to out.

use super::check::check;
use super::glsl::{self, Glsl};
use super::ir::Program;
use super::lex::{Result, Token, error};
use super::parse::parse;
use super::spirv::{self, Emitted};

pub(crate) struct Compiled {
    pub program: Program,
    pub spirv: Emitted,
    pub glsl: Glsl,
}

pub(crate) fn compile_tokens(tokens: Vec<Token>) -> Result<Compiled> {
    let module = parse(tokens)?;
    let program = check(module)?;
    match spirv::emit(&program) {
        Ok(spirv) => Ok(Compiled {
            glsl: glsl::emit(&program),
            program,
            spirv,
        }),
        Err(message) => error(0, format!("internal shader compiler error: {message}")),
    }
}

/// Compiles source text; errors carry byte offsets into `source`.
#[cfg(test)]
pub(crate) fn compile_source(source: &str) -> Result<Compiled> {
    let tokens = super::lex::lex(source)?;
    let offsets: Vec<usize> = tokens.iter().map(|t| t.span).collect();
    compile_tokens(tokens).map_err(|mut e| {
        e.span = offsets.get(e.span).copied().unwrap_or(source.len());
        e
    })
}
