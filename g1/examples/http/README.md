# `g1-http` example

`g1-http` is a synchronous HTTP/1.1, HTTP/2, and HTTP/3 server and client with minimal dependencies
and no async runtime. JSON serialization and extraction use `nanoserde`, HTTP/3 (QUIC + TLS 1.3) is
enabled via the optional `http3` feature (`g1 = { features = ["http3"] }`), and routes can be
declared with either plain `Router` methods or Rocket-style attribute macros (`#[get]`, `#[post]`,
`#[delete]`).

## What this example demonstrates

- Rocket-style route attributes (`#[get]`, `#[post]`, `#[delete]`) using the default `::g1::http` path
- `routes![...]` and `Router::manage` with shared `State<T>` backed by `g1::Mutex`
- Path parameters (`<id>`), query parameters (`Query`), and `Json<T>` via `nanoserde`
- Return types converted with `IntoResponse` (`Option<T>` for 404, `(Status, T)`)
- Spawning a local `Server` and calling it with `Client` over both HTTP/1.1 and HTTP/2

## Running

```sh
cargo run -p example-http
```

For full documentation, see [docs/http/index.md](../../docs/http/index.md).
