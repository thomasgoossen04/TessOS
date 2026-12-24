//! The client: sends chat and embedding requests over `g1-http` and reads the answers as they
//! stream in, with cancellation and an overall timeout.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use g1_http::{AbortHandle, ClientOptions, Method, ResponseReader, SseReader};

use crate::wire::{self, Accumulator};
use crate::{Cancel, Embeddings, Error, Event, JsonValue, Request, Response};

const MAX_ERROR_BODY_BYTES: usize = 1024 * 1024;

/// Where the server is and how to talk to it.
#[derive(Debug, Clone)]
pub struct Options {
    /// The API's base URL, up to and including the version (`http://127.0.0.1:11434/v1`).
    pub base_url: String,
    /// Sent as a bearer token when not empty.
    pub api_key: String,
    /// The chat model for requests that don't name one.
    pub model: String,
    /// The model [`Client::embed`] uses.
    pub embedding_model: String,
    /// The longest a whole request may take, from sending it to the end of the answer.
    pub timeout: Option<Duration>,
    /// Connection settings. `http.read_timeout` is the longest wait for the next piece of a
    /// streamed answer, including the wait for the first one while the server reads the prompt.
    pub http: ClientOptions,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:8080/v1".into(),
            api_key: String::new(),
            model: String::new(),
            embedding_model: String::new(),
            timeout: None,
            http: ClientOptions {
                read_timeout: Some(Duration::from_secs(300)),
                max_body_bytes: 256 * 1024 * 1024,
                ..ClientOptions::default()
            },
        }
    }
}

/// A client for one OpenAI-compatible model server: llama.cpp's `llama-server`, Ollama, vLLM,
/// LM Studio, or a hosted API.
#[derive(Clone)]
pub struct Client {
    options: Options,
    http: g1_http::Client,
}

impl Client {
    pub fn new(options: Options) -> Self {
        let http = g1_http::Client::new(options.http.clone());
        Self { options, http }
    }

    /// A client that sends its requests through `http`, for example one with a TLS
    /// [`Connector`](g1_http::Connector). `options.http` is then unused.
    pub fn with_http(options: Options, http: g1_http::Client) -> Self {
        Self { options, http }
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Sends `request` and returns the whole answer.
    pub fn chat(&self, request: &Request) -> Result<Response, Error> {
        self.chat_inner(request, &mut |_| {})
    }

    /// Sends `request` and calls `on_event` with each piece of the answer as it arrives, then
    /// returns the whole answer.
    pub fn chat_stream(
        &self,
        request: &Request,
        mut on_event: impl FnMut(Event),
    ) -> Result<Response, Error> {
        self.chat_inner(request, &mut on_event)
    }

    /// The embedding vectors of `inputs`, computed by `Options::embedding_model`.
    pub fn embed(&self, inputs: &[&str]) -> Result<Embeddings, Error> {
        if self.options.embedding_model.is_empty() {
            return Err(Error::NoModel);
        }
        let body = wire::embeddings_body(&self.options.embedding_model, inputs);
        let started = Instant::now();
        let call = Call::start(self, &Cancel::default());
        let mut reader = call.post(self, "embeddings", &body)?;
        let bytes = reader
            .read_body(self.options.http.max_body_bytes)
            .map_err(|e| call.error(Error::Http { source: e }))?;
        let text = String::from_utf8(bytes).map_err(|_| Error::protocol("reply isn't utf-8"))?;
        wire::embeddings(&JsonValue::parse(&text)?, started.elapsed())
    }

    fn chat_inner(
        &self,
        request: &Request,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<Response, Error> {
        let model = if request.model.is_empty() {
            &self.options.model
        } else {
            &request.model
        };
        if model.is_empty() {
            return Err(Error::NoModel);
        }
        let body = wire::chat_body(request, model);
        let started = Instant::now();
        let call = Call::start(self, &request.cancel);
        let reader = call.post(self, "chat/completions", &body)?;
        let mut acc = Accumulator::new(started);
        let streamed = reader
            .headers
            .get("content-type")
            .is_some_and(|t| t.contains("text/event-stream"));
        if streamed {
            read_stream(reader, &call.abort, &mut acc, on_event).map_err(|e| call.error(e))?;
        } else {
            let text =
                read_text(reader, self.options.http.max_body_bytes).map_err(|e| call.error(e))?;
            acc.whole(&JsonValue::parse(&text)?, on_event)?;
        }
        Ok(acc.finish())
    }
}

fn read_stream(
    reader: ResponseReader,
    abort: &AbortHandle,
    acc: &mut Accumulator,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), Error> {
    for event in SseReader::new(reader) {
        let event = event?;
        if abort.is_aborted() {
            return Err(Error::Cancelled);
        }
        let data = event.data.trim();
        if data == "[DONE]" {
            return Ok(());
        }
        if data.is_empty() {
            continue;
        }
        acc.chunk(&JsonValue::parse(data)?, on_event)?;
    }
    Ok(())
}

fn read_text(mut reader: ResponseReader, max_bytes: usize) -> Result<String, Error> {
    let bytes = reader.read_body(max_bytes)?;
    String::from_utf8(bytes).map_err(|_| Error::protocol("reply isn't utf-8"))
}

/// One request in flight: its abort handle, the cancel token watching it and the timeout.
struct Call {
    abort: AbortHandle,
    cancel: Cancel,
    timed_out: Arc<AtomicBool>,
    _watchdog: Option<mpsc::Sender<()>>,
    _guard: crate::chat::CancelGuard,
}

impl Call {
    fn start(client: &Client, cancel: &Cancel) -> Call {
        let abort = AbortHandle::default();
        let timed_out = Arc::new(AtomicBool::new(false));
        let watchdog = client.options.timeout.map(|timeout| {
            let (tx, rx) = mpsc::channel::<()>();
            let (thread_abort, thread_timed_out) = (abort.clone(), timed_out.clone());
            let spawned = thread::Builder::new()
                .name("g1-llm-timeout".into())
                .spawn(move || {
                    if rx.recv_timeout(timeout) == Err(RecvTimeoutError::Timeout) {
                        thread_timed_out.store(true, Ordering::Release);
                        thread_abort.abort();
                    }
                });
            if spawned.is_err() {
                timed_out.store(true, Ordering::Release);
                abort.abort();
            }
            tx
        });
        Call {
            _guard: cancel.watch(&abort),
            abort,
            cancel: cancel.clone(),
            timed_out,
            _watchdog: watchdog,
        }
    }

    fn post(&self, client: &Client, path: &str, body: &JsonValue) -> Result<ResponseReader, Error> {
        let url = format!("{}/{path}", client.options.base_url.trim_end_matches('/'));
        let mut request = g1_http::Request::new(Method::Post, "/")
            .header("content-type", "application/json")
            .header("accept", "text/event-stream, application/json")
            .with_body(body.to_string());
        if !client.options.api_key.is_empty() {
            request = request.header(
                "authorization",
                format!("Bearer {}", client.options.api_key),
            );
        }
        let mut reader = client
            .http
            .open(&url, request, &self.abort)
            .map_err(|e| self.error(Error::Http { source: e }))?;
        if !reader.status.is_success() {
            let body = reader.read_body(MAX_ERROR_BODY_BYTES).unwrap_or_default();
            return Err(Error::Api {
                status: reader.status.code(),
                message: wire::error_body_message(&String::from_utf8_lossy(&body)),
            });
        }
        Ok(reader)
    }

    /// Names the real cause of an error: a timeout or cancellation shows up as a broken
    /// connection, and a stalled stream as a read timeout.
    fn error(&self, error: Error) -> Error {
        if self.timed_out.load(Ordering::Acquire) {
            return Error::TimedOut;
        }
        if self.cancel.is_cancelled() {
            return Error::Cancelled;
        }
        match &error {
            Error::Http {
                source: g1_http::Error::Io { source },
            } if matches!(
                source.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
            {
                Error::TimedOut
            }
            _ => error,
        }
    }
}
