//! The data of a chat: messages, tools, requests, responses, streamed events and cancellation.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use g1_core::Mutex;
use g1_http::AbortHandle;
use nanoserde::DeJson;

use crate::{Error, JsonValue, Schema};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Role {
    System,
    #[default]
    User,
    Assistant,
    /// The result of a tool call, sent back to the model.
    Tool,
}

impl Role {
    /// The role's name on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

/// One message of a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// The tools an assistant message called.
    pub tool_calls: Vec<ToolCall>,
    /// On a [`Role::Tool`] message: the [`ToolCall::id`] it answers.
    pub tool_call_id: String,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Self {
        Self::with_role(Role::System, content.into())
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::with_role(Role::User, content.into())
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::with_role(Role::Assistant, content.into())
    }

    /// The answer to the tool call `call`.
    pub fn tool_result(call: &ToolCall, content: impl Into<String>) -> Self {
        Self {
            tool_call_id: call.id.clone(),
            ..Self::with_role(Role::Tool, content.into())
        }
    }

    fn with_role(role: Role, content: String) -> Self {
        Self {
            role,
            content,
            ..Default::default()
        }
    }
}

/// A function the model may call. `parameters` is the JSON schema of its arguments.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub parameters: JsonValue,
}

impl Tool {
    /// A tool whose arguments are a `T`, which the call's [`ToolCall::args`] decodes.
    pub fn new<T: Schema>(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters: T::schema(),
        }
    }
}

/// A call of a [`Tool`] that the model asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The arguments as the JSON text the model wrote.
    pub arguments: String,
}

impl ToolCall {
    /// Decodes the arguments into the type the tool was declared with.
    pub fn args<T: DeJson>(&self) -> Result<T, Error> {
        decode_json(&self.arguments)
    }
}

/// What the model's answer must look like.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Format {
    #[default]
    Text,
    /// Any JSON object.
    Json,
    /// JSON matching `schema`, enforced by the server; `name` identifies the schema to it.
    Schema { name: String, schema: JsonValue },
}

impl Format {
    /// JSON matching the schema of `T`, which [`Response::json`] decodes.
    pub fn schema<T: Schema>() -> Self {
        Format::Schema {
            name: "response".into(),
            schema: T::schema(),
        }
    }
}

/// A chat request. Fields left at their default are left out of the request, and the server's
/// defaults apply.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// The model; empty means `Options::model`.
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<Tool>,
    pub format: Format,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub stop: Vec<String>,
    /// Further top-level members of the request body, for settings only some servers know
    /// (`("top_k", 40.0.into())`). They override members of the same name.
    pub extra: Vec<(String, JsonValue)>,
    /// Cancels this request from any thread; clones share it.
    pub cancel: Cancel,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FinishReason {
    /// The model finished its answer or reached a stop sequence.
    #[default]
    Stop,
    /// The answer reached `max_tokens` or the context length.
    Length,
    /// The model is waiting for the results of its tool calls.
    ToolCalls,
    ContentFilter,
    /// A reason this crate doesn't know, as the server named it.
    Other(String),
}

impl FinishReason {
    pub(crate) fn parse(text: &str) -> Self {
        match text {
            "stop" => FinishReason::Stop,
            "length" => FinishReason::Length,
            "tool_calls" | "function_call" => FinishReason::ToolCalls,
            "content_filter" => FinishReason::ContentFilter,
            other => FinishReason::Other(other.to_string()),
        }
    }
}

/// What a request cost and how fast it was.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    /// Prompt tokens, as the server counted them.
    pub input_tokens: u64,
    /// Generated tokens, as the server counted them.
    pub output_tokens: u64,
    /// From sending the request to the first piece of the answer (text, reasoning or tool call).
    pub time_to_first_token: Option<Duration>,
    /// From sending the request to the end of the answer.
    pub duration: Duration,
}

impl Usage {
    /// Generated tokens per second after the first token; `None` without enough to measure.
    pub fn output_tokens_per_second(&self) -> Option<f64> {
        let first = self.time_to_first_token?;
        let generating = self.duration.checked_sub(first)?.as_secs_f64();
        (generating > 0.0 && self.output_tokens > 1)
            .then(|| (self.output_tokens - 1) as f64 / generating)
    }
}

/// The model's answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Response {
    pub text: String,
    /// The model's thinking before its answer, from servers that report it separately.
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: FinishReason,
    pub usage: Usage,
    /// The model that answered, as the server names it.
    pub model: String,
}

impl Response {
    /// The answer as an assistant message, to append to the conversation.
    pub fn message(&self) -> Message {
        Message {
            role: Role::Assistant,
            content: self.text.clone(),
            tool_calls: self.tool_calls.clone(),
            tool_call_id: String::new(),
        }
    }

    /// Decodes the text as JSON, for a request with [`Format::schema`]. A Markdown code fence
    /// around the JSON is ignored.
    pub fn json<T: DeJson>(&self) -> Result<T, Error> {
        decode_json(strip_code_fence(&self.text))
    }
}

/// A piece of the answer, delivered while it streams.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Text(String),
    /// A piece of the model's thinking, from servers that report it separately.
    Reasoning(String),
    /// Part of tool call `index`: `id` and `name` arrive once, `arguments` in pieces.
    ToolCall {
        index: usize,
        id: String,
        name: String,
        arguments: String,
    },
}

/// The embedding vectors for a list of inputs, in the same order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Embeddings {
    pub vectors: Vec<Vec<f32>>,
    pub usage: Usage,
    pub model: String,
}

/// Cancels the requests it is attached to, from any thread. A request that is under way stops at
/// once and returns [`Error::Cancelled`], and so does every later request with this token.
#[derive(Clone, Default)]
pub struct Cancel {
    inner: Arc<CancelInner>,
}

#[derive(Default)]
struct CancelInner {
    cancelled: AtomicBool,
    next_id: AtomicU64,
    live: Mutex<Vec<(u64, AbortHandle)>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Release);
        let live = std::mem::take(&mut *self.inner.live.lock());
        for (_, abort) in live {
            abort.abort();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }

    /// Aborts `abort` when this token is cancelled, until the returned guard is dropped.
    pub(crate) fn watch(&self, abort: &AbortHandle) -> CancelGuard {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        self.inner.live.lock().push((id, abort.clone()));
        if self.is_cancelled() {
            abort.abort();
        }
        CancelGuard {
            cancel: self.clone(),
            id,
        }
    }
}

impl fmt::Debug for Cancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

pub(crate) struct CancelGuard {
    cancel: Cancel,
    id: u64,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.cancel
            .inner
            .live
            .lock()
            .retain(|(id, _)| *id != self.id);
    }
}

fn decode_json<T: DeJson>(text: &str) -> Result<T, Error> {
    T::deserialize_json(text).map_err(|e| Error::Json {
        detail: e.to_string(),
    })
}

fn strip_code_fence(text: &str) -> &str {
    let text = text.trim();
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let Some((_, body)) = rest.split_once('\n') else {
        return text;
    };
    body.trim_end().strip_suffix("```").map_or(text, str::trim)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Usage, strip_code_fence};

    #[test]
    fn strips_code_fences() {
        assert_eq!(strip_code_fence("```json\n{\"a\":1}\n```\n"), "{\"a\":1}");
        assert_eq!(strip_code_fence("  {\"a\":1} "), "{\"a\":1}");
        assert_eq!(strip_code_fence("```{\"a\":1}```"), "```{\"a\":1}```");
    }

    #[test]
    fn tokens_per_second_counts_after_the_first() {
        let usage = Usage {
            output_tokens: 11,
            time_to_first_token: Some(Duration::from_secs(1)),
            duration: Duration::from_secs(3),
            ..Default::default()
        };
        assert_eq!(usage.output_tokens_per_second(), Some(5.0));
        assert_eq!(Usage::default().output_tokens_per_second(), None);
    }
}
