//! HTTP request, response, and protocol version types.

use std::net::SocketAddr;

use crate::{Error, Headers, Method, Status, url};

#[cfg(feature = "json")]
use nanoserde::{DeJson, SerJson};

/// HTTP protocol version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Version {
    #[default]
    Http11,
    Http2,
    Http3,
}

/// An owned HTTP request used by both the server and client.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub query: Option<String>,
    pub version: Version,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub peer_addr: Option<SocketAddr>,
    pub(crate) params: Vec<(String, String)>,
}

impl Request {
    pub fn new(method: Method, target: impl AsRef<str>) -> Self {
        let (path, query) = url::split_target(target.as_ref());
        let path = if path.is_empty() {
            "/".to_string()
        } else {
            path.to_string()
        };
        Self {
            method,
            path,
            query: query.map(str::to_string),
            version: Version::Http11,
            headers: Headers::new(),
            body: Vec::new(),
            peer_addr: None,
            params: Vec::new(),
        }
    }

    /// Returns `path` plus `?query` when a query string is present.
    pub fn target(&self) -> String {
        match &self.query {
            Some(q) => format!("{}?{q}", self.path),
            None => self.path.clone(),
        }
    }

    pub fn header(mut self, name: impl AsRef<str>, value: impl Into<String>) -> Self {
        self.headers.set(name, value);
        self
    }

    pub fn with_body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    #[cfg(feature = "json")]
    pub fn with_json<T: SerJson>(mut self, value: &T) -> Self {
        self.headers
            .set("content-type", "application/json; charset=utf-8");
        self.body = value.serialize_json().into_bytes();
        self
    }

    /// Returns a matched route parameter by name (for example `"id"` for `/users/<id>`).
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Returns the decoded query-string pairs.
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        self.query
            .as_deref()
            .map(url::parse_query)
            .unwrap_or_default()
    }

    /// Returns the first decoded value for query parameter `name`.
    pub fn query_param(&self, name: &str) -> Option<String> {
        let query = self.query.as_deref()?;
        url::parse_query(query)
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }

    pub fn text(&self) -> Result<String, Error> {
        Ok(String::from_utf8(self.body.clone())?)
    }

    #[cfg(feature = "json")]
    pub fn json<T: DeJson>(&self) -> Result<T, Error> {
        let s = std::str::from_utf8(&self.body).map_err(|e| Error::Json {
            detail: e.to_string(),
        })?;
        T::deserialize_json(s).map_err(|e| Error::Json {
            detail: e.to_string(),
        })
    }
}

/// An owned HTTP response used by both the server and client.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: Status,
    pub version: Version,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: Status) -> Self {
        Self {
            status,
            version: Version::Http11,
            headers: Headers::new(),
            body: Vec::new(),
        }
    }

    pub fn ok() -> Self {
        Self::new(Status::OK)
    }

    pub fn text(status: Status, body: impl Into<String>) -> Self {
        let mut resp = Self::new(status);
        resp.headers
            .set("content-type", "text/plain; charset=utf-8");
        resp.body = body.into().into_bytes();
        resp
    }

    pub fn html(status: Status, body: impl Into<String>) -> Self {
        let mut resp = Self::new(status);
        resp.headers.set("content-type", "text/html; charset=utf-8");
        resp.body = body.into().into_bytes();
        resp
    }

    pub fn bytes(status: Status, body: impl Into<Vec<u8>>) -> Self {
        let mut resp = Self::new(status);
        resp.headers.set("content-type", "application/octet-stream");
        resp.body = body.into();
        resp
    }

    #[cfg(feature = "json")]
    pub fn json<T: SerJson>(status: Status, value: &T) -> Self {
        let mut resp = Self::new(status);
        resp.headers
            .set("content-type", "application/json; charset=utf-8");
        resp.body = value.serialize_json().into_bytes();
        resp
    }

    pub fn header(mut self, name: impl AsRef<str>, value: impl Into<String>) -> Self {
        self.headers.set(name, value);
        self
    }

    pub fn with_body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub fn body_text(&self) -> Result<String, Error> {
        Ok(String::from_utf8(self.body.clone())?)
    }

    #[cfg(feature = "json")]
    pub fn body_json<T: DeJson>(&self) -> Result<T, Error> {
        let s = std::str::from_utf8(&self.body).map_err(|e| Error::Json {
            detail: e.to_string(),
        })?;
        T::deserialize_json(s).map_err(|e| Error::Json {
            detail: e.to_string(),
        })
    }
}

impl Default for Response {
    fn default() -> Self {
        Self::ok()
    }
}
