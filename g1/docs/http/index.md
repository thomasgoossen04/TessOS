# g1-http

`g1-http` provides a synchronous HTTP/1.1 and HTTP/2 server and client with minimal dependencies.
It lives behind the optional `http` feature on the umbrella crate (`g1::http`).

## Design

- **No async.** The server spawns a thread per active connection (up to
  `ServerOptions::max_connections`) and dispatches multiplexed HTTP/2 streams on a server-owned
  worker thread pool so blocking I/O does not occupy `g1-core`'s CPU job pool.
- **HTTP/1.1, HTTP/2, and HTTP/3.** On TCP, the server inspects the opening bytes of each
  connection when the transport reports `Protocol::Auto` and speaks HTTP/2 on the RFC 9113 client
  preface, or HTTP/1.1 otherwise. With the optional `http3` feature (`g1 = { features = ["http3"] }`
  or `g1-http = { features = ["http3"] }`), `Server::spawn_http3` / `serve_http3` and
  `Client::with_tls` (with `Version::Http3`) speak HTTP/3 (RFC 9114) and QPACK (RFC 9204, static
  table) over a sans-IO QUIC v1 (RFC 9000/9001) transport backed by `rustls` and
  `rustls-graviola-quic`.
- **Pluggable transport.** TCP (`TcpAcceptor`, `TcpConnector`) is built in. Custom transports
  implement `Stream`, `Acceptor`, and `Connector` and return a `Protocol` (`Auto`, `Http11`, or
  `Http2`).
- **JSON via `nanoserde`.** Enabled by the default `json` feature (`Json<T>`, `SerJson`, `DeJson`,
  and re-exported `nanoserde`).

## Quick example

```rust,no_run
use g1_http::{
    Client, DeJson, Json, Router, SerJson, Server, ServerOptions, Status, get, post, routes,
};

#[derive(SerJson, DeJson)]
#[nserde(crate = "g1_http::nanoserde")]
struct Greeting {
    message: String,
}

#[get("/hello/<name>", crate = g1_http)]
fn hello(name: String) -> Json<Greeting> {
    Json(Greeting {
        message: format!("hello {name}"),
    })
}

#[post("/echo", crate = g1_http)]
fn echo(body: Json<Greeting>) -> (Status, Json<Greeting>) {
    (Status::OK, body)
}

fn main() -> Result<(), g1_http::Error> {
    let mut router = Router::new();
    router.routes(routes![hello, echo]);
    let handle = Server::new(
        router,
        ServerOptions {
            addr: "127.0.0.1:8080".into(),
            ..Default::default()
        },
    )
    .spawn()?;

    let resp = Client::default().get(&format!("http://{}/hello/world", handle.addr()))?;
    assert_eq!(resp.status, Status::OK);
    handle.shutdown();
    Ok(())
}
```

When using the umbrella crate `g1` with the `http` feature, omit `crate = g1_http` (the route
attributes default to `::g1::http`) and write `#[nserde(crate = "g1::http::nanoserde")]`.

## Route attributes

The `#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`, `#[head]`, and `#[options]` attributes
accept a path string and an optional `crate = <path>` override:

- Segments written `<name>` match one percent-decoded path segment and parse into the matching
  function argument via `FromParam`.
- A trailing `<name..>` segment captures the rest of the path.
- Any other function argument is extracted with `FromRequest` (`State<T>`, `Json<T>`, `Query`,
  `Headers`, `Method`, `Body`, `String`, `Vec<u8>`, `Request`, or `Option<T>`).
- The return value converts via `IntoResponse` (`Response`, `Status`, `()`, `&'static str`,
  `String`, `Vec<u8>`, `&'static [u8]`, `Html`, `Json<T>`, `(Status, T)`, `Option<T>`,
  `Result<T, E>`, `Error`).
- Every annotated function stays callable as a regular Rust function, and `routes![a, b]` gathers
  them into a `Vec<Route>`.

## Streaming responses

`Client::open` sends a request like `Client::send_request` but returns a `ResponseReader` as soon
as the status and headers arrive. The body is then read through `std::io::Read` while the server
is still sending it, which is what token streams, logs and other long responses need. Over
HTTP/1.1 the body is decoded as it arrives (`Content-Length`, chunked, or until the server
closes); over HTTP/2 and HTTP/3 it is read in full before `open` returns.

- `ClientOptions::read_timeout` bounds each read, so on a stream it is the longest gap between
  two pieces of the body. `max_body_bytes` applies to whole-body calls only; `open` has no limit.
- The `AbortHandle` passed to `open` ends the request from any thread. While `open` waits for the
  headers it returns `Error::Aborted`; afterwards a waiting read returns at once and every later
  read fails with `io::ErrorKind::ConnectionAborted`. Connecting is bounded by `connect_timeout`
  and is not interrupted. Custom transports support aborts by implementing
  `Stream::close_on_abort`; without it, an abort takes effect at the next read.
- `SseReader` turns any body into server-sent events (`text/event-stream`): each `SseEvent` has the
  `event` name, the `data` lines joined with `\n`, and the `id`. Comments and unknown fields are
  skipped, and an event is limited to `MAX_SSE_EVENT_BYTES`.

```rust,no_run
use g1_http::{AbortHandle, Client, Method, Request, SseReader};

fn follow(url: &str) -> Result<(), g1_http::Error> {
    let request = Request::new(Method::Post, "/").with_body("{\"stream\":true}");
    let abort = AbortHandle::default();
    let response = Client::default().open(url, request, &abort)?;
    for event in SseReader::new(response) {
        let event = event?;
        if event.data == "[DONE]" {
            abort.abort();
            break;
        }
    }
    Ok(())
}
```
