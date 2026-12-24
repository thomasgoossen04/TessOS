//! HTTP/1.1 wire codec (request/response reading and writing, including chunked transfer).

use std::io::{self, BufRead, Write};
use std::str::FromStr;

use crate::{Error, Headers, Method, Request, Response, Status, Version};

const MAX_HEADERS: usize = 128;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) max_header_bytes: usize,
    pub(crate) max_body_bytes: usize,
}

pub(crate) struct ParsedRequest {
    pub(crate) request: Request,
    pub(crate) keep_alive: bool,
}

pub(crate) fn read_request<R: BufRead>(
    reader: &mut R,
    limits: Limits,
) -> Result<Option<ParsedRequest>, Error> {
    let mut header_bytes = 0;
    let Some(line) = read_line_limited(reader, limits.max_header_bytes, &mut header_bytes)? else {
        return Ok(None);
    };
    let mut parts = line.split(' ');
    let method_str = parts
        .next()
        .ok_or_else(|| Error::malformed("missing request method"))?;
    let target = parts
        .next()
        .ok_or_else(|| Error::malformed("missing request target"))?;
    let version_str = parts
        .next()
        .ok_or_else(|| Error::malformed("missing http version"))?;
    if parts.next().is_some() {
        return Err(Error::malformed("unexpected extra token in request line"));
    }
    let method = Method::from_str(method_str)?;
    let http10 = match version_str {
        "HTTP/1.1" => false,
        "HTTP/1.0" => true,
        _ => {
            return Err(Error::malformed(format!(
                "unsupported http version `{version_str}`"
            )));
        }
    };

    let headers = read_headers(reader, limits.max_header_bytes, &mut header_bytes)?;
    let body = read_body(reader, &headers, limits.max_body_bytes)?;
    let keep_alive = should_keep_alive(&headers, http10);

    let mut request = Request::new(method, target);
    request.version = Version::Http11;
    request.headers = headers;
    request.body = body;
    Ok(Some(ParsedRequest {
        request,
        keep_alive,
    }))
}

pub(crate) fn write_response<W: Write>(
    writer: &mut W,
    resp: &Response,
    keep_alive: bool,
    head_only: bool,
) -> Result<(), Error> {
    let reason = resp.status.reason();
    write!(writer, "HTTP/1.1 {} {reason}\r\n", resp.status.code())?;
    let mut has_length = false;
    let mut has_connection = false;
    for (name, value) in resp.headers.iter() {
        if name.eq_ignore_ascii_case("content-length") {
            has_length = true;
        }
        if name.eq_ignore_ascii_case("connection") {
            has_connection = true;
        }
        write!(writer, "{name}: {value}\r\n")?;
    }
    if !has_length && !resp.headers.contains("transfer-encoding") {
        write!(writer, "content-length: {}\r\n", resp.body.len())?;
    }
    if !has_connection {
        let conn = if keep_alive { "keep-alive" } else { "close" };
        write!(writer, "connection: {conn}\r\n")?;
    }
    writer.write_all(b"\r\n")?;
    if !head_only && !resp.body.is_empty() {
        writer.write_all(&resp.body)?;
    }
    writer.flush()?;
    Ok(())
}

pub(crate) fn write_request<W: Write>(
    writer: &mut W,
    req: &Request,
    authority: &str,
) -> Result<(), Error> {
    write!(writer, "{} {} HTTP/1.1\r\n", req.method, req.target())?;
    let mut has_host = false;
    let mut has_length = false;
    let mut has_connection = false;
    for (name, value) in req.headers.iter() {
        if name.eq_ignore_ascii_case("host") {
            has_host = true;
        }
        if name.eq_ignore_ascii_case("content-length") {
            has_length = true;
        }
        if name.eq_ignore_ascii_case("connection") {
            has_connection = true;
        }
        write!(writer, "{name}: {value}\r\n")?;
    }
    if !has_host {
        write!(writer, "host: {authority}\r\n")?;
    }
    if !has_length
        && (!req.body.is_empty()
            || matches!(req.method, Method::Post | Method::Put | Method::Patch))
    {
        write!(writer, "content-length: {}\r\n", req.body.len())?;
    }
    if !has_connection {
        writer.write_all(b"connection: close\r\n")?;
    }
    writer.write_all(b"\r\n")?;
    if !req.body.is_empty() {
        writer.write_all(&req.body)?;
    }
    writer.flush()?;
    Ok(())
}

/// Reads the status line and headers, and returns a reader for the body that follows.
pub(crate) fn open_response<R: BufRead>(
    mut reader: R,
    method: Method,
    limits: Limits,
) -> Result<(Status, Headers, BodyReader<R>), Error> {
    let mut header_bytes = 0;
    let line = read_line_limited(&mut reader, limits.max_header_bytes, &mut header_bytes)?
        .ok_or(Error::ConnectionClosed)?;
    let mut parts = line.splitn(3, ' ');
    let version_str = parts
        .next()
        .ok_or_else(|| Error::malformed("missing status version"))?;
    if version_str != "HTTP/1.1" && version_str != "HTTP/1.0" {
        return Err(Error::malformed(format!(
            "unsupported response version `{version_str}`"
        )));
    }
    let code_str = parts
        .next()
        .ok_or_else(|| Error::malformed("missing status code"))?;
    let code = code_str
        .parse::<u16>()
        .map_err(|_| Error::malformed(format!("invalid status code `{code_str}`")))?;
    let status = Status(code);

    let headers = read_headers(&mut reader, limits.max_header_bytes, &mut header_bytes)?;
    let no_body = method == Method::Head
        || status.is_informational()
        || status == Status::NO_CONTENT
        || status == Status::NOT_MODIFIED;
    let framing = if no_body {
        Framing::Length(0)
    } else {
        body_framing(&headers)?
    };
    Ok((status, headers, BodyReader::new(reader, framing)))
}

/// Reads all of `body` into `out`, failing once it would exceed `max_bytes`.
pub(crate) fn read_body_limited(
    body: &mut dyn io::Read,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<(), Error> {
    let mut chunk = [0u8; 8192];
    loop {
        let n = match body.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(body_error(e)),
        };
        if n == 0 {
            return Ok(());
        }
        if out.len() + n > max_bytes {
            return Err(Error::BodyTooLarge);
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

fn body_error(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::UnexpectedEof => Error::ConnectionClosed,
        io::ErrorKind::InvalidData => Error::malformed(e.to_string()),
        _ => Error::Io { source: e },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    Length(u64),
    Chunked,
    UntilClose,
}

fn body_framing(headers: &Headers) -> Result<Framing, Error> {
    let is_chunked = headers
        .get_all("transfer-encoding")
        .any(|v| v.to_ascii_lowercase().contains("chunked"));
    if is_chunked {
        return Ok(Framing::Chunked);
    }
    if let Some(len_str) = headers.get("content-length") {
        let len = len_str
            .trim()
            .parse::<u64>()
            .map_err(|_| Error::malformed("invalid content-length"))?;
        return Ok(Framing::Length(len));
    }
    Ok(Framing::UntilClose)
}

/// Decodes a message body as it arrives: `Content-Length`, chunked, or until the peer closes.
pub(crate) struct BodyReader<R> {
    reader: R,
    framing: Framing,
    chunk_left: u64,
    done: bool,
}

impl<R: BufRead> BodyReader<R> {
    fn new(reader: R, framing: Framing) -> Self {
        Self {
            reader,
            chunk_left: match framing {
                Framing::Length(n) => n,
                Framing::Chunked | Framing::UntilClose => 0,
            },
            done: framing == Framing::Length(0),
            framing,
        }
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        let mut budget = 0usize;
        let line = read_line_limited(&mut self.reader, 16 * 1024, &mut budget)
            .map_err(to_io)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let size_hex = line.split(';').next().unwrap_or("").trim();
        let size = u64::from_str_radix(size_hex, 16)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk size"))?;
        if size == 0 {
            read_headers(&mut self.reader, 16 * 1024, &mut budget).map_err(to_io)?;
            self.done = true;
        }
        self.chunk_left = size;
        Ok(())
    }

    fn end_chunk(&mut self) -> io::Result<()> {
        let mut crlf = [0u8; 2];
        self.reader.read_exact(&mut crlf)?;
        if crlf != *b"\r\n" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk missing trailing CRLF",
            ));
        }
        Ok(())
    }
}

impl<R: BufRead> io::Read for BodyReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.framing == Framing::UntilClose {
            return self.reader.read(buf);
        }
        if self.framing == Framing::Chunked && self.chunk_left == 0 {
            self.next_chunk()?;
            if self.done {
                return Ok(0);
            }
        }
        let want = buf
            .len()
            .min(usize::try_from(self.chunk_left).unwrap_or(usize::MAX));
        let n = self.reader.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.chunk_left -= n as u64;
        if self.chunk_left == 0 {
            match self.framing {
                Framing::Length(_) => self.done = true,
                Framing::Chunked => self.end_chunk()?,
                Framing::UntilClose => {}
            }
        }
        Ok(n)
    }
}

fn to_io(e: Error) -> io::Error {
    match e {
        Error::Io { source } => source,
        Error::ConnectionClosed => io::ErrorKind::UnexpectedEof.into(),
        other => io::Error::new(io::ErrorKind::InvalidData, other.to_string()),
    }
}

fn read_headers<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    total: &mut usize,
) -> Result<Headers, Error> {
    let mut headers = Headers::new();
    loop {
        let line = read_line_limited(reader, max_bytes, total)?.ok_or(Error::ConnectionClosed)?;
        if line.is_empty() {
            return Ok(headers);
        }
        if headers.len() >= MAX_HEADERS {
            return Err(Error::HeadersTooLarge);
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| Error::malformed("header missing `:`"))?;
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::malformed("empty header name"));
        }
        headers.append(name, value.trim());
    }
}

fn read_body<R: BufRead>(
    reader: &mut R,
    headers: &Headers,
    max_bytes: usize,
) -> Result<Vec<u8>, Error> {
    let is_chunked = headers
        .get_all("transfer-encoding")
        .any(|v| v.to_ascii_lowercase().contains("chunked"));
    if is_chunked {
        return read_chunked(reader, max_bytes);
    }
    if let Some(len_str) = headers.get("content-length") {
        let len = len_str
            .trim()
            .parse::<usize>()
            .map_err(|_| Error::malformed("invalid content-length"))?;
        if len > max_bytes {
            return Err(Error::BodyTooLarge);
        }
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                Error::ConnectionClosed
            } else {
                Error::Io { source: e }
            }
        })?;
        return Ok(buf);
    }
    Ok(Vec::new())
}

fn read_chunked<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut line_budget = 0usize;
    loop {
        let line = read_line_limited(reader, 16 * 1024, &mut line_budget)?
            .ok_or(Error::ConnectionClosed)?;
        let size_hex = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| Error::malformed("invalid chunk size"))?;
        if size == 0 {
            let _ = read_headers(reader, 16 * 1024, &mut line_budget)?;
            return Ok(out);
        }
        if out.len() + size > max_bytes {
            return Err(Error::BodyTooLarge);
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader.read_exact(&mut out[start..])?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
        if crlf != *b"\r\n" {
            return Err(Error::malformed("chunk missing trailing CRLF"));
        }
    }
}

fn read_line_limited<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    total: &mut usize,
) -> Result<Option<String>, Error> {
    let mut buf = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Io { source: e }),
        };
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(Error::ConnectionClosed);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if *total + take > max_bytes {
                return Err(Error::HeadersTooLarge);
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            *total += take;
            break;
        }
        let len = available.len();
        if *total + len > max_bytes {
            return Err(Error::HeadersTooLarge);
        }
        buf.extend_from_slice(available);
        reader.consume(len);
        *total += len;
    }
    if buf.ends_with(b"\n") {
        buf.pop();
    }
    if buf.ends_with(b"\r") {
        buf.pop();
    }
    Ok(Some(String::from_utf8(buf)?))
}

fn should_keep_alive(headers: &Headers, http10: bool) -> bool {
    let mut close = false;
    let mut keep = false;
    for val in headers.get_all("connection") {
        for token in val.split(',') {
            let t = token.trim();
            if t.eq_ignore_ascii_case("close") {
                close = true;
            } else if t.eq_ignore_ascii_case("keep-alive") {
                keep = true;
            }
        }
    }
    if close {
        false
    } else if http10 {
        keep
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use super::{Limits, open_response, read_body_limited, read_request, write_response};
    use crate::{Method, Response, Status};

    fn limits() -> Limits {
        Limits {
            max_header_bytes: 16 * 1024,
            max_body_bytes: 1024 * 1024,
        }
    }

    #[test]
    fn reads_chunked_request() {
        let raw = b"POST /upload HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let mut reader = BufReader::new(&raw[..]);
        let parsed = read_request(&mut reader, limits())
            .expect("parse")
            .expect("some");
        assert_eq!(parsed.request.method, Method::Post);
        assert_eq!(parsed.request.path, "/upload");
        assert_eq!(parsed.request.body, b"hello world");
        assert!(parsed.keep_alive);
    }

    #[test]
    fn roundtrips_response() {
        let resp = Response::text(Status::CREATED, "ok").header("x-id", "7");
        let mut wire = Vec::new();
        write_response(&mut wire, &resp, false, false).expect("write");
        let reader = BufReader::new(&wire[..]);
        let (status, headers, mut body) =
            open_response(reader, Method::Post, limits()).expect("read");
        let mut buf = Vec::new();
        read_body_limited(&mut body, &mut buf, 1024).expect("body");
        assert_eq!(status, Status::CREATED);
        assert_eq!(headers.get("x-id"), Some("7"));
        assert_eq!(buf, b"ok");
    }

    #[test]
    fn streams_chunked_response_piece_by_piece() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nx-trailer: 1\r\n\r\nleftover";
        let (_, _, mut body) =
            open_response(BufReader::new(&raw[..]), Method::Get, limits()).expect("head");
        let mut small = [0u8; 3];
        let n = std::io::Read::read(&mut body, &mut small).expect("read");
        assert_eq!(&small[..n], b"hel");
        let mut rest = Vec::new();
        read_body_limited(&mut body, &mut rest, 1024).expect("rest");
        assert_eq!(rest, b"lo world");
    }

    #[test]
    fn reads_until_close_without_length() {
        let raw = b"HTTP/1.1 200 OK\r\n\r\nall of it";
        let (_, _, mut body) =
            open_response(BufReader::new(&raw[..]), Method::Get, limits()).expect("head");
        let mut buf = Vec::new();
        read_body_limited(&mut body, &mut buf, 1024).expect("body");
        assert_eq!(buf, b"all of it");
    }

    #[test]
    fn limits_body_size() {
        let raw = b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n0123456789";
        let (_, _, mut body) =
            open_response(BufReader::new(&raw[..]), Method::Get, limits()).expect("head");
        let mut buf = Vec::new();
        assert!(matches!(
            read_body_limited(&mut body, &mut buf, 4),
            Err(crate::Error::BodyTooLarge)
        ));
    }

    #[test]
    fn truncated_length_body_is_connection_closed() {
        let raw = b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n0123";
        let (_, _, mut body) =
            open_response(BufReader::new(&raw[..]), Method::Get, limits()).expect("head");
        let mut buf = Vec::new();
        assert!(matches!(
            read_body_limited(&mut body, &mut buf, 1024),
            Err(crate::Error::ConnectionClosed)
        ));
    }
}
