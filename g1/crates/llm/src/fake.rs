//! A scripted model server on localhost, for testing code that uses [`Client`](crate::Client)
//! without a model. It answers each request with the next reply of its script, streams answers
//! piece by piece when asked to, and records the requests it received.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use g1_core::Mutex;

use crate::{JsonValue, Options, ToolCall};

const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// One scripted answer of a [`FakeServer`].
#[derive(Debug, Clone, PartialEq)]
pub enum FakeReply {
    Chat(FakeChat),
    /// An error status with an OpenAI-style error body.
    Error {
        status: u16,
        message: String,
    },
    /// The vectors for an embeddings request.
    Embeddings(Vec<Vec<f32>>),
    /// Never answers: the connection stays open until the client gives up.
    Stall,
}

/// A scripted chat answer. Streamed, the reasoning and then the text go out one word at a time
/// with `delay` before each word, then each tool call with its arguments in two pieces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FakeChat {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub delay: Duration,
}

impl FakeReply {
    pub fn text(text: impl Into<String>) -> Self {
        FakeReply::Chat(FakeChat {
            text: text.into(),
            ..Default::default()
        })
    }

    /// A call of tool `name` with `arguments` (JSON text); its id is `call_<n>`, counting from 1
    /// within the reply.
    pub fn tool_call(name: impl Into<String>, arguments: impl Into<String>) -> Self {
        FakeReply::Chat(FakeChat {
            tool_calls: vec![ToolCall {
                id: "call_1".into(),
                name: name.into(),
                arguments: arguments.into(),
            }],
            ..Default::default()
        })
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        FakeReply::Error {
            status,
            message: message.into(),
        }
    }
}

/// A scripted OpenAI-compatible server on `127.0.0.1`. Usage counts words as tokens: the words
/// of all request messages in, the words of the answer and one per tool call out. It stops when
/// dropped.
pub struct FakeServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    script: Mutex<VecDeque<FakeReply>>,
    requests: Mutex<Vec<JsonValue>>,
    stop: AtomicBool,
}

impl FakeServer {
    /// Starts a server on a free port that answers with `script`, in order.
    pub fn start(script: Vec<FakeReply>) -> io::Result<FakeServer> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            script: Mutex::new(script.into()),
            ..Default::default()
        });
        let accept_shared = shared.clone();
        let accept = thread::Builder::new()
            .name("g1-llm-fake".into())
            .spawn(move || accept_loop(&listener, &accept_shared))?;
        Ok(FakeServer {
            addr,
            shared,
            accept: Some(accept),
        })
    }

    /// Adds `reply` to the end of the script.
    pub fn push(&self, reply: FakeReply) {
        self.shared.script.lock().push_back(reply);
    }

    /// The base URL, ending in `/v1`.
    pub fn url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    /// Client options for this server, with the models `fake` and `fake-embed`.
    pub fn options(&self) -> Options {
        Options {
            base_url: self.url(),
            model: "fake".into(),
            embedding_model: "fake-embed".into(),
            ..Default::default()
        }
    }

    /// The bodies of the requests received so far, in order.
    pub fn requests(&self) -> Vec<JsonValue> {
        self.shared.requests.lock().clone()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

fn accept_loop(listener: &TcpListener, shared: &Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let shared = shared.clone();
        let _ = thread::Builder::new()
            .name("g1-llm-fake-conn".into())
            .spawn(move || {
                let _ = handle(stream, &shared);
            });
    }
}

fn handle(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    let (path, body) = read_request(&stream)?;
    let request = JsonValue::parse(&body).unwrap_or(JsonValue::Null);
    shared.requests.lock().push(request.clone());
    let kind = if path.ends_with("/chat/completions") {
        Kind::Chat
    } else if path.ends_with("/embeddings") {
        Kind::Embeddings
    } else {
        return write_json(&mut stream, 404, &error_body("no such endpoint"));
    };
    let Some(reply) = shared.script.lock().pop_front() else {
        return write_json(
            &mut stream,
            500,
            &error_body("the fake server's script is empty"),
        );
    };
    match (reply, kind) {
        (FakeReply::Error { status, message }, _) => {
            write_json(&mut stream, status, &error_body(&message))
        }
        (FakeReply::Stall, _) => stall(&mut stream, shared),
        (FakeReply::Embeddings(vectors), Kind::Embeddings) => {
            write_json(&mut stream, 200, &embeddings_body(&vectors, &request))
        }
        (FakeReply::Chat(reply), Kind::Chat) => {
            let chat = Chat {
                reasoning: split_words(&reply.reasoning),
                pieces: split_words(&reply.text),
                tool_calls: reply.tool_calls,
                input_tokens: count_input_words(&request),
            };
            if request.get("stream").and_then(JsonValue::as_bool) == Some(true) {
                stream_chat(&mut stream, &chat, reply.delay, shared)
            } else {
                write_json(&mut stream, 200, &whole_chat(&chat))
            }
        }
        (reply, _) => write_json(
            &mut stream,
            500,
            &error_body(&format!(
                "the next scripted reply doesn't fit {path}: {reply:?}"
            )),
        ),
    }
}

enum Kind {
    Chat,
    Embeddings,
}

struct Chat {
    reasoning: Vec<String>,
    pieces: Vec<String>,
    tool_calls: Vec<ToolCall>,
    input_tokens: u64,
}

impl Chat {
    fn output_tokens(&self) -> u64 {
        (self.reasoning.len() + self.pieces.len() + self.tool_calls.len()) as u64
    }

    fn finish_reason(&self) -> &'static str {
        if self.tool_calls.is_empty() {
            "stop"
        } else {
            "tool_calls"
        }
    }

    fn usage(&self) -> JsonValue {
        JsonValue::object([
            ("prompt_tokens", self.input_tokens.into()),
            ("completion_tokens", self.output_tokens().into()),
            (
                "total_tokens",
                (self.input_tokens + self.output_tokens()).into(),
            ),
        ])
    }
}

fn read_request(stream: &TcpStream) -> io::Result<(String, String)> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split(' ').nth(1).unwrap_or("").to_string();
    let mut length = 0usize;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    if length > MAX_REQUEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request too large",
        ));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok((path, String::from_utf8_lossy(&body).into_owned()))
}

fn write_json(stream: &mut TcpStream, status: u16, body: &JsonValue) -> io::Result<()> {
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        if status == 200 { "OK" } else { "Error" },
        body.len()
    )?;
    stream.flush()
}

fn stall(stream: &mut TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(50)))?;
    let mut buf = [0u8; 64];
    while !shared.stop.load(Ordering::Acquire) {
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn stream_chat(
    stream: &mut TcpStream,
    chat: &Chat,
    delay: Duration,
    shared: &Shared,
) -> io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n",
    )?;
    send_chunk(
        stream,
        &delta(JsonValue::object([("role", "assistant".into())])),
    )?;
    let reasoning = chat.reasoning.iter().map(|p| ("reasoning_content", p));
    let text = chat.pieces.iter().map(|p| ("content", p));
    for (key, piece) in reasoning.chain(text) {
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        if shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        send_chunk(
            stream,
            &delta(JsonValue::object([(key, piece.as_str().into())])),
        )?;
    }
    for (index, call) in chat.tool_calls.iter().enumerate() {
        let split = floor_char_boundary(&call.arguments, call.arguments.len() / 2);
        let (first, second) = call.arguments.split_at(split);
        let head = tool_call_delta(index, Some(call), first);
        send_chunk(stream, &delta(JsonValue::object([("tool_calls", head)])))?;
        let tail = tool_call_delta(index, None, second);
        send_chunk(stream, &delta(JsonValue::object([("tool_calls", tail)])))?;
    }
    send_chunk(
        stream,
        &chunk(Some(JsonValue::object([])), Some(chat.finish_reason())),
    )?;
    let mut usage = chunk(None, None);
    usage.set("choices", JsonValue::Array(Vec::new()));
    usage.set("usage", chat.usage());
    send_chunk(stream, &usage)?;
    send_event(stream, "[DONE]")?;
    stream.write_all(b"0\r\n\r\n")?;
    stream.flush()
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn tool_call_delta(index: usize, call: Option<&ToolCall>, arguments: &str) -> JsonValue {
    let mut function = JsonValue::object([("arguments", arguments.into())]);
    let mut entry = JsonValue::object([("index", (index as u64).into())]);
    if let Some(call) = call {
        entry.set("id", call.id.as_str().into());
        entry.set("type", "function".into());
        function.set("name", call.name.as_str().into());
    }
    entry.set("function", function);
    JsonValue::Array(vec![entry])
}

fn delta(delta: JsonValue) -> JsonValue {
    chunk(Some(delta), None)
}

fn chunk(delta: Option<JsonValue>, finish_reason: Option<&str>) -> JsonValue {
    let mut choice = JsonValue::object([("index", 0u64.into())]);
    if let Some(delta) = delta {
        choice.set("delta", delta);
    }
    choice.set(
        "finish_reason",
        finish_reason.map_or(JsonValue::Null, JsonValue::from),
    );
    JsonValue::object([
        ("id", "fake".into()),
        ("object", "chat.completion.chunk".into()),
        ("model", "fake".into()),
        ("choices", JsonValue::Array(vec![choice])),
    ])
}

fn send_chunk(stream: &mut TcpStream, value: &JsonValue) -> io::Result<()> {
    send_event(stream, &value.to_string())
}

fn send_event(stream: &mut TcpStream, data: &str) -> io::Result<()> {
    let event = format!("data: {data}\n\n");
    write!(stream, "{:x}\r\n{event}\r\n", event.len())?;
    stream.flush()
}

fn whole_chat(chat: &Chat) -> JsonValue {
    let mut message = JsonValue::object([
        ("role", "assistant".into()),
        ("content", chat.pieces.concat().into()),
    ]);
    if !chat.reasoning.is_empty() {
        message.set("reasoning_content", chat.reasoning.concat().into());
    }
    if !chat.tool_calls.is_empty() {
        let calls = chat.tool_calls.iter().map(|c| {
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
        message.set("tool_calls", JsonValue::Array(calls.collect()));
    }
    JsonValue::object([
        ("id", "fake".into()),
        ("object", "chat.completion".into()),
        ("model", "fake".into()),
        (
            "choices",
            JsonValue::Array(vec![JsonValue::object([
                ("index", 0u64.into()),
                ("message", message),
                ("finish_reason", chat.finish_reason().into()),
            ])]),
        ),
        ("usage", chat.usage()),
    ])
}

fn embeddings_body(vectors: &[Vec<f32>], request: &JsonValue) -> JsonValue {
    let data = vectors.iter().enumerate().map(|(i, v)| {
        JsonValue::object([
            ("object", "embedding".into()),
            ("index", (i as u64).into()),
            (
                "embedding",
                JsonValue::Array(v.iter().map(|f| JsonValue::Number(f64::from(*f))).collect()),
            ),
        ])
    });
    let words = request
        .get("input")
        .map(JsonValue::items)
        .unwrap_or_default()
        .iter()
        .filter_map(JsonValue::as_str)
        .map(|s| s.split_whitespace().count() as u64)
        .sum::<u64>();
    JsonValue::object([
        ("object", "list".into()),
        ("data", JsonValue::Array(data.collect())),
        ("model", "fake-embed".into()),
        (
            "usage",
            JsonValue::object([
                ("prompt_tokens", words.into()),
                ("total_tokens", words.into()),
            ]),
        ),
    ])
}

fn error_body(message: &str) -> JsonValue {
    JsonValue::object([(
        "error",
        JsonValue::object([("message", message.into()), ("type", "fake_error".into())]),
    )])
}

fn split_words(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if !c.is_whitespace() && current.ends_with(char::is_whitespace) {
            pieces.push(std::mem::take(&mut current));
        }
        current.push(c);
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    pieces
}

fn count_input_words(request: &JsonValue) -> u64 {
    let mut out = String::new();
    for message in request
        .get("messages")
        .map(JsonValue::items)
        .unwrap_or_default()
    {
        if let Some(content) = message.get("content").and_then(JsonValue::as_str) {
            let _ = write!(out, "{content} ");
        }
    }
    out.split_whitespace().count() as u64
}

#[cfg(test)]
mod tests {
    use super::split_words;

    #[test]
    fn splits_text_into_words_with_their_spaces() {
        assert_eq!(split_words("Hi  there you"), ["Hi  ", "there ", "you"]);
        assert!(split_words("").is_empty());
    }
}
