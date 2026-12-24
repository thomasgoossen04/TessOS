//! Synchronous HTTP/1.1, HTTP/2, and HTTP/3 server and client with minimal dependencies.
//!
//! Designed for small, plain code without async runtimes. JSON extraction and serialization use
//! `nanoserde` when the default `json` feature is enabled. See `docs/http/index.md` for details.

mod body;
mod client;
mod error;
mod h1;
mod h2;
#[cfg(feature = "http3")]
mod h3;
mod header;
mod hpack;
mod message;
mod method;
#[cfg(feature = "http3")]
mod qpack;
#[cfg(feature = "http3")]
mod quic;
mod router;
mod server;
mod sse;
mod status;
#[cfg(feature = "http3")]
mod tls;
mod transport;
mod url;

pub use body::{Body, FromParam, FromRequest, Html, IntoResponse, Query, State, StateMap};
pub use client::{Client, ClientOptions, ResponseReader};
pub use error::Error;
pub use g1_http_macros::{delete, get, head, options, patch, post, put};
pub use header::Headers;
pub use message::{Request, Response, Version};
pub use method::Method;
pub use router::{Route, Router};
pub use server::{Server, ServerHandle, ServerOptions};
pub use sse::{MAX_SSE_EVENT_BYTES, SseEvent, SseReader};
pub use status::Status;
pub use transport::{
    AbortHandle, Acceptor, Connector, Protocol, Stream, TcpAcceptor, TcpConnector,
};
pub use url::{Url, parse_query, percent_decode};

#[cfg(feature = "json")]
pub use body::Json;
#[cfg(feature = "json")]
pub use nanoserde;
#[cfg(feature = "json")]
pub use nanoserde::{DeJson, SerJson};

#[cfg(feature = "http3")]
pub use tls::{TlsClientConfig, TlsServerConfig};

/// Collects route functions annotated with HTTP method attributes into a `Vec<Route>`.
#[macro_export]
macro_rules! routes {
    ($($route:path),* $(,)?) => {
        ::std::vec![$(<$route>::__g1_route()),*]
    };
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/http/index.md")]
struct DocsHttpIndex;

/// ```compile_fail
/// #[g1_http::get("missing-slash", crate = g1_http)]
/// fn bad() {}
/// ```
/// ```compile_fail
/// #[g1_http::get("/users/<id>", crate = g1_http)]
/// fn missing_arg() {}
/// ```
/// ```compile_fail
/// #[g1_http::get("/", crate = g1_http)]
/// async fn no_async() {}
/// ```
#[cfg(doctest)]
struct DocsHttpMacroErrors;
