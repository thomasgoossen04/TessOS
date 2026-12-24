//! Error type for `g1-http` operations.

g1_core::error! {
    /// What can go wrong while parsing, sending, or serving HTTP traffic.
    pub enum Error {
        /// An underlying socket or stream I/O call failed.
        Io { source: std::io::Error } => "http i/o error: {source}",
        /// The URL is missing a supported scheme or host, or has an invalid port.
        InvalidUrl { detail: String } => "invalid url: {detail}",
        /// The URL scheme is not supported by the configured connector.
        UnsupportedScheme { scheme: String } => "unsupported url scheme: {scheme}",
        /// An HTTP/1.1 or HTTP/2 message is malformed.
        Malformed { detail: String } => "malformed http message: {detail}",
        /// A request or response header section exceeded the configured limit.
        HeadersTooLarge => "http headers exceed configured limit",
        /// A request or response body exceeded the configured limit.
        BodyTooLarge => "http body exceeds configured limit",
        /// The peer closed the connection before the message completed.
        ConnectionClosed => "connection closed",
        /// An HTTP/2 stream was reset by the peer with the given error code.
        StreamReset { code: u32 } => "http/2 stream reset with code {code}",
        /// The peer sent an HTTP/2 GOAWAY frame with the given error code.
        GoAway { code: u32 } => "http/2 connection closed with code {code}",
        /// A route pattern is invalid (for example, an unclosed `<param>`).
        InvalidRoute { detail: String } => "invalid route pattern: {detail}",
        /// The request's [`AbortHandle`](crate::AbortHandle) was aborted.
        Aborted => "request aborted",
        /// A redirect limit or loop was reached.
        TooManyRedirects => "too many redirects",
        /// JSON serialization or deserialization failed.
        Json { detail: String } => "invalid json: {detail}",
        /// A body could not be decoded as UTF-8.
        Utf8 { source: std::string::FromUtf8Error } => "invalid utf-8: {source}",
        /// A TLS configuration or handshake error occurred.
        Tls { detail: String } => "tls error: {detail}",
        /// A QUIC transport or HTTP/3 framing error occurred.
        Quic { detail: String } => "quic error: {detail}",
    }
}

impl Error {
    pub(crate) fn malformed(detail: impl Into<String>) -> Self {
        Self::Malformed {
            detail: detail.into(),
        }
    }

    pub(crate) fn invalid_url(detail: impl Into<String>) -> Self {
        Self::InvalidUrl {
            detail: detail.into(),
        }
    }

    #[cfg(feature = "http3")]
    pub(crate) fn tls(detail: impl Into<String>) -> Self {
        Self::Tls {
            detail: detail.into(),
        }
    }

    #[cfg(feature = "http3")]
    pub(crate) fn quic(detail: impl Into<String>) -> Self {
        Self::Quic {
            detail: detail.into(),
        }
    }
}
