//! A client for OpenAI-compatible model servers (llama.cpp's `llama-server`, Ollama, vLLM, LM
//! Studio, hosted APIs): chat answers streamed as they are generated, cancellation and timeouts,
//! tool calls and structured output with JSON schemas derived from Rust types, embeddings, usage
//! numbers, and a scripted fake server for tests. See `docs/llm/index.md`.

mod chat;
mod client;
mod error;
mod fake;
mod json;
mod schema;
mod wire;

pub use chat::{
    Cancel, Embeddings, Event, FinishReason, Format, Message, Request, Response, Role, Tool,
    ToolCall, Usage,
};
pub use client::{Client, Options};
pub use error::Error;
pub use fake::{FakeChat, FakeReply, FakeServer};
pub use g1_llm_macros::Schema;
pub use json::JsonValue;
pub use nanoserde::{self, DeJson, SerJson};
pub use schema::{Schema, enum_schema, object_schema};

#[cfg(doctest)]
#[doc = include_str!("../../../docs/llm/index.md")]
struct DocsLlmIndex;

/// ```compile_fail
/// #[derive(g1_llm::Schema)]
/// #[llm(crate = g1_llm)]
/// struct Tuple(u32);
/// ```
/// ```compile_fail
/// #[derive(g1_llm::Schema)]
/// #[llm(crate = g1_llm)]
/// enum WithData { A(u32) }
/// ```
/// ```compile_fail
/// #[derive(g1_llm::Schema)]
/// #[llm(crate = g1_llm)]
/// struct Generic<T> { value: T }
/// ```
/// ```compile_fail
/// struct NoSchema;
/// #[derive(g1_llm::Schema)]
/// #[llm(crate = g1_llm)]
/// struct Outer { inner: NoSchema }
/// ```
#[cfg(doctest)]
struct DocsLlmMacroErrors;
