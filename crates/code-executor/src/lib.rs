//! What the Code app and `tess-code-executor`, its program on another device, have in common: the
//! messages between them, moving work with git, and the tools for agents. See
//! `docs/code-executor/index.md`.

pub mod daemon;
pub mod git;
pub mod install;
pub mod mcp;
pub mod protocol;
mod session;
pub mod transfer;

/// Names an agent to what answers its requests.
pub const AGENT: &str = "TESS_CODE_AGENT";
