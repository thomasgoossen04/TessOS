---
name: g1-http
description: Working with g1-http (and g1-http-macros) - synchronous HTTP/1.1 and HTTP/2 server and client, streaming response reads with server-sent events and aborts, Router, Route, State, Json (nanoserde), Client, Server, Transport abstraction, and Rocket-style route attribute macros. Use when writing HTTP code or changing anything in crates/http or crates/http-macros.
---

# g1-http

Synchronous HTTP/1.1 and HTTP/2 server and client with minimal dependencies. Users reach it as
`g1::http` (behind the optional `http` feature) or directly via `g1-http`. User-facing docs live
in `docs/http/index.md`.

## What's in it

| Item | For | File | Docs |
|------|-----|------|------|
| `Server`, `ServerOptions`, `ServerHandle` | blocking server and shutdown handle | `http/src/server.rs` | `index.md` |
| `Client`, `ClientOptions` | blocking client with redirect following | `http/src/client.rs` | `index.md` |
| `Client::open`, `ResponseReader` | response whose body is read as it arrives (`Read`), `read_body` | `http/src/client.rs` | `index.md` (Streaming responses) |
| `SseReader`, `SseEvent`, `MAX_SSE_EVENT_BYTES` | server-sent events from any `Read` | `http/src/sse.rs` | `index.md` (Streaming responses) |
| `AbortHandle` | ends a request from any thread, also before the headers; `Stream::close_on_abort` wires it to a connection | `http/src/transport.rs` | `index.md` (Streaming responses) |
| `Router`, `Route`, `routes!` | path matching (`<id>`, `<path..>`) and dispatch | `http/src/router.rs`, `http/src/lib.rs` | `index.md` |
| `#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`, `#[head]`, `#[options]` | Rocket-style route attribute macros | `http-macros/src/lib.rs` | `index.md` |
| `Request`, `Response`, `Version` | owned HTTP messages | `http/src/message.rs` | `index.md` |
| `Method`, `Status`, `Headers`, `Url`, `percent_decode`, `parse_query` | core HTTP primitives | `http/src/method.rs`, `status.rs`, `header.rs`, `url.rs` | `index.md` |
| `State<T>`, `StateMap`, `Json<T>`, `Html`, `Body`, `Query` | extractors and responders | `http/src/body.rs` | `index.md` |
| `FromParam`, `FromRequest`, `IntoResponse` | handler extraction and conversion traits | `http/src/body.rs` | `index.md` |
| `Stream`, `Acceptor`, `Connector`, `Protocol`, `TcpAcceptor`, `TcpConnector` | pluggable transport layer (TCP built-in) | `http/src/transport.rs` | `index.md` |
| `TlsServerConfig`, `TlsClientConfig` | TLS 1.3 cert/key and trust store (`http3` feature) | `http/src/tls.rs` | `index.md` |
| `Error` | crate error enum via `g1_core::error!` | `http/src/error.rs` | `index.md` |
| `nanoserde`, `SerJson`, `DeJson` | re-exported under default `json` feature | `http/src/lib.rs` | `index.md` |

## How it's built

- **No async.** Each accepted connection runs on its own thread (bounded by
  `ServerOptions::max_connections`). A dedicated server-owned `ThreadPool` dispatches completed
  HTTP/2 streams so blocking I/O does not occupy `g1-core`'s CPU job pool.
- **HTTP/1.1 (`h1.rs`).** Supports `Content-Length`, chunked transfer encoding, keep-alive, and
  configurable header/body byte limits. On the client, `open_response` reads only the status line
  and headers and hands back a `BodyReader` that decodes the body lazily; `read_body_limited`
  drains it under `max_body_bytes`. Server-side request bodies are read whole.
- **Client streaming (`client.rs`).** Every client call goes through `Client::open` (redirect loop)
  and `open_once`; `send_request` is `open` plus `read_body_limited`. HTTP/2 and HTTP/3 return a
  `ResponseReader` over a buffered body. The caller's `AbortHandle` is attached to the `Stream`
  before `split` (`close_on_abort`; TCP stores a `try_clone` that `shutdown(Both)`s). The handle
  holds that clone, so `ResponseReader::drop` and a failed `open_once` `detach` it, or the socket
  would stay open as long as the handle. `open` maps any error after an abort to
  `Error::Aborted`; `ResponseReader::read` reports `ConnectionAborted` for any read that returns
  after an abort, whatever the transport returned.
- **HTTP/2 (`h2.rs`) and HPACK (`hpack.rs`).** `Protocol::Auto` reads up to 24 bytes into a
  `PrefixedReader` to detect the RFC 9113 client preface (`PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n`) and
  falls back to HTTP/1.1 without requiring `TcpStream::peek`. HPACK implements the RFC 7541 static
  table, dynamic table with eviction, and canonical Huffman decoding (verified by Kraft's
  inequality and RFC 7541 Appendix C.4.1 tests). The encoder uses the static table and literal
  headers without indexing.
- **HTTP/3, QUIC, QPACK, and TLS (`http3` feature).** `tls.rs` builds `rustls` TLS 1.3 configs
  using `rustls-graviola-quic` (pure Rust + inline asm, no `cc`/`cmake`, zero `syn`) and includes
  a small PEM base64 parser. `quic.rs` implements sans-IO QUIC v1 (varints, Initial/Handshake/
  1-RTT packet protection & header protection, ordered `CRYPTO`/`STREAM` reassembly, exact ACK
  ranges, and timeout retransmission) driven over `std::net::UdpSocket` in `h3.rs`. `qpack.rs`
  implements RFC 9204 with the 99-entry static table, literals, and `hpack::huffman_decode`
  (dynamic table disabled via `SETTINGS_QPACK_MAX_TABLE_CAPACITY = 0`).
- **Transport abstraction (`transport.rs`).** `Stream::split` splits a connection into independent
  read/write halves. `Acceptor` and `Connector` return a `Protocol` (`Auto`, `Http11`, `Http2`).
- **Headers & query strings.** Stored in `Vec<(String, String)>` rather than `g1_core::HashMap`
  to avoid hash-DoS on untrusted keys while keeping small lists fast and ordered.
- **Route macros (`http-macros`).** Hand-written against `proc_macro` with no `syn`/`quote`/
  `proc-macro2`. Each attribute keeps the original `fn` intact and emits a hidden sibling unit
  struct (`struct name {}`) with the same name and visibility (matching `unreachable_pub` requirements and staying out of the value namespace so the `fn` stays callable) exposing
  `__g1_route()`. Attributes default to `::g1::http` and accept `crate = <path>`.
- **JSON.** `nanoserde` (`default-features = false, features = ["std", "json"]`) is approved in
  `deps.allow`. When deriving `SerJson`/`DeJson` without a direct `nanoserde` dependency, add
  `#[nserde(crate = "g1::http::nanoserde")]` (or `g1_http::nanoserde` when depending directly on
  `g1-http`).

## Changing it

- Keep `#[cfg(target_os = ...)]` out of `g1-http` (everything uses `std::net`).
- Keep `docs/http/index.md` included as a doctest in `crates/http/src/lib.rs`.
- Integration tests live in `crates/http/tests/http.rs` and run the full suite against both
  `Version::Http11` and `Version::Http2`. `tests/stream.rs` drives `open`, `SseReader`, aborts
  and read timeouts against a raw `TcpListener` that writes chunks on cue.
- `g1-llm` streams model output through `Client::open`, `SseReader` and `AbortHandle`; run its
  tests too when changing the client.
- Run the checks that fit the change before committing (see [build-and-test](../build-and-test/SKILL.md)).
