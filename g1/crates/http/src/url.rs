//! URL parsing and query-string / percent-encoding helpers.

use crate::Error;

/// Parsed HTTP or HTTPS URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub query: Option<String>,
}

impl Url {
    pub fn parse(input: &str) -> Result<Self, Error> {
        let (scheme_raw, rest) = input
            .split_once("://")
            .ok_or_else(|| Error::invalid_url("missing `://`"))?;
        let scheme = scheme_raw.to_ascii_lowercase();
        let default_port = match scheme.as_str() {
            "http" => 80,
            "https" => 443,
            _ => {
                return Err(Error::UnsupportedScheme { scheme });
            }
        };

        let (authority, path_and_query) = match rest.find(['/', '?']) {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };
        if authority.is_empty() {
            return Err(Error::invalid_url("missing host"));
        }

        let (host, port) = parse_authority(authority, default_port)?;
        let (raw_path, query) = split_target(path_and_query);
        let path = if raw_path.is_empty() {
            "/".to_string()
        } else {
            raw_path.to_string()
        };

        Ok(Self {
            scheme,
            host,
            port,
            path,
            query: query.map(str::to_string),
        })
    }

    /// Returns `host` or `host:port` when `port` differs from the scheme default.
    pub fn authority(&self) -> String {
        let default = match self.scheme.as_str() {
            "https" => 443,
            _ => 80,
        };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// Returns the request target (`path` plus optional `?query`).
    pub fn target(&self) -> String {
        match &self.query {
            Some(q) => format!("{}?{q}", self.path),
            None => self.path.clone(),
        }
    }
}

fn parse_authority(authority: &str, default_port: u16) -> Result<(String, u16), Error> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let (host, rest) = after_open
            .split_once(']')
            .ok_or_else(|| Error::invalid_url("unclosed IPv6 bracket"))?;
        if rest.is_empty() {
            return Ok((host.to_string(), default_port));
        }
        let port_str = rest
            .strip_prefix(':')
            .ok_or_else(|| Error::invalid_url("expected `:` before port"))?;
        let port = port_str
            .parse::<u16>()
            .map_err(|_| Error::invalid_url("invalid port"))?;
        return Ok((host.to_string(), port));
    }

    match authority.rsplit_once(':') {
        Some((host, port_str)) => {
            if host.is_empty() {
                return Err(Error::invalid_url("missing host"));
            }
            let port = port_str
                .parse::<u16>()
                .map_err(|_| Error::invalid_url("invalid port"))?;
            Ok((host.to_string(), port))
        }
        None => Ok((authority.to_string(), default_port)),
    }
}

pub(crate) fn split_target(target: &str) -> (&str, Option<&str>) {
    let target = target.split('#').next().unwrap_or(target);
    match target.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (target, None),
    }
}

/// Decodes `%XX` sequences in a URL path segment.
pub fn percent_decode(input: &str) -> Result<String, Error> {
    decode_bytes(input.as_bytes(), false)
}

/// Parses a `key=value&...` query string into percent-decoded pairs (`+` becomes space).
pub fn parse_query(query: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        let key = decode_bytes(k.as_bytes(), true).unwrap_or_else(|_| k.to_string());
        let val = decode_bytes(v.as_bytes(), true).unwrap_or_else(|_| v.to_string());
        out.push((key, val));
    }
    out
}

fn decode_bytes(bytes: &[u8], plus_as_space: bool) -> Result<String, Error> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = hex_value(bytes[i + 1])
                    .ok_or_else(|| Error::malformed("invalid percent-encoding"))?;
                let lo = hex_value(bytes[i + 2])
                    .ok_or_else(|| Error::malformed("invalid percent-encoding"))?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'%' => return Err(Error::malformed("truncated percent-encoding")),
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Ok(String::from_utf8(out)?)
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Url, parse_query, percent_decode};

    #[test]
    fn parses_http_url_with_port_and_query() {
        let url = Url::parse("http://127.0.0.1:8080/users?page=2&q=a+b").expect("valid url");
        assert_eq!(url.scheme, "http");
        assert_eq!(url.host, "127.0.0.1");
        assert_eq!(url.port, 8080);
        assert_eq!(url.path, "/users");
        assert_eq!(url.query.as_deref(), Some("page=2&q=a+b"));
        assert_eq!(url.authority(), "127.0.0.1:8080");
        assert_eq!(url.target(), "/users?page=2&q=a+b");
    }

    #[test]
    fn parses_ipv6_url() {
        let url = Url::parse("http://[::1]:9000").expect("valid ipv6 url");
        assert_eq!(url.host, "::1");
        assert_eq!(url.port, 9000);
        assert_eq!(url.path, "/");
        assert_eq!(url.authority(), "[::1]:9000");
    }

    #[test]
    fn decodes_percent_and_query() {
        assert_eq!(
            percent_decode("hello%20world").expect("decode"),
            "hello world"
        );
        let pairs = parse_query("a=1&b=hello+world&c=%2F");
        assert_eq!(
            pairs,
            vec![
                ("a".into(), "1".into()),
                ("b".into(), "hello world".into()),
                ("c".into(), "/".into()),
            ]
        );
    }
}
