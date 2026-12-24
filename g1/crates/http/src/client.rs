//! Blocking HTTP/1.1 and HTTP/2 client.

use std::fmt;
use std::io::{self, BufReader, Cursor, Read};
use std::sync::Arc;
use std::time::Duration;

use crate::transport::{AbortHandle, Connector, Protocol, TcpConnector};
use crate::{Error, Headers, Method, Request, Response, Status, Url, Version, h1, h2};

#[cfg(feature = "json")]
use nanoserde::SerJson;

/// Configuration for [`Client`].
#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub version: Version,
    pub connect_timeout: Option<Duration>,
    /// Longest wait for each read; on a streamed body, the longest gap between two pieces.
    pub read_timeout: Option<Duration>,
    pub write_timeout: Option<Duration>,
    pub max_header_bytes: usize,
    /// Largest body a whole-body call (`get`, `send_request`, ...) reads; [`Client::open`]
    /// streams without a limit.
    pub max_body_bytes: usize,
    pub max_redirects: usize,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            version: Version::Http11,
            connect_timeout: Some(Duration::from_secs(10)),
            read_timeout: Some(Duration::from_secs(30)),
            write_timeout: Some(Duration::from_secs(30)),
            max_header_bytes: 64 * 1024,
            max_body_bytes: 16 * 1024 * 1024,
            max_redirects: 5,
        }
    }
}

/// Blocking HTTP client supporting HTTP/1.1 and HTTP/2.
#[derive(Clone)]
pub struct Client {
    options: ClientOptions,
    connector: Arc<dyn Connector>,
    #[cfg(feature = "http3")]
    tls: crate::TlsClientConfig,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(ClientOptions::default())
    }
}

impl Client {
    pub fn new(options: ClientOptions) -> Self {
        Self {
            options,
            connector: Arc::new(TcpConnector),
            #[cfg(feature = "http3")]
            tls: crate::TlsClientConfig::default(),
        }
    }

    /// Creates a client configured with TLS trust settings for HTTP/3 (and TLS transports).
    #[cfg(feature = "http3")]
    pub fn with_tls(options: ClientOptions, tls: crate::TlsClientConfig) -> Self {
        Self {
            options,
            connector: Arc::new(TcpConnector),
            tls,
        }
    }

    /// Creates a client using a custom [`Connector`] (for example, a TLS connector).
    pub fn with_connector(options: ClientOptions, connector: impl Connector) -> Self {
        Self {
            options,
            connector: Arc::new(connector),
            #[cfg(feature = "http3")]
            tls: crate::TlsClientConfig::default(),
        }
    }

    pub fn get(&self, url: &str) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Get, "/"))
    }

    pub fn head(&self, url: &str) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Head, "/"))
    }

    pub fn delete(&self, url: &str) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Delete, "/"))
    }

    pub fn post(&self, url: &str, body: impl Into<Vec<u8>>) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Post, "/").with_body(body))
    }

    pub fn put(&self, url: &str, body: impl Into<Vec<u8>>) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Put, "/").with_body(body))
    }

    pub fn patch(&self, url: &str, body: impl Into<Vec<u8>>) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Patch, "/").with_body(body))
    }

    #[cfg(feature = "json")]
    pub fn post_json<T: SerJson>(&self, url: &str, value: &T) -> Result<Response, Error> {
        self.send_request(url, Request::new(Method::Post, "/").with_json(value))
    }

    /// Sends `request` to `url` (replacing `request.path` and `request.query` from `url`).
    pub fn send_request(&self, url: &str, request: Request) -> Result<Response, Error> {
        let mut reader = self.open(url, request, &AbortHandle::default())?;
        let mut body = Vec::new();
        h1::read_body_limited(&mut reader, &mut body, self.options.max_body_bytes)?;
        Ok(Response {
            status: reader.status,
            version: reader.version,
            headers: std::mem::take(&mut reader.headers),
            body,
        })
    }

    /// Sends `request` to `url` like [`Client::send_request`] and returns as soon as the status
    /// and headers have arrived; the body is read from the returned [`ResponseReader`] as it
    /// comes in. Over HTTP/2 and HTTP/3 the body is read in full before `open` returns.
    ///
    /// Aborting `abort` from another thread ends the request, also while it waits for the
    /// headers: `open` then returns [`Error::Aborted`] and reads fail with
    /// `io::ErrorKind::ConnectionAborted`. Connecting is bounded by `connect_timeout` and is not
    /// interrupted. A handle serves one request at a time.
    pub fn open(
        &self,
        url: &str,
        mut request: Request,
        abort: &AbortHandle,
    ) -> Result<ResponseReader, Error> {
        let mut current = Url::parse(url)?;
        for _ in 0..=self.options.max_redirects {
            request.path = current.path.clone();
            request.query = current.query.clone();
            let resp = self.open_once(&current, &request, abort).map_err(|e| {
                abort.detach();
                if abort.is_aborted() {
                    Error::Aborted
                } else {
                    e
                }
            })?;
            let is_redirect = matches!(
                resp.status,
                Status::MOVED_PERMANENTLY
                    | Status::FOUND
                    | Status::SEE_OTHER
                    | Status::TEMPORARY_REDIRECT
                    | Status::PERMANENT_REDIRECT
            );
            if !is_redirect {
                return Ok(resp);
            }
            let Some(location) = resp.headers.get("location") else {
                return Ok(resp);
            };
            if matches!(
                resp.status,
                Status::MOVED_PERMANENTLY | Status::FOUND | Status::SEE_OTHER
            ) && request.method != Method::Head
            {
                request.method = Method::Get;
                request.body.clear();
                request.headers.remove("content-length");
                request.headers.remove("content-type");
            }
            current = if location.starts_with("http://") || location.starts_with("https://") {
                Url::parse(location)?
            } else if location.starts_with('/') {
                let (path, query) = crate::url::split_target(location);
                Url {
                    path: path.to_string(),
                    query: query.map(str::to_string),
                    ..current
                }
            } else {
                return Ok(resp);
            };
        }
        Err(Error::TooManyRedirects)
    }

    fn open_once(
        &self,
        url: &Url,
        request: &Request,
        abort: &AbortHandle,
    ) -> Result<ResponseReader, Error> {
        if abort.is_aborted() {
            return Err(Error::Aborted);
        }
        if self.options.version == Version::Http3 {
            #[cfg(feature = "http3")]
            {
                let timeout = self
                    .options
                    .read_timeout
                    .or(self.options.connect_timeout)
                    .unwrap_or(Duration::from_secs(30));
                let resp = crate::h3::send_request(
                    url,
                    request,
                    &self.tls,
                    timeout,
                    self.options.max_body_bytes,
                )?;
                return Ok(ResponseReader::buffered(resp, abort.clone()));
            }
            #[cfg(not(feature = "http3"))]
            {
                return Err(Error::malformed(
                    "HTTP/3 requires the `http3` feature on g1-http",
                ));
            }
        }

        let (stream, negotiated) = self
            .connector
            .connect(
                &url.scheme,
                &url.host,
                url.port,
                self.options.connect_timeout,
            )
            .map_err(|e| {
                if e.kind() == io::ErrorKind::Unsupported {
                    Error::UnsupportedScheme {
                        scheme: url.scheme.clone(),
                    }
                } else {
                    Error::Io { source: e }
                }
            })?;
        let _ = stream.set_read_timeout(self.options.read_timeout);
        let _ = stream.set_write_timeout(self.options.write_timeout);
        stream.close_on_abort(abort);

        let use_h2 = match negotiated {
            Protocol::Http2 => true,
            Protocol::Http11 => false,
            Protocol::Auto => self.options.version == Version::Http2,
        };
        let (reader, mut writer) = stream.split()?;
        if use_h2 {
            let resp = h2::send_request(reader, writer, url, request, self.options.max_body_bytes)?;
            return Ok(ResponseReader::buffered(resp, abort.clone()));
        }

        let limits = h1::Limits {
            max_header_bytes: self.options.max_header_bytes,
            max_body_bytes: self.options.max_body_bytes,
        };
        h1::write_request(&mut writer, request, &url.authority())?;
        let (status, headers, body) =
            h1::open_response(BufReader::new(reader), request.method, limits)?;
        Ok(ResponseReader {
            status,
            version: Version::Http11,
            headers,
            body: Box::new(body),
            abort: abort.clone(),
        })
    }
}

/// A response whose body is read as it arrives, through [`Read`]. Dropping it closes the
/// connection. Reads after its [`AbortHandle`] is aborted fail with
/// `io::ErrorKind::ConnectionAborted`.
pub struct ResponseReader {
    pub status: Status,
    pub version: Version,
    pub headers: Headers,
    body: Box<dyn Read + Send>,
    abort: AbortHandle,
}

impl ResponseReader {
    fn buffered(resp: Response, abort: AbortHandle) -> Self {
        Self {
            status: resp.status,
            version: resp.version,
            headers: resp.headers,
            body: Box::new(Cursor::new(resp.body)),
            abort,
        }
    }

    /// Reads the rest of the body, failing once it exceeds `max_bytes`.
    pub fn read_body(&mut self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        h1::read_body_limited(self, &mut out, max_bytes)?;
        Ok(out)
    }
}

impl Read for ResponseReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.abort.is_aborted() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        match self.body.read(buf) {
            Ok(_) | Err(_) if self.abort.is_aborted() => {
                Err(io::ErrorKind::ConnectionAborted.into())
            }
            result => result,
        }
    }
}

impl Drop for ResponseReader {
    fn drop(&mut self) {
        self.abort.detach();
    }
}

impl fmt::Debug for ResponseReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResponseReader")
            .field("status", &self.status)
            .field("version", &self.version)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}
