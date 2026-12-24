//! RFC 9113 HTTP/2 framing, flow control, and server/client connection handlers.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use crate::server::Shared;
use crate::{Error, Headers, Method, Request, Response, Status, Url, Version, hpack};

pub(crate) const CLIENT_PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

const FRAME_DATA: u8 = 0x0;
const FRAME_HEADERS: u8 = 0x1;
const FRAME_PRIORITY: u8 = 0x2;
const FRAME_RST_STREAM: u8 = 0x3;
const FRAME_SETTINGS: u8 = 0x4;
const FRAME_PING: u8 = 0x6;
const FRAME_GOAWAY: u8 = 0x7;
const FRAME_WINDOW_UPDATE: u8 = 0x8;
const FRAME_CONTINUATION: u8 = 0x9;

const FLAG_END_STREAM: u8 = 0x1;
const FLAG_ACK: u8 = 0x1;
const FLAG_END_HEADERS: u8 = 0x4;
const FLAG_PADDED: u8 = 0x8;
const FLAG_PRIORITY: u8 = 0x20;

const SETTING_HEADER_TABLE_SIZE: u16 = 0x1;
const SETTING_MAX_FRAME_SIZE: u16 = 0x5;

const DEFAULT_MAX_FRAME_SIZE: usize = 16_384;
const MAX_FRAME_SIZE_LIMIT: usize = 16_777_215;

struct Frame {
    frame_type: u8,
    flags: u8,
    stream_id: u32,
    payload: Vec<u8>,
}

struct PendingStream {
    request: Option<Request>,
    header_block: Vec<u8>,
    headers_complete: bool,
    end_stream: bool,
}

impl PendingStream {
    fn new() -> Self {
        Self {
            request: None,
            header_block: Vec::new(),
            headers_complete: false,
            end_stream: false,
        }
    }
}

pub(crate) fn serve<R: Read, W: Write + Send + 'static>(
    mut reader: R,
    writer: W,
    peer: SocketAddr,
    shared: &Arc<Shared>,
) {
    let mut preface = [0u8; 24];
    if reader.read_exact(&mut preface).is_err() || &preface != CLIENT_PREFACE {
        return;
    }

    let writer = Arc::new(Mutex::new(writer));
    {
        let Ok(mut w) = writer.lock() else { return };
        if write_frame(&mut *w, FRAME_SETTINGS, 0, 0, &[]).is_err() || w.flush().is_err() {
            return;
        }
    }

    let mut decoder = hpack::Decoder::default();
    let mut streams: HashMap<u32, PendingStream> = HashMap::new();
    let peer_max_frame = Arc::new(Mutex::new(DEFAULT_MAX_FRAME_SIZE));
    let mut continuing_stream: Option<u32> = None;

    while let Ok(Some(frame)) = read_frame(&mut reader, DEFAULT_MAX_FRAME_SIZE) {
        if let Some(expected) = continuing_stream {
            if frame.frame_type != FRAME_CONTINUATION || frame.stream_id != expected {
                send_goaway(&writer, 0, 0x1);
                return;
            }
            let Some(pending) = streams.get_mut(&expected) else {
                send_goaway(&writer, 0, 0x1);
                return;
            };
            pending.header_block.extend_from_slice(&frame.payload);
            if pending.header_block.len() > shared.limits.max_header_bytes {
                send_rst(&writer, expected, 0x7);
                streams.remove(&expected);
                continuing_stream = None;
                continue;
            }
            if frame.flags & FLAG_END_HEADERS != 0 {
                continuing_stream = None;
                if !finalize_request_headers(pending, &mut decoder, peer) {
                    send_rst(&writer, expected, 0x1);
                    streams.remove(&expected);
                    continue;
                }
                if pending.end_stream
                    && let Some(req) = streams.remove(&expected).and_then(|s| s.request)
                {
                    dispatch_stream(expected, req, shared, &writer, &peer_max_frame);
                }
            }
            continue;
        }

        match frame.frame_type {
            FRAME_SETTINGS => {
                if frame.stream_id != 0 {
                    send_goaway(&writer, 0, 0x1);
                    return;
                }
                if frame.flags & FLAG_ACK != 0 {
                    continue;
                }
                if frame.payload.len() % 6 != 0 {
                    send_goaway(&writer, 0, 0x6);
                    return;
                }
                for chunk in frame.payload.as_chunks::<6>().0 {
                    let id = u16::from_be_bytes([chunk[0], chunk[1]]);
                    let val = u32::from_be_bytes([chunk[2], chunk[3], chunk[4], chunk[5]]);
                    match id {
                        SETTING_HEADER_TABLE_SIZE => {
                            decoder.set_allowed_max_size(val as usize);
                        }
                        SETTING_MAX_FRAME_SIZE => {
                            let clamped =
                                (val as usize).clamp(DEFAULT_MAX_FRAME_SIZE, MAX_FRAME_SIZE_LIMIT);
                            if let Ok(mut guard) = peer_max_frame.lock() {
                                *guard = clamped;
                            }
                        }
                        _ => {}
                    }
                }
                if let Ok(mut w) = writer.lock() {
                    let _ = write_frame(&mut *w, FRAME_SETTINGS, FLAG_ACK, 0, &[]);
                    let _ = w.flush();
                }
            }
            FRAME_PING => {
                if frame.stream_id != 0 || frame.payload.len() != 8 {
                    send_goaway(&writer, 0, 0x6);
                    return;
                }
                if frame.flags & FLAG_ACK == 0
                    && let Ok(mut w) = writer.lock()
                {
                    let _ = write_frame(&mut *w, FRAME_PING, FLAG_ACK, 0, &frame.payload);
                    let _ = w.flush();
                }
            }
            FRAME_HEADERS => {
                if frame.stream_id == 0 || frame.stream_id % 2 == 0 {
                    send_goaway(&writer, 0, 0x1);
                    return;
                }
                let Ok(fragment) = strip_headers_padding_and_priority(&frame.payload, frame.flags)
                else {
                    send_goaway(&writer, 0, 0x1);
                    return;
                };
                let pending = streams
                    .entry(frame.stream_id)
                    .or_insert_with(PendingStream::new);
                pending.header_block.extend_from_slice(fragment);
                if frame.flags & FLAG_END_STREAM != 0 {
                    pending.end_stream = true;
                }
                if pending.header_block.len() > shared.limits.max_header_bytes {
                    send_rst(&writer, frame.stream_id, 0x7);
                    streams.remove(&frame.stream_id);
                    continue;
                }
                if frame.flags & FLAG_END_HEADERS != 0 {
                    if !finalize_request_headers(pending, &mut decoder, peer) {
                        send_rst(&writer, frame.stream_id, 0x1);
                        streams.remove(&frame.stream_id);
                        continue;
                    }
                    if pending.end_stream
                        && let Some(req) = streams.remove(&frame.stream_id).and_then(|s| s.request)
                    {
                        dispatch_stream(frame.stream_id, req, shared, &writer, &peer_max_frame);
                    }
                } else {
                    continuing_stream = Some(frame.stream_id);
                }
            }
            FRAME_DATA => {
                if frame.stream_id == 0 {
                    send_goaway(&writer, 0, 0x1);
                    return;
                }
                let Ok(data) = strip_padding(&frame.payload, frame.flags) else {
                    send_goaway(&writer, 0, 0x1);
                    return;
                };
                let inc = frame.payload.len() as u32;
                if inc > 0
                    && let Ok(mut w) = writer.lock()
                {
                    let bytes = inc.to_be_bytes();
                    let _ = write_frame(&mut *w, FRAME_WINDOW_UPDATE, 0, 0, &bytes);
                    let _ = write_frame(&mut *w, FRAME_WINDOW_UPDATE, 0, frame.stream_id, &bytes);
                    let _ = w.flush();
                }
                let Some(pending) = streams.get_mut(&frame.stream_id) else {
                    continue;
                };
                if !pending.headers_complete {
                    send_rst(&writer, frame.stream_id, 0x1);
                    streams.remove(&frame.stream_id);
                    continue;
                }
                if let Some(req) = pending.request.as_mut() {
                    if req.body.len() + data.len() > shared.limits.max_body_bytes {
                        send_rst(&writer, frame.stream_id, 0x7);
                        streams.remove(&frame.stream_id);
                        continue;
                    }
                    req.body.extend_from_slice(data);
                }
                if frame.flags & FLAG_END_STREAM != 0
                    && let Some(req) = streams.remove(&frame.stream_id).and_then(|s| s.request)
                {
                    dispatch_stream(frame.stream_id, req, shared, &writer, &peer_max_frame);
                }
            }
            FRAME_RST_STREAM => {
                streams.remove(&frame.stream_id);
            }
            FRAME_GOAWAY => return,
            FRAME_WINDOW_UPDATE | FRAME_PRIORITY => {}
            _ => {}
        }
    }
}

fn dispatch_stream<W: Write + Send + 'static>(
    stream_id: u32,
    req: Request,
    shared: &Arc<Shared>,
    writer: &Arc<Mutex<W>>,
    peer_max_frame: &Arc<Mutex<usize>>,
) {
    let router = Arc::clone(&shared.router);
    let writer = Arc::clone(writer);
    let peer_max_frame = Arc::clone(peer_max_frame);
    let is_head = req.method == Method::Head;
    shared.pool.execute(move || {
        let resp = router.dispatch(req);
        let max_frame = peer_max_frame
            .lock()
            .map(|g| *g)
            .unwrap_or(DEFAULT_MAX_FRAME_SIZE);
        let Ok(mut w) = writer.lock() else { return };
        let _ = write_response(&mut *w, stream_id, &resp, max_frame, is_head);
        let _ = w.flush();
    });
}

fn finalize_request_headers(
    pending: &mut PendingStream,
    decoder: &mut hpack::Decoder,
    peer: SocketAddr,
) -> bool {
    let Ok(pairs) = decoder.decode(&pending.header_block) else {
        return false;
    };
    pending.header_block.clear();
    let mut method: Option<Method> = None;
    let mut path: Option<String> = None;
    let mut authority: Option<String> = None;
    let mut headers = Headers::new();
    let mut saw_regular = false;

    for (name, value) in pairs {
        if name.starts_with(':') {
            if saw_regular {
                return false;
            }
            match name.as_str() {
                ":method" => {
                    let Ok(m) = Method::from_str(&value) else {
                        return false;
                    };
                    method = Some(m);
                }
                ":path" => path = Some(value),
                ":authority" => authority = Some(value),
                ":scheme" => {}
                _ => return false,
            }
        } else {
            saw_regular = true;
            if name.bytes().any(|b| b.is_ascii_uppercase()) {
                return false;
            }
            headers.append(name, value);
        }
    }

    let (Some(method), Some(path)) = (method, path) else {
        return false;
    };
    if let Some(auth) = authority
        && !headers.contains("host")
    {
        headers.set("host", auth);
    }
    let mut req = Request::new(method, path);
    req.version = Version::Http2;
    req.headers = headers;
    req.peer_addr = Some(peer);
    pending.request = Some(req);
    pending.headers_complete = true;
    true
}

fn write_response<W: Write>(
    writer: &mut W,
    stream_id: u32,
    resp: &Response,
    max_frame: usize,
    head_only: bool,
) -> Result<(), Error> {
    let status_str = resp.status.code().to_string();
    let len_str = resp.body.len().to_string();
    let mut pairs: Vec<(&str, &str)> = Vec::with_capacity(resp.headers.len() + 2);
    pairs.push((":status", &status_str));
    let mut has_length = false;
    for (name, value) in resp.headers.iter() {
        if matches!(
            name,
            "connection" | "keep-alive" | "transfer-encoding" | "upgrade" | "proxy-connection"
        ) {
            continue;
        }
        if name == "content-length" {
            has_length = true;
        }
        pairs.push((name, value));
    }
    if !has_length {
        pairs.push(("content-length", &len_str));
    }
    let encoded = hpack::encode(pairs);
    let send_body = !head_only && !resp.body.is_empty();
    write_header_block(writer, stream_id, &encoded, max_frame, !send_body)?;
    if send_body {
        write_data_frames(writer, stream_id, &resp.body, max_frame)?;
    }
    Ok(())
}

/// Sends a single HTTP/2 request on `stream` (prior knowledge) and returns the response.
pub(crate) fn send_request<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    url: &Url,
    req: &Request,
    max_body_bytes: usize,
) -> Result<Response, Error> {
    writer.write_all(CLIENT_PREFACE)?;
    write_frame(&mut writer, FRAME_SETTINGS, 0, 0, &[])?;

    let authority = url.authority();
    let target = req.target();
    let len_str = req.body.len().to_string();
    let mut pairs: Vec<(&str, &str)> = Vec::with_capacity(req.headers.len() + 5);
    pairs.push((":method", req.method.as_str()));
    pairs.push((":scheme", &url.scheme));
    pairs.push((":authority", &authority));
    pairs.push((":path", &target));
    let mut has_length = false;
    for (name, value) in req.headers.iter() {
        if matches!(
            name,
            "host"
                | "connection"
                | "keep-alive"
                | "transfer-encoding"
                | "upgrade"
                | "proxy-connection"
        ) {
            continue;
        }
        if name == "content-length" {
            has_length = true;
        }
        pairs.push((name, value));
    }
    if !has_length && !req.body.is_empty() {
        pairs.push(("content-length", &len_str));
    }

    let encoded = hpack::encode(pairs);
    let has_body = !req.body.is_empty();
    let stream_id = 1u32;
    write_header_block(
        &mut writer,
        stream_id,
        &encoded,
        DEFAULT_MAX_FRAME_SIZE,
        !has_body,
    )?;
    if has_body {
        write_data_frames(&mut writer, stream_id, &req.body, DEFAULT_MAX_FRAME_SIZE)?;
    }
    writer.flush()?;

    let mut decoder = hpack::Decoder::default();
    let mut header_block = Vec::new();
    let mut status: Option<Status> = None;
    let mut headers = Headers::new();
    let mut body = Vec::new();
    let mut end_stream = false;

    while !end_stream {
        let frame =
            read_frame(&mut reader, DEFAULT_MAX_FRAME_SIZE)?.ok_or(Error::ConnectionClosed)?;
        match frame.frame_type {
            FRAME_SETTINGS => {
                if frame.flags & FLAG_ACK == 0 {
                    for chunk in frame.payload.as_chunks::<6>().0 {
                        let id = u16::from_be_bytes([chunk[0], chunk[1]]);
                        let val = u32::from_be_bytes([chunk[2], chunk[3], chunk[4], chunk[5]]);
                        if id == SETTING_HEADER_TABLE_SIZE {
                            decoder.set_allowed_max_size(val as usize);
                        }
                    }
                    write_frame(&mut writer, FRAME_SETTINGS, FLAG_ACK, 0, &[])?;
                    writer.flush()?;
                }
            }
            FRAME_PING => {
                if frame.flags & FLAG_ACK == 0 && frame.payload.len() == 8 {
                    write_frame(&mut writer, FRAME_PING, FLAG_ACK, 0, &frame.payload)?;
                    writer.flush()?;
                }
            }
            FRAME_GOAWAY => {
                let code = if frame.payload.len() >= 8 {
                    u32::from_be_bytes([
                        frame.payload[4],
                        frame.payload[5],
                        frame.payload[6],
                        frame.payload[7],
                    ])
                } else {
                    0
                };
                return Err(Error::GoAway { code });
            }
            FRAME_RST_STREAM if frame.stream_id == stream_id => {
                let code = if frame.payload.len() >= 4 {
                    u32::from_be_bytes([
                        frame.payload[0],
                        frame.payload[1],
                        frame.payload[2],
                        frame.payload[3],
                    ])
                } else {
                    0
                };
                return Err(Error::StreamReset { code });
            }
            FRAME_HEADERS | FRAME_CONTINUATION if frame.stream_id == stream_id => {
                let fragment = if frame.frame_type == FRAME_HEADERS {
                    strip_headers_padding_and_priority(&frame.payload, frame.flags)?
                } else {
                    &frame.payload
                };
                header_block.extend_from_slice(fragment);
                if frame.frame_type == FRAME_HEADERS && frame.flags & FLAG_END_STREAM != 0 {
                    end_stream = true;
                }
                if frame.flags & FLAG_END_HEADERS != 0 {
                    let decoded = decoder.decode(&header_block)?;
                    header_block.clear();
                    for (name, value) in decoded {
                        if name == ":status" {
                            let code = value.parse::<u16>().map_err(|_| {
                                Error::malformed(format!("invalid :status `{value}`"))
                            })?;
                            status = Some(Status(code));
                        } else if !name.starts_with(':') {
                            headers.append(name, value);
                        }
                    }
                }
            }
            FRAME_DATA if frame.stream_id == stream_id => {
                let data = strip_padding(&frame.payload, frame.flags)?;
                if body.len() + data.len() > max_body_bytes {
                    return Err(Error::BodyTooLarge);
                }
                body.extend_from_slice(data);
                let inc = frame.payload.len() as u32;
                if inc > 0 {
                    let bytes = inc.to_be_bytes();
                    write_frame(&mut writer, FRAME_WINDOW_UPDATE, 0, 0, &bytes)?;
                    write_frame(&mut writer, FRAME_WINDOW_UPDATE, 0, stream_id, &bytes)?;
                    writer.flush()?;
                }
                if frame.flags & FLAG_END_STREAM != 0 {
                    end_stream = true;
                }
            }
            _ => {}
        }
    }

    let status = status.ok_or_else(|| Error::malformed("http/2 response missing :status"))?;
    Ok(Response {
        status,
        version: Version::Http2,
        headers,
        body,
    })
}

fn write_header_block<W: Write>(
    writer: &mut W,
    stream_id: u32,
    block: &[u8],
    max_frame: usize,
    end_stream: bool,
) -> Result<(), Error> {
    if block.len() <= max_frame {
        let mut flags = FLAG_END_HEADERS;
        if end_stream {
            flags |= FLAG_END_STREAM;
        }
        return write_frame(writer, FRAME_HEADERS, flags, stream_id, block);
    }
    let chunks: Vec<&[u8]> = block.chunks(max_frame).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_first = idx == 0;
        let is_last = idx + 1 == chunks.len();
        let frame_type = if is_first {
            FRAME_HEADERS
        } else {
            FRAME_CONTINUATION
        };
        let mut flags = 0u8;
        if is_first && end_stream {
            flags |= FLAG_END_STREAM;
        }
        if is_last {
            flags |= FLAG_END_HEADERS;
        }
        write_frame(writer, frame_type, flags, stream_id, chunk)?;
    }
    Ok(())
}

fn write_data_frames<W: Write>(
    writer: &mut W,
    stream_id: u32,
    body: &[u8],
    max_frame: usize,
) -> Result<(), Error> {
    let chunks: Vec<&[u8]> = body.chunks(max_frame).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let flags = if idx + 1 == chunks.len() {
            FLAG_END_STREAM
        } else {
            0
        };
        write_frame(writer, FRAME_DATA, flags, stream_id, chunk)?;
    }
    Ok(())
}

fn read_frame<R: Read>(reader: &mut R, max_frame_size: usize) -> Result<Option<Frame>, Error> {
    let mut header = [0u8; 9];
    let mut read = 0;
    while read < 9 {
        match reader.read(&mut header[read..]) {
            Ok(0) => {
                if read == 0 {
                    return Ok(None);
                }
                return Err(Error::ConnectionClosed);
            }
            Ok(n) => read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Io { source: e }),
        }
    }
    let len = ((header[0] as usize) << 16) | ((header[1] as usize) << 8) | (header[2] as usize);
    if len > max_frame_size {
        return Err(Error::malformed("http/2 frame exceeds max size"));
    }
    let frame_type = header[3];
    let flags = header[4];
    let stream_id = u32::from_be_bytes([header[5], header[6], header[7], header[8]]) & 0x7fff_ffff;
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(Frame {
        frame_type,
        flags,
        stream_id,
        payload,
    }))
}

fn write_frame<W: Write>(
    writer: &mut W,
    frame_type: u8,
    flags: u8,
    stream_id: u32,
    payload: &[u8],
) -> Result<(), Error> {
    let len = payload.len();
    let sid = (stream_id & 0x7fff_ffff).to_be_bytes();
    let header = [
        ((len >> 16) & 0xff) as u8,
        ((len >> 8) & 0xff) as u8,
        (len & 0xff) as u8,
        frame_type,
        flags,
        sid[0],
        sid[1],
        sid[2],
        sid[3],
    ];
    writer.write_all(&header)?;
    if !payload.is_empty() {
        writer.write_all(payload)?;
    }
    Ok(())
}

fn strip_padding(payload: &[u8], flags: u8) -> Result<&[u8], Error> {
    if flags & FLAG_PADDED == 0 {
        return Ok(payload);
    }
    let (&pad_len, rest) = payload
        .split_first()
        .ok_or_else(|| Error::malformed("padded frame missing length"))?;
    let pad = pad_len as usize;
    if pad > rest.len() {
        return Err(Error::malformed("padding exceeds frame payload"));
    }
    Ok(&rest[..rest.len() - pad])
}

fn strip_headers_padding_and_priority(payload: &[u8], flags: u8) -> Result<&[u8], Error> {
    let rest = strip_padding(payload, flags)?;
    if flags & FLAG_PRIORITY != 0 {
        if rest.len() < 5 {
            return Err(Error::malformed("priority header frame too short"));
        }
        Ok(&rest[5..])
    } else {
        Ok(rest)
    }
}

fn send_rst<W: Write>(writer: &Arc<Mutex<W>>, stream_id: u32, code: u32) {
    if let Ok(mut w) = writer.lock() {
        let _ = write_frame(&mut *w, FRAME_RST_STREAM, 0, stream_id, &code.to_be_bytes());
        let _ = w.flush();
    }
}

fn send_goaway<W: Write>(writer: &Arc<Mutex<W>>, last_stream_id: u32, code: u32) {
    let mut payload = [0u8; 8];
    payload[..4].copy_from_slice(&(last_stream_id & 0x7fff_ffff).to_be_bytes());
    payload[4..].copy_from_slice(&code.to_be_bytes());
    if let Ok(mut w) = writer.lock() {
        let _ = write_frame(&mut *w, FRAME_GOAWAY, 0, 0, &payload);
        let _ = w.flush();
    }
}
