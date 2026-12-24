//! RFC 9114 HTTP/3 framing and UDP-backed server/client loops over [`QuicConn`].

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::quic::{QuicConn, peek_header, varint_decode, varint_encode};
use crate::tls::{TlsClientConfig, TlsServerConfig};
use crate::{Error, Headers, Method, Request, Response, Router, Status, Url, Version, qpack};

const H3_FRAME_DATA: u64 = 0x00;
const H3_FRAME_HEADERS: u64 = 0x01;
const H3_FRAME_SETTINGS: u64 = 0x04;
const H3_STREAM_CONTROL: u64 = 0x00;

struct ServerEntry {
    quic: QuicConn,
    peer: SocketAddr,
    control_sent: bool,
    cids: Vec<Vec<u8>>,
}

pub(crate) fn bind_udp(addr: &str) -> Result<(UdpSocket, SocketAddr), Error> {
    let socket = UdpSocket::bind(addr)?;
    let local = socket.local_addr()?;
    socket.set_nonblocking(true)?;
    Ok((socket, local))
}

pub(crate) fn serve_loop(
    socket: UdpSocket,
    router: Arc<Router>,
    tls: TlsServerConfig,
    max_body_bytes: usize,
    stop: Arc<AtomicBool>,
) {
    let Ok(rustls_cfg) = tls.build_rustls(vec![b"h3".to_vec()]) else {
        return;
    };
    let mut conns: HashMap<u64, ServerEntry> = HashMap::new();
    let mut cid_map: HashMap<Vec<u8>, u64> = HashMap::new();
    let mut next_id = 1u64;
    let mut buf = [0u8; 65_535];

    while !stop.load(Ordering::Acquire) {
        let mut did_work = false;
        let now = Instant::now();

        loop {
            match socket.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    did_work = true;
                    let packet = &buf[..n];
                    let Ok(hdr) = peek_header(packet) else {
                        continue;
                    };
                    let conn_id = if let Some(&id) = cid_map.get(&hdr.dcid) {
                        id
                    } else if hdr.is_initial {
                        let Ok(quic) = QuicConn::new_server(
                            &hdr.dcid,
                            &hdr.scid,
                            Arc::clone(&rustls_cfg),
                            now,
                        ) else {
                            continue;
                        };
                        let id = next_id;
                        next_id += 1;
                        let scid = quic.scid().to_vec();
                        cid_map.insert(hdr.dcid.clone(), id);
                        cid_map.insert(scid.clone(), id);
                        conns.insert(
                            id,
                            ServerEntry {
                                quic,
                                peer,
                                control_sent: false,
                                cids: vec![hdr.dcid, scid],
                            },
                        );
                        id
                    } else {
                        continue;
                    };

                    if let Some(entry) = conns.get_mut(&conn_id) {
                        entry.peer = peer;
                        if entry.quic.receive(packet, now).is_err() {
                            entry.quic.close(0x0101);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        let now = Instant::now();
        let mut dead = Vec::new();
        for (&id, entry) in &mut conns {
            if entry.quic.is_established() && !entry.control_sent {
                entry.control_sent = true;
                entry.quic.stream_send(3, &encode_control_stream(), false);
            }

            let ready = entry.quic.take_completed_bidi_streams();
            for (stream_id, data) in ready {
                did_work = true;
                let resp = match decode_request(&data, entry.peer, max_body_bytes) {
                    Ok(req) => router.dispatch(req),
                    Err(err) => Response::text(Status::BAD_REQUEST, err.to_string()),
                };
                let wire = encode_response(&resp);
                entry.quic.stream_send(stream_id, &wire, true);
            }

            for dgram in entry.quic.poll_send(now) {
                did_work = true;
                let _ = socket.send_to(&dgram, entry.peer);
            }

            if entry.quic.is_closed() || entry.quic.is_timed_out(now) {
                dead.push(id);
            }
        }

        for id in dead {
            if let Some(entry) = conns.remove(&id) {
                for cid in entry.cids {
                    cid_map.remove(&cid);
                }
            }
        }

        if !did_work {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

pub(crate) fn send_request(
    url: &Url,
    req: &Request,
    tls: &TlsClientConfig,
    timeout: Duration,
    max_body_bytes: usize,
) -> Result<Response, Error> {
    let rustls_cfg = tls.build_rustls(vec![b"h3".to_vec()])?;
    let mut addrs = (url.host.as_str(), url.port).to_socket_addrs()?;
    let remote = addrs.next().ok_or_else(|| Error::Io {
        source: io::Error::new(
            io::ErrorKind::NotFound,
            format!("could not resolve `{}:{}`", url.host, url.port),
        ),
    })?;
    let bind_addr = if remote.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let socket = UdpSocket::bind(bind_addr)?;
    socket.connect(remote)?;
    socket.set_read_timeout(Some(Duration::from_millis(5)))?;

    let start = Instant::now();
    let deadline = start + timeout;
    let mut conn = QuicConn::new_client(&url.host, rustls_cfg, start)?;
    let mut req_stream: Option<u64> = None;
    let mut buf = [0u8; 65_535];

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(Error::Io {
                source: io::Error::new(io::ErrorKind::TimedOut, "http/3 request timed out"),
            });
        }

        if conn.is_established() && req_stream.is_none() {
            conn.stream_send(2, &encode_control_stream(), false);
            let sid = conn.open_bidi_stream();
            let wire = encode_request(url, req);
            conn.stream_send(sid, &wire, true);
            req_stream = Some(sid);
        }

        for dgram in conn.poll_send(now) {
            socket.send(&dgram)?;
        }

        match socket.recv(&mut buf) {
            Ok(n) => {
                conn.receive(&buf[..n], Instant::now())?;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(Error::Io { source: e }),
        }

        if let Some(sid) = req_stream
            && let Some(data) = conn.take_completed_stream(sid)
        {
            let resp = decode_response(&data, max_body_bytes)?;
            conn.close(0x0100);
            for dgram in conn.poll_send(Instant::now()) {
                let _ = socket.send(&dgram);
            }
            return Ok(resp);
        }

        if conn.is_closed() {
            return Err(Error::ConnectionClosed);
        }
    }
}

fn encode_control_stream() -> Vec<u8> {
    let mut out = Vec::with_capacity(4);
    varint_encode(&mut out, H3_STREAM_CONTROL);
    varint_encode(&mut out, H3_FRAME_SETTINGS);
    varint_encode(&mut out, 0);
    out
}

fn encode_frame(out: &mut Vec<u8>, frame_type: u64, payload: &[u8]) {
    varint_encode(out, frame_type);
    varint_encode(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

fn encode_request(url: &Url, req: &Request) -> Vec<u8> {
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
    let header_block = qpack::encode(pairs);
    let mut out = Vec::with_capacity(header_block.len() + req.body.len() + 16);
    encode_frame(&mut out, H3_FRAME_HEADERS, &header_block);
    if !req.body.is_empty() {
        encode_frame(&mut out, H3_FRAME_DATA, &req.body);
    }
    out
}

fn encode_response(resp: &Response) -> Vec<u8> {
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
    let header_block = qpack::encode(pairs);
    let mut out = Vec::with_capacity(header_block.len() + resp.body.len() + 16);
    encode_frame(&mut out, H3_FRAME_HEADERS, &header_block);
    if !resp.body.is_empty() {
        encode_frame(&mut out, H3_FRAME_DATA, &resp.body);
    }
    out
}

fn decode_request(
    mut data: &[u8],
    peer: SocketAddr,
    max_body_bytes: usize,
) -> Result<Request, Error> {
    let mut method: Option<Method> = None;
    let mut path: Option<String> = None;
    let mut authority: Option<String> = None;
    let mut headers = Headers::new();
    let mut body = Vec::new();
    let mut saw_headers = false;

    while !data.is_empty() {
        let (ftype, r) = varint_decode(data)?;
        let (len, r) = varint_decode(r)?;
        let len = len as usize;
        if r.len() < len {
            return Err(Error::quic("truncated HTTP/3 frame"));
        }
        let payload = &r[..len];
        data = &r[len..];

        match ftype {
            H3_FRAME_HEADERS if !saw_headers => {
                saw_headers = true;
                for (name, value) in qpack::decode(payload)? {
                    match name.as_str() {
                        ":method" => method = Some(Method::from_str(&value)?),
                        ":path" => path = Some(value),
                        ":authority" => authority = Some(value),
                        ":scheme" => {}
                        _ if name.starts_with(':') => {
                            return Err(Error::quic(format!("unknown pseudo-header `{name}`")));
                        }
                        _ => headers.append(name, value),
                    }
                }
            }
            H3_FRAME_DATA => {
                if body.len() + payload.len() > max_body_bytes {
                    return Err(Error::BodyTooLarge);
                }
                body.extend_from_slice(payload);
            }
            _ => {}
        }
    }

    let (Some(method), Some(path)) = (method, path) else {
        return Err(Error::quic("HTTP/3 request missing :method or :path"));
    };
    if let Some(auth) = authority
        && !headers.contains("host")
    {
        headers.set("host", auth);
    }
    let mut req = Request::new(method, path);
    req.version = Version::Http3;
    req.headers = headers;
    req.body = body;
    req.peer_addr = Some(peer);
    Ok(req)
}

fn decode_response(mut data: &[u8], max_body_bytes: usize) -> Result<Response, Error> {
    let mut status: Option<Status> = None;
    let mut headers = Headers::new();
    let mut body = Vec::new();
    let mut saw_headers = false;

    while !data.is_empty() {
        let (ftype, r) = varint_decode(data)?;
        let (len, r) = varint_decode(r)?;
        let len = len as usize;
        if r.len() < len {
            return Err(Error::quic("truncated HTTP/3 frame"));
        }
        let payload = &r[..len];
        data = &r[len..];

        match ftype {
            H3_FRAME_HEADERS if !saw_headers => {
                saw_headers = true;
                for (name, value) in qpack::decode(payload)? {
                    if name == ":status" {
                        let code = value
                            .parse::<u16>()
                            .map_err(|_| Error::quic(format!("invalid :status `{value}`")))?;
                        status = Some(Status(code));
                    } else if !name.starts_with(':') {
                        headers.append(name, value);
                    }
                }
            }
            H3_FRAME_DATA => {
                if body.len() + payload.len() > max_body_bytes {
                    return Err(Error::BodyTooLarge);
                }
                body.extend_from_slice(payload);
            }
            _ => {}
        }
    }

    let status = status.ok_or_else(|| Error::quic("HTTP/3 response missing :status"))?;
    Ok(Response {
        status,
        version: Version::Http3,
        headers,
        body,
    })
}
