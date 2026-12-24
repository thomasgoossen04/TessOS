//! Error type for `g1-llm`.

g1_core::error! {
    /// What can go wrong while talking to a model server.
    pub enum Error {
        /// The request couldn't be sent or the reply couldn't be read.
        Http { source: g1_http::Error } => "model server unreachable: {source}",
        /// The server answered with an error status; `message` is its explanation.
        Api { status: u16, message: String } => "model server error {status}: {message}",
        /// JSON from the server, or a tool call's arguments, couldn't be parsed or decoded.
        Json { detail: String } => "invalid json: {detail}",
        /// The server's reply doesn't have the shape of an OpenAI-compatible response.
        Protocol { detail: String } => "unexpected reply from model server: {detail}",
        /// Neither the request nor the client's options name a model.
        NoModel => "no model given in the request or the client options",
        /// The request's `Cancel` was cancelled.
        Cancelled => "request cancelled",
        /// The request took longer than `Options::timeout`.
        TimedOut => "request timed out",
    }
}

impl Error {
    pub(crate) fn protocol(detail: impl Into<String>) -> Self {
        Self::Protocol {
            detail: detail.into(),
        }
    }
}
