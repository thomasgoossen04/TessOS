//! The OpenAI-compatible wire format: request bodies out, streamed chunks and whole replies in.

use std::time::{Duration, Instant};

use crate::{Error, Event, FinishReason, Format, JsonValue, Request, Response, ToolCall};

pub(crate) fn chat_body(request: &Request, model: &str) -> JsonValue {
    let mut body = JsonValue::object([
        ("model", model.into()),
        (
            "messages",
            JsonValue::Array(request.messages.iter().map(message).collect()),
        ),
    ]);
    if !request.tools.is_empty() {
        body.set(
            "tools",
            JsonValue::Array(request.tools.iter().map(tool).collect()),
        );
    }
    match &request.format {
        Format::Text => {}
        Format::Json => body.set(
            "response_format",
            JsonValue::object([("type", "json_object".into())]),
        ),
        Format::Schema { name, schema } => body.set(
            "response_format",
            JsonValue::object([
                ("type", "json_schema".into()),
                (
                    "json_schema",
                    JsonValue::object([
                        ("name", name.as_str().into()),
                        ("strict", true.into()),
                        ("schema", schema.clone()),
                    ]),
                ),
            ]),
        ),
    }
    if let Some(t) = request.temperature {
        body.set("temperature", f32_to_json(t));
    }
    if let Some(n) = request.max_tokens {
        body.set("max_tokens", u64::from(n).into());
    }
    if !request.stop.is_empty() {
        body.set(
            "stop",
            JsonValue::Array(request.stop.iter().map(|s| s.as_str().into()).collect()),
        );
    }
    body.set("stream", true.into());
    body.set(
        "stream_options",
        JsonValue::object([("include_usage", true.into())]),
    );
    for (key, value) in &request.extra {
        body.set(key, value.clone());
    }
    body
}

pub(crate) fn embeddings_body(model: &str, inputs: &[&str]) -> JsonValue {
    JsonValue::object([
        ("model", model.into()),
        (
            "input",
            JsonValue::Array(inputs.iter().map(|s| (*s).into()).collect()),
        ),
    ])
}

fn f32_to_json(value: f32) -> JsonValue {
    JsonValue::Number(value.to_string().parse().unwrap_or(f64::from(value)))
}

fn message(m: &crate::Message) -> JsonValue {
    let mut out = JsonValue::object([("role", m.role.as_str().into())]);
    if m.content.is_empty() && !m.tool_calls.is_empty() {
        out.set("content", JsonValue::Null);
    } else {
        out.set("content", m.content.as_str().into());
    }
    if !m.tool_calls.is_empty() {
        let calls = m.tool_calls.iter().map(|c| {
            JsonValue::object([
                ("id", c.id.as_str().into()),
                ("type", "function".into()),
                (
                    "function",
                    JsonValue::object([
                        ("name", c.name.as_str().into()),
                        ("arguments", c.arguments.as_str().into()),
                    ]),
                ),
            ])
        });
        out.set("tool_calls", JsonValue::Array(calls.collect()));
    }
    if !m.tool_call_id.is_empty() {
        out.set("tool_call_id", m.tool_call_id.as_str().into());
    }
    out
}

fn tool(t: &crate::Tool) -> JsonValue {
    let mut function = JsonValue::object([("name", t.name.as_str().into())]);
    if !t.description.is_empty() {
        function.set("description", t.description.as_str().into());
    }
    if !t.parameters.is_null() {
        function.set("parameters", t.parameters.clone());
    }
    JsonValue::object([("type", "function".into()), ("function", function)])
}

/// Collects a streamed answer chunk by chunk and reports each piece as an [`Event`].
pub(crate) struct Accumulator {
    started: Instant,
    response: Response,
}

impl Accumulator {
    pub(crate) fn new(started: Instant) -> Self {
        Self {
            started,
            response: Response::default(),
        }
    }

    /// Applies one streamed chunk (`chat.completion.chunk`).
    pub(crate) fn chunk(
        &mut self,
        chunk: &JsonValue,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        self.common(chunk)?;
        let Some(choice) = chunk.get("choices").and_then(|c| c.items().first()) else {
            return Ok(());
        };
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        if let Some(text) = reasoning(delta) {
            self.first_piece();
            self.response.reasoning.push_str(text);
            on_event(Event::Reasoning(text.to_string()));
        }
        if let Some(text) = delta.get("content").and_then(JsonValue::as_str)
            && !text.is_empty()
        {
            self.first_piece();
            self.response.text.push_str(text);
            on_event(Event::Text(text.to_string()));
        }
        for (position, call) in delta
            .get("tool_calls")
            .map(JsonValue::items)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            self.first_piece();
            let index = call
                .get("index")
                .and_then(JsonValue::as_u64)
                .map_or(position, |i| i as usize);
            let event = self.tool_call_delta(index, call)?;
            on_event(event);
        }
        Ok(())
    }

    /// Applies a whole reply (`chat.completion`), for servers that answer without streaming.
    pub(crate) fn whole(
        &mut self,
        reply: &JsonValue,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        self.common(reply)?;
        let message = reply
            .get("choices")
            .and_then(|c| c.items().first())
            .and_then(|c| c.get("message"))
            .ok_or_else(|| Error::protocol("reply has no `choices[0].message`"))?;
        if let Some(text) = reasoning(message) {
            self.first_piece();
            self.response.reasoning = text.to_string();
            on_event(Event::Reasoning(text.to_string()));
        }
        if let Some(text) = message.get("content").and_then(JsonValue::as_str)
            && !text.is_empty()
        {
            self.first_piece();
            self.response.text = text.to_string();
            on_event(Event::Text(text.to_string()));
        }
        let calls = message
            .get("tool_calls")
            .map(JsonValue::items)
            .unwrap_or_default();
        for (index, call) in calls.iter().enumerate() {
            self.first_piece();
            let event = self.tool_call_delta(index, call)?;
            on_event(event);
        }
        Ok(())
    }

    fn common(&mut self, value: &JsonValue) -> Result<(), Error> {
        if let Some(error) = value.get("error") {
            return Err(Error::Api {
                status: 200,
                message: error_message(error),
            });
        }
        if self.response.model.is_empty()
            && let Some(model) = value.get("model").and_then(JsonValue::as_str)
        {
            self.response.model = model.to_string();
        }
        if let Some(usage) = value.get("usage").filter(|u| !u.is_null()) {
            let count = |key| usage.get(key).and_then(JsonValue::as_u64).unwrap_or(0);
            self.response.usage.input_tokens = count("prompt_tokens");
            self.response.usage.output_tokens = count("completion_tokens");
        }
        if let Some(reason) = value
            .get("choices")
            .and_then(|c| c.items().first())
            .and_then(|c| c.get("finish_reason"))
            .and_then(JsonValue::as_str)
        {
            self.response.finish_reason = FinishReason::parse(reason);
        }
        Ok(())
    }

    fn tool_call_delta(&mut self, index: usize, call: &JsonValue) -> Result<Event, Error> {
        if index > self.response.tool_calls.len() + 64 {
            return Err(Error::protocol(format!(
                "tool call index {index} out of order"
            )));
        }
        if self.response.tool_calls.len() <= index {
            self.response
                .tool_calls
                .resize_with(index + 1, ToolCall::default);
        }
        let text = |v: Option<&JsonValue>| v.and_then(JsonValue::as_str).unwrap_or("").to_string();
        let function = call.get("function");
        let id = text(call.get("id"));
        let name = text(function.and_then(|f| f.get("name")));
        let arguments = match function.and_then(|f| f.get("arguments")) {
            Some(JsonValue::String(s)) => s.clone(),
            Some(other) if !other.is_null() => other.to_string(),
            _ => String::new(),
        };
        let slot = &mut self.response.tool_calls[index];
        if !id.is_empty() {
            slot.id.clone_from(&id);
        }
        if !name.is_empty() {
            slot.name.clone_from(&name);
        }
        slot.arguments.push_str(&arguments);
        Ok(Event::ToolCall {
            index,
            id,
            name,
            arguments,
        })
    }

    fn first_piece(&mut self) {
        if self.response.usage.time_to_first_token.is_none() {
            self.response.usage.time_to_first_token = Some(self.started.elapsed());
        }
    }

    pub(crate) fn finish(mut self) -> Response {
        self.response.usage.duration = self.started.elapsed();
        self.response.tool_calls.retain(|c| !c.name.is_empty());
        if !self.response.tool_calls.is_empty() && self.response.finish_reason == FinishReason::Stop
        {
            self.response.finish_reason = FinishReason::ToolCalls;
        }
        self.response
    }
}

/// The thinking in a delta or message: `reasoning_content` (llama.cpp, vLLM, DeepSeek) or
/// `reasoning` (Ollama, OpenRouter).
fn reasoning(value: &JsonValue) -> Option<&str> {
    ["reasoning_content", "reasoning"]
        .iter()
        .find_map(|key| value.get(key).and_then(JsonValue::as_str))
        .filter(|text| !text.is_empty())
}

/// Reads the message out of an error body: `{"error": {"message": ..}}`, `{"error": ".."}`,
/// `{"message": ..}`, or the text itself.
pub(crate) fn error_body_message(body: &str) -> String {
    match JsonValue::parse(body) {
        Ok(value) => match value.get("error") {
            Some(error) => error_message(error),
            None => value
                .get("message")
                .and_then(JsonValue::as_str)
                .map_or_else(|| body.trim().to_string(), str::to_string),
        },
        Err(_) => body.trim().to_string(),
    }
}

fn error_message(error: &JsonValue) -> String {
    match error {
        JsonValue::String(s) => s.clone(),
        other => other
            .get("message")
            .and_then(JsonValue::as_str)
            .map_or_else(|| other.to_string(), str::to_string),
    }
}

pub(crate) fn embeddings(
    reply: &JsonValue,
    duration: Duration,
) -> Result<crate::Embeddings, Error> {
    let data = reply
        .get("data")
        .ok_or_else(|| Error::protocol("reply has no `data`"))?
        .items();
    let mut vectors = vec![Vec::new(); data.len()];
    for (position, item) in data.iter().enumerate() {
        let index = item
            .get("index")
            .and_then(JsonValue::as_u64)
            .map_or(position, |i| i as usize);
        let slot = vectors
            .get_mut(index)
            .ok_or_else(|| Error::protocol(format!("embedding index {index} out of range")))?;
        let values = item
            .get("embedding")
            .ok_or_else(|| Error::protocol("embedding has no `embedding`"))?
            .items();
        *slot = values
            .iter()
            .map(|v| v.as_f64().map(|f| f as f32))
            .collect::<Option<Vec<f32>>>()
            .ok_or_else(|| Error::protocol("embedding holds a value that isn't a number"))?;
    }
    let usage = reply.get("usage");
    let count = |key| {
        usage
            .and_then(|u| u.get(key))
            .and_then(JsonValue::as_u64)
            .unwrap_or(0)
    };
    Ok(crate::Embeddings {
        vectors,
        usage: crate::Usage {
            input_tokens: count("prompt_tokens"),
            duration,
            ..Default::default()
        },
        model: reply
            .get("model")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string(),
    })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::{Accumulator, chat_body, error_body_message};
    use crate::{Event, FinishReason, JsonValue, Message, Request, ToolCall};

    fn parse(text: &str) -> JsonValue {
        JsonValue::parse(text).expect("json")
    }

    #[test]
    fn body_has_messages_settings_and_extras() {
        let request = Request {
            messages: vec![
                Message::system("be brief"),
                Message {
                    tool_calls: vec![ToolCall {
                        id: "c1".into(),
                        name: "f".into(),
                        arguments: "{}".into(),
                    }],
                    ..Message::assistant("")
                },
            ],
            temperature: Some(0.7),
            max_tokens: Some(5),
            extra: vec![("max_tokens".into(), 9u64.into())],
            ..Default::default()
        };
        let body = chat_body(&request, "m").to_string();
        assert!(body.starts_with(r#"{"model":"m","messages":[{"role":"system","content":"be brief"},{"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"f","arguments":"{}"}}]}]"#), "{body}");
        assert!(
            body.contains(r#""temperature":0.7,"max_tokens":9,"stream":true"#),
            "{body}"
        );
    }

    #[test]
    fn accumulates_streamed_text_tool_calls_and_usage() {
        let mut acc = Accumulator::new(Instant::now());
        let mut events = Vec::new();
        for chunk in [
            r#"{"model":"m1","choices":[{"delta":{"role":"assistant","content":""}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_content":"hm"}}]}"#,
            r#"{"choices":[{"delta":{"reasoning":"m"}}]}"#,
            r#"{"choices":[{"delta":{"content":"Hi"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"f","arguments":"{\"a\""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":":1}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":7,"completion_tokens":3}}"#,
        ] {
            acc.chunk(&parse(chunk), &mut |e| events.push(e))
                .expect("chunk");
        }
        let response = acc.finish();
        assert_eq!(response.text, "Hi");
        assert_eq!(response.reasoning, "hmm");
        assert_eq!(response.model, "m1");
        assert_eq!(response.tool_calls[0].arguments, r#"{"a":1}"#);
        assert_eq!(response.finish_reason, FinishReason::ToolCalls);
        assert_eq!(
            (response.usage.input_tokens, response.usage.output_tokens),
            (7, 3)
        );
        assert!(response.usage.time_to_first_token.is_some());
        assert_eq!(events[0], Event::Reasoning("hm".into()));
        assert_eq!(events[2], Event::Text("Hi".into()));
        assert_eq!(events.len(), 5);
    }

    #[test]
    fn whole_reply_is_accepted() {
        let mut acc = Accumulator::new(Instant::now());
        acc.whole(
            &parse(r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"length"}]}"#),
            &mut |_| {},
        )
        .expect("whole");
        let response = acc.finish();
        assert_eq!(response.text, "ok");
        assert_eq!(response.finish_reason, FinishReason::Length);
    }

    #[test]
    fn error_messages_in_every_shape() {
        assert_eq!(error_body_message(r#"{"error":{"message":"bad"}}"#), "bad");
        assert_eq!(error_body_message(r#"{"error":"worse"}"#), "worse");
        assert_eq!(error_body_message(r#"{"message":"m"}"#), "m");
        assert_eq!(error_body_message(" plain "), "plain");
    }
}
