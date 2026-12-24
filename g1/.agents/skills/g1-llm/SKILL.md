---
name: g1-llm
description: Working with g1-llm (and g1-llm-macros) - blocking client for OpenAI-compatible model servers (llama-server, Ollama, vLLM, LM Studio, hosted APIs) with SSE streaming, reasoning, Cancel tokens and timeouts, tool calls and structured output from #[derive(Schema)] JSON schemas, embeddings, Usage (tokens, time to first token), JsonValue, and the scripted FakeServer for tests. Use when using g1::llm or changing anything in crates/llm or crates/llm-macros.
---

# g1-llm

A client for model servers that speak the OpenAI chat completions API, on top of `g1-http`. Users
reach it as `g1::llm` (feature `llm`) or as `g1-llm`. User docs: `docs/llm/index.md`.

## What's in it

| Item | For | File | Docs |
|---|---|---|---|
| `Client`, `Options` | `chat`, `chat_stream`, `embed`; `with_http` for a custom (TLS) `g1_http::Client` | `llm/src/client.rs` | `index.md` |
| `Request`, `Message`, `Role`, `Format` | the request as plain data; `extra` for server-specific members | `llm/src/chat.rs` | `index.md` |
| `Response`, `FinishReason`, `Usage`, `Event`, `Embeddings` | the answer, streamed pieces, token counts and timings | `llm/src/chat.rs` | `index.md` |
| `Tool`, `ToolCall` | tools declared from a `Schema` type; `ToolCall::args` decodes with `DeJson` | `llm/src/chat.rs` | `index.md` (Tools) |
| `Cancel` | token in `Request::cancel`; aborts live requests from any thread | `llm/src/chat.rs` | `index.md` (Cancellation) |
| `Schema`, `#[derive(Schema)]`, `object_schema`, `enum_schema` | JSON schemas from Rust types (strict subset) | `llm/src/schema.rs`, `llm-macros/src/lib.rs` | `index.md` (Tools) |
| `JsonValue` | dynamic JSON: parse, build, `get`/`set`, compact `Display` | `llm/src/json.rs` | — |
| `FakeServer`, `FakeReply`, `FakeChat` | scripted localhost server for tests | `llm/src/fake.rs` | `index.md` (Testing) |
| `Error` | Http, Api, Json, Protocol, NoModel, Cancelled, TimedOut | `llm/src/error.rs` | `index.md` (Errors) |
| `nanoserde`, `DeJson`, `SerJson` | re-exported for typed decoding | `llm/src/lib.rs` | — |

## When to use what

- One answer: `client.chat(&request)`. Live output: `client.chat_stream(&request, |event| ..)`;
  both return the same `Response`.
- Typed answer: `Format::schema::<T>()` + `response.json::<T>()`. Tools: `Tool::new::<Args>` +
  `call.args::<Args>()` + `Message::tool_result(call, ..)`, looping until no tool calls remain.
- Stop a request: `request.cancel.clone()` and `cancel()` it (from another thread or from the
  event closure). Bound it: `Options::timeout` (whole request), `Options::http.read_timeout` (gap
  between pieces, five minutes by default).
- Server-specific settings (`chat_template_kwargs`, `top_k`, ...): `Request::extra`.
- Tests of code that calls a model: `FakeServer::start(script)` + `Client::new(server.options())`;
  check what was sent with `server.requests()`.

## How it's built

- **Always streaming on the wire (`client.rs`, `wire.rs`).** `chat` and `chat_stream` share
  `chat_inner`, which always sends `"stream": true` with `stream_options.include_usage`. That is
  what makes `time_to_first_token` and cancellation work for `chat` too. A reply that isn't
  `text/event-stream` is parsed whole by `Accumulator::whole`, so servers that ignore `stream`
  work.
- **`Accumulator` (`wire.rs`).** Folds chunks into a `Response` and emits `Event`s. Tool call
  deltas are keyed by `index` (falling back to position), `id`/`name` set once, `arguments`
  appended; indices more than 64 past the end are rejected so a bad server can't force a huge
  allocation. `finish` drops nameless calls and turns `Stop` into `ToolCalls` when calls exist.
  An `error` member anywhere in a chunk becomes `Error::Api` (status 200). Reasoning is read from
  `reasoning_content` or `reasoning`.
- **Cancellation and timeouts (`Call` in `client.rs`).** Each request gets a fresh
  `g1_http::AbortHandle`, passed to `g1_http::Client::open` so it works before the headers too.
  `Cancel::watch` registers it in the token's list (removed by `CancelGuard` on drop) and aborts at
  once if the token is already cancelled. `Options::timeout` starts a `g1-llm-timeout` thread that
  waits on a channel with `recv_timeout`; dropping the `Call` drops the sender, which ends the
  thread. `Call::error` turns the broken-connection errors an abort causes into `TimedOut` or
  `Cancelled` (timeout first), and an I/O `TimedOut`/`WouldBlock` (read timeout) into `TimedOut`.
  `read_stream` checks the abort flag after every event because `SseReader` buffers: without it,
  buffered events would still reach the closure after a cancel.
- **Schemas (`schema.rs`, `llm-macros`).** Strict-mode shape: every property required,
  `additionalProperties: false`, `Option<T>` as `anyOf [T, null]`. The derive emits
  `object_schema(doc, vec![(name, doc, <Ty as Schema>::schema()), ..])` or `enum_schema(doc, &[..])`.
  Field types are spliced in as the user's own tokens (`TokenStream` built from glue strings plus
  the original type tokens), so a missing `Schema` impl is reported at the field. Doc comments
  are passed as their literal tokens to `concat!` and normalised to one paragraph at runtime
  (`clean_doc`). `#[nserde(rename = "..")]` and `#[nserde(skip)]` are honoured on fields and
  variants; the derive attribute is `#[llm(crate = path)]`, default `::g1::llm`. Generics, tuple
  structs and enums with data are rejected with `compile_error!`.
- **`JsonValue` (`json.rs`).** Hand-written parser (depth limit 128, surrogate pairs) and compact
  writer; numbers are `f64`, whole numbers below 1e15 print without a fraction. Used for request
  bodies, schemas and stream chunks; typed data goes through `nanoserde`.
- **Fake server (`fake.rs`).** Raw `TcpListener`, one thread per connection, HTTP/1.1 with
  `connection: close`; streamed replies are chunked SSE (role chunk, reasoning words, text words,
  tool calls in two halves, finish chunk, usage chunk, `[DONE]`). `Stall` reads until the client
  closes or the server stops. `Drop` sets `stop`, connects to itself to wake `accept`, and joins.

## Changing it

- `nanoserde`'s derives ignore `#[nserde(crate = ..)]` on enums and name `nanoserde` directly;
  code deriving `DeJson` on an enum through the umbrella needs `use g1::llm::nanoserde;`. Its
  derives also can't handle raw identifiers (`r#type`): use `#[nserde(rename = "type")]`.
- Integration tests (`crates/llm/tests/llm.rs`) run every feature against `FakeServer`, including
  cancel/timeout on `Stall`. `docs/llm/index.md` is a doctest (`lib.rs`), as are the derive's
  `compile_fail` cases.
- To try a real server: a scratch crate outside the repo depending on `crates/llm` by path, or
  `G1_LLM_URL=http://127.0.0.1:8080/v1 G1_LLM_MODEL=<model> cargo run -p example-llm`.
- A change to the wire format usually needs the same change in the fake server, so the fake keeps
  speaking what real servers send.
- Depends on `g1_http::Client::open`, `SseReader` and `AbortHandle`; see the `g1-http` skill.
