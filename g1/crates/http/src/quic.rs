//! Sans-IO RFC 9000 / RFC 9001 QUIC v1 transport powered by `rustls::quic`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use g1_core::Rng;
use rustls::quic::{
    ClientConnection, Connection, KeyChange, Keys, ServerConnection, Space, Version,
};
use rustls::{ClientConfig, ServerConfig, Side};
use rustls_pki_types::ServerName;

use crate::{Error, tls};

pub(crate) const QUIC_VERSION_1: u32 = 0x0000_0001;
pub(crate) const CID_LEN: usize = 8;

const SPACE_INITIAL: usize = 0;
const SPACE_HANDSHAKE: usize = 1;
const SPACE_APP: usize = 2;

const MAX_PACKET_PAYLOAD: usize = 1100;
const MIN_INITIAL_DATAGRAM: usize = 1200;
const RETRANSMIT_TIMEOUT: Duration = Duration::from_millis(150);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

const FRAME_PADDING: u64 = 0x00;
const FRAME_PING: u64 = 0x01;
const FRAME_ACK: u64 = 0x02;
const FRAME_ACK_ECN: u64 = 0x03;
const FRAME_CRYPTO: u64 = 0x06;
const FRAME_STREAM_MIN: u64 = 0x08;
const FRAME_STREAM_MAX: u64 = 0x0f;
const FRAME_MAX_DATA: u64 = 0x10;
const FRAME_MAX_STREAM_DATA: u64 = 0x11;
const FRAME_CONNECTION_CLOSE_QUIC: u64 = 0x1c;
const FRAME_CONNECTION_CLOSE_APP: u64 = 0x1d;
const FRAME_HANDSHAKE_DONE: u64 = 0x1e;

pub(crate) fn varint_encode(out: &mut Vec<u8>, v: u64) {
    if v < (1 << 6) {
        out.push(v as u8);
    } else if v < (1 << 14) {
        let bytes = ((v as u16) | (0b01 << 14)).to_be_bytes();
        out.extend_from_slice(&bytes);
    } else if v < (1 << 30) {
        let bytes = ((v as u32) | (0b10 << 30)).to_be_bytes();
        out.extend_from_slice(&bytes);
    } else {
        let bytes = (v | (0b11 << 62)).to_be_bytes();
        out.extend_from_slice(&bytes);
    }
}

pub(crate) fn varint_decode(input: &[u8]) -> Result<(u64, &[u8]), Error> {
    let &first = input
        .first()
        .ok_or_else(|| Error::quic("truncated varint"))?;
    let prefix = first >> 6;
    let len = 1usize << prefix;
    if input.len() < len {
        return Err(Error::quic("truncated varint"));
    }
    let mut val = u64::from(first & 0x3f);
    for &b in &input[1..len] {
        val = (val << 8) | u64::from(b);
    }
    Ok((val, &input[len..]))
}

fn random_cid() -> Vec<u8> {
    let mut rng = Rng::from_entropy();
    rng.u64().to_be_bytes().to_vec()
}

fn encode_transport_params(is_server: bool, original_dcid: &[u8], initial_scid: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    if is_server {
        push_tp_bytes(&mut out, 0x00, original_dcid);
    }
    push_tp_varint(&mut out, 0x01, 30_000);
    push_tp_varint(&mut out, 0x03, 1452);
    push_tp_varint(&mut out, 0x04, 16 * 1024 * 1024);
    push_tp_varint(&mut out, 0x05, 4 * 1024 * 1024);
    push_tp_varint(&mut out, 0x06, 4 * 1024 * 1024);
    push_tp_varint(&mut out, 0x07, 1024 * 1024);
    push_tp_varint(&mut out, 0x08, 128);
    push_tp_varint(&mut out, 0x09, 16);
    push_tp_bytes(&mut out, 0x0f, initial_scid);
    out
}

fn push_tp_bytes(out: &mut Vec<u8>, id: u64, data: &[u8]) {
    varint_encode(out, id);
    varint_encode(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn push_tp_varint(out: &mut Vec<u8>, id: u64, value: u64) {
    let mut buf = Vec::with_capacity(8);
    varint_encode(&mut buf, value);
    push_tp_bytes(out, id, &buf);
}

/// Ordered byte-stream reassembly buffer for QUIC `CRYPTO` and `STREAM` frames.
#[derive(Default)]
struct ReassemblyBuf {
    next_offset: u64,
    chunks: BTreeMap<u64, Vec<u8>>,
}

impl ReassemblyBuf {
    fn insert(&mut self, offset: u64, data: &[u8]) {
        let end = offset.saturating_add(data.len() as u64);
        if end <= self.next_offset || data.is_empty() {
            return;
        }
        let (adj_off, slice) = if offset < self.next_offset {
            let skip = (self.next_offset - offset) as usize;
            (self.next_offset, &data[skip..])
        } else {
            (offset, data)
        };
        let entry = self.chunks.entry(adj_off).or_default();
        if slice.len() > entry.len() {
            entry.clear();
            entry.extend_from_slice(slice);
        }
    }

    fn drain_contiguous(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some((&off, _)) = self.chunks.first_key_value() {
            if off > self.next_offset {
                break;
            }
            let Some((_, data)) = self.chunks.pop_first() else {
                break;
            };
            let end = off + data.len() as u64;
            if end <= self.next_offset {
                continue;
            }
            let skip = (self.next_offset - off) as usize;
            out.extend_from_slice(&data[skip..]);
            self.next_offset = end;
        }
        out
    }
}

struct SentPacket {
    pn: u64,
    sent_at: Instant,
    frames: Vec<u8>,
}

#[derive(Default)]
struct PacketSpace {
    keys: Option<Keys>,
    next_pn: u64,
    largest_recv_pn: Option<u64>,
    recv_pns: BTreeSet<u64>,
    need_ack: bool,
    crypto_recv: ReassemblyBuf,
    crypto_send_offset: u64,
    pending_crypto: Vec<(u64, Vec<u8>)>,
    sent: Vec<SentPacket>,
}

impl PacketSpace {
    fn on_ack(&mut self, largest_acked: u64, first_range: u64, extra_ranges: &[(u64, u64)]) {
        self.sent.retain(|pkt| {
            if pkt.pn > largest_acked {
                return true;
            }
            let mut end = largest_acked;
            let mut start = end.saturating_sub(first_range);
            if pkt.pn >= start && pkt.pn <= end {
                return false;
            }
            for &(gap, range) in extra_ranges {
                let Some(next_end) = start.checked_sub(gap + 2) else {
                    break;
                };
                end = next_end;
                start = end.saturating_sub(range);
                if pkt.pn >= start && pkt.pn <= end {
                    return false;
                }
            }
            true
        });
    }
}

#[derive(Default)]
struct QuicStream {
    recv: ReassemblyBuf,
    recv_buf: Vec<u8>,
    fin_offset: Option<u64>,
    fin_delivered: bool,
    send_buf: Vec<u8>,
    send_offset: u64,
    send_fin: bool,
    send_fin_sent: bool,
}

impl QuicStream {
    fn is_recv_complete(&self) -> bool {
        self.fin_offset
            .is_some_and(|fin| self.recv.next_offset >= fin)
    }

    fn has_pending_send(&self) -> bool {
        !self.send_buf.is_empty() || (self.send_fin && !self.send_fin_sent)
    }
}

/// Extracted header fields from the first packet in an incoming UDP datagram.
pub(crate) struct DatagramHeader {
    pub(crate) is_initial: bool,
    pub(crate) dcid: Vec<u8>,
    pub(crate) scid: Vec<u8>,
}

pub(crate) fn peek_header(datagram: &[u8]) -> Result<DatagramHeader, Error> {
    let &first = datagram
        .first()
        .ok_or_else(|| Error::quic("empty datagram"))?;
    if first & 0x80 != 0 {
        if datagram.len() < 7 {
            return Err(Error::quic("truncated long header"));
        }
        let pkt_type = (first & 0x30) >> 4;
        let dcid_len = datagram[5] as usize;
        if datagram.len() < 6 + dcid_len + 1 {
            return Err(Error::quic("truncated dcid"));
        }
        let dcid = datagram[6..6 + dcid_len].to_vec();
        let scid_len = datagram[6 + dcid_len] as usize;
        if datagram.len() < 7 + dcid_len + scid_len {
            return Err(Error::quic("truncated scid"));
        }
        let scid = datagram[7 + dcid_len..7 + dcid_len + scid_len].to_vec();
        Ok(DatagramHeader {
            is_initial: pkt_type == 0,
            dcid,
            scid,
        })
    } else {
        if datagram.len() < 1 + CID_LEN {
            return Err(Error::quic("truncated short header"));
        }
        Ok(DatagramHeader {
            is_initial: false,
            dcid: datagram[1..1 + CID_LEN].to_vec(),
            scid: Vec::new(),
        })
    }
}

pub(crate) struct QuicConn {
    is_server: bool,
    scid: Vec<u8>,
    dcid: Vec<u8>,
    tls: Connection,
    spaces: [PacketSpace; 3],
    write_space: usize,
    handshake_done_sent: bool,
    handshake_done_pending: bool,
    streams: HashMap<u64, QuicStream>,
    next_client_bidi: u64,
    closed: bool,
    close_code: Option<u64>,
    last_activity: Instant,
}

impl QuicConn {
    pub(crate) fn new_client(
        host: &str,
        cfg: Arc<ClientConfig>,
        now: Instant,
    ) -> Result<Self, Error> {
        let scid = random_cid();
        let initial_dcid = random_cid();
        let params = encode_transport_params(false, &initial_dcid, &scid);
        let server_name = ServerName::try_from(host.to_string())
            .map_err(|e| Error::tls(format!("invalid server name `{host}`: {e}")))?;
        let tls_conn = ClientConnection::new_with_alpn(
            cfg,
            Version::V1,
            server_name,
            params,
            vec![b"h3".to_vec()],
        )
        .map_err(|e| Error::tls(e.to_string()))?;

        let suite = tls::initial_suite()?;
        let mut spaces: [PacketSpace; 3] = Default::default();
        spaces[SPACE_INITIAL].keys = Some(suite.keys(&initial_dcid, Side::Client, Version::V1));

        let mut conn = Self {
            is_server: false,
            scid,
            dcid: initial_dcid,
            tls: Connection::Client(tls_conn),
            spaces,
            write_space: SPACE_INITIAL,
            handshake_done_sent: false,
            handshake_done_pending: false,
            streams: HashMap::new(),
            next_client_bidi: 0,
            closed: false,
            close_code: None,
            last_activity: now,
        };
        conn.drain_tls_write();
        Ok(conn)
    }

    pub(crate) fn new_server(
        client_initial_dcid: &[u8],
        client_scid: &[u8],
        cfg: Arc<ServerConfig>,
        now: Instant,
    ) -> Result<Self, Error> {
        let scid = random_cid();
        let params = encode_transport_params(true, client_initial_dcid, &scid);
        let tls_conn = ServerConnection::new(cfg, Version::V1, params)
            .map_err(|e| Error::tls(e.to_string()))?;

        let suite = tls::initial_suite()?;
        let mut spaces: [PacketSpace; 3] = Default::default();
        spaces[SPACE_INITIAL].keys =
            Some(suite.keys(client_initial_dcid, Side::Server, Version::V1));

        Ok(Self {
            is_server: true,
            scid,
            dcid: client_scid.to_vec(),
            tls: Connection::Server(tls_conn),
            spaces,
            write_space: SPACE_INITIAL,
            handshake_done_sent: false,
            handshake_done_pending: false,
            streams: HashMap::new(),
            next_client_bidi: 0,
            closed: false,
            close_code: None,
            last_activity: now,
        })
    }

    pub(crate) fn scid(&self) -> &[u8] {
        &self.scid
    }

    pub(crate) fn is_established(&self) -> bool {
        !self.tls.is_handshaking() && self.spaces[SPACE_APP].keys.is_some()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn is_timed_out(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_activity) > IDLE_TIMEOUT
    }

    pub(crate) fn open_bidi_stream(&mut self) -> u64 {
        let id = self.next_client_bidi;
        self.next_client_bidi += 4;
        self.streams.entry(id).or_default();
        id
    }

    pub(crate) fn stream_send(&mut self, stream_id: u64, data: &[u8], fin: bool) {
        let stream = self.streams.entry(stream_id).or_default();
        stream.send_buf.extend_from_slice(data);
        if fin {
            stream.send_fin = true;
        }
    }

    pub(crate) fn take_completed_stream(&mut self, stream_id: u64) -> Option<Vec<u8>> {
        let stream = self.streams.get_mut(&stream_id)?;
        if stream.is_recv_complete() && !stream.fin_delivered {
            stream.fin_delivered = true;
            return Some(std::mem::take(&mut stream.recv_buf));
        }
        None
    }

    pub(crate) fn take_completed_bidi_streams(&mut self) -> Vec<(u64, Vec<u8>)> {
        let mut ready = Vec::new();
        for (&id, stream) in &mut self.streams {
            if id % 4 == 0 && stream.is_recv_complete() && !stream.fin_delivered {
                stream.fin_delivered = true;
                ready.push((id, std::mem::take(&mut stream.recv_buf)));
            }
        }
        ready
    }

    pub(crate) fn close(&mut self, code: u64) {
        self.closed = true;
        self.close_code = Some(code);
    }

    pub(crate) fn receive(&mut self, datagram: &[u8], now: Instant) -> Result<(), Error> {
        if self.closed {
            return Ok(());
        }
        self.last_activity = now;
        let mut rest = datagram;
        while !rest.is_empty() {
            let first = rest[0];
            if first & 0x80 != 0 {
                let consumed = self.receive_long(rest)?;
                if consumed == 0 {
                    break;
                }
                rest = &rest[consumed..];
            } else {
                self.receive_short(rest)?;
                break;
            }
        }
        self.drain_tls_write();
        if self.is_server
            && !self.tls.is_handshaking()
            && !self.handshake_done_sent
            && self.spaces[SPACE_APP].keys.is_some()
        {
            self.handshake_done_sent = true;
            self.handshake_done_pending = true;
        }
        Ok(())
    }

    fn receive_long(&mut self, buf: &[u8]) -> Result<usize, Error> {
        if buf.len() < 7 {
            return Ok(0);
        }
        let first = buf[0];
        let pkt_type = (first & 0x30) >> 4;
        let version = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]);
        if version != QUIC_VERSION_1 {
            return Err(Error::quic("unsupported quic version"));
        }
        let dcid_len = buf[5] as usize;
        if buf.len() < 7 + dcid_len {
            return Ok(0);
        }
        let scid_off = 7 + dcid_len;
        let scid_len = buf[6 + dcid_len] as usize;
        if buf.len() < scid_off + scid_len {
            return Ok(0);
        }
        let scid = &buf[scid_off..scid_off + scid_len];
        let mut pos = scid_off + scid_len;

        let space_idx = match pkt_type {
            0 => {
                let (token_len, after_tok) = varint_decode(&buf[pos..])?;
                let consumed = buf[pos..].len() - after_tok.len();
                pos += consumed;
                let tlen = token_len as usize;
                if buf.len() < pos + tlen {
                    return Ok(0);
                }
                pos += tlen;
                SPACE_INITIAL
            }
            2 => SPACE_HANDSHAKE,
            _ => return Err(Error::quic("unsupported long header packet type")),
        };

        let (payload_len, after_len) = varint_decode(&buf[pos..])?;
        let pn_offset = buf.len() - after_len.len();
        let plen = payload_len as usize;
        let total = pn_offset + plen;
        if buf.len() < total {
            return Ok(0);
        }

        if let Some((pn, plaintext)) = self.decrypt_packet(space_idx, &buf[..total], pn_offset)? {
            if !self.is_server && space_idx == SPACE_INITIAL && !scid.is_empty() {
                self.dcid = scid.to_vec();
            }
            self.process_frames(space_idx, pn, &plaintext)?;
        }
        Ok(total)
    }

    fn receive_short(&mut self, buf: &[u8]) -> Result<(), Error> {
        let pn_offset = 1 + CID_LEN;
        if buf.len() <= pn_offset {
            return Ok(());
        }
        if let Some((pn, plaintext)) = self.decrypt_packet(SPACE_APP, buf, pn_offset)? {
            self.process_frames(SPACE_APP, pn, &plaintext)?;
        }
        Ok(())
    }

    fn decrypt_packet(
        &self,
        space_idx: usize,
        raw: &[u8],
        pn_offset: usize,
    ) -> Result<Option<(u64, Vec<u8>)>, Error> {
        let Some(keys) = self.spaces[space_idx].keys.as_ref() else {
            return Ok(None);
        };
        let sample_len = keys.remote.header.sample_len();
        if raw.len() < pn_offset + 4 + sample_len {
            return Ok(None);
        }
        let sample = &raw[pn_offset + 4..pn_offset + 4 + sample_len];
        let mut first = raw[0];
        let mut pn_bytes = [0u8; 4];
        pn_bytes.copy_from_slice(&raw[pn_offset..pn_offset + 4]);
        if keys
            .remote
            .header
            .decrypt_in_place(sample, &mut first, &mut pn_bytes)
            .is_err()
        {
            return Ok(None);
        }
        let pn_len = ((first & 0x03) as usize) + 1;
        let mut trunc_pn = 0u64;
        for &b in &pn_bytes[..pn_len] {
            trunc_pn = (trunc_pn << 8) | u64::from(b);
        }
        let largest = self.spaces[space_idx].largest_recv_pn;
        let pn = decode_packet_number(largest, trunc_pn, (pn_len * 8) as u32);

        let mut header = raw[..pn_offset + pn_len].to_vec();
        header[0] = first;
        header[pn_offset..pn_offset + pn_len].copy_from_slice(&pn_bytes[..pn_len]);

        let mut payload = raw[pn_offset + pn_len..].to_vec();
        let Ok(plaintext) = keys
            .remote
            .packet
            .decrypt_in_place(pn, &header, &mut payload)
        else {
            return Ok(None);
        };
        Ok(Some((pn, plaintext.to_vec())))
    }

    fn process_frames(&mut self, space_idx: usize, pn: u64, mut data: &[u8]) -> Result<(), Error> {
        let space = &mut self.spaces[space_idx];
        space.largest_recv_pn = Some(space.largest_recv_pn.map_or(pn, |prev| prev.max(pn)));
        space.recv_pns.insert(pn);
        let mut ack_eliciting = false;
        let mut saw_crypto = false;

        while !data.is_empty() {
            let (frame_type, rest) = varint_decode(data)?;
            data = rest;
            match frame_type {
                FRAME_PADDING => {}
                FRAME_PING => {
                    ack_eliciting = true;
                }
                FRAME_ACK | FRAME_ACK_ECN => {
                    let (largest, r) = varint_decode(data)?;
                    let (_delay, r) = varint_decode(r)?;
                    let (range_count, r) = varint_decode(r)?;
                    let (first_range, mut r) = varint_decode(r)?;
                    let mut extra = Vec::new();
                    for _ in 0..range_count {
                        let (gap, r2) = varint_decode(r)?;
                        let (range, r3) = varint_decode(r2)?;
                        extra.push((gap, range));
                        r = r3;
                    }
                    if frame_type == FRAME_ACK_ECN {
                        let (_, r) = varint_decode(r)?;
                        let (_, r) = varint_decode(r)?;
                        let (_, r) = varint_decode(r)?;
                        data = r;
                    } else {
                        data = r;
                    }
                    self.spaces[space_idx].on_ack(largest, first_range, &extra);
                }
                FRAME_CRYPTO => {
                    ack_eliciting = true;
                    let (offset, r) = varint_decode(data)?;
                    let (len, r) = varint_decode(r)?;
                    let len = len as usize;
                    if r.len() < len {
                        return Err(Error::quic("truncated CRYPTO frame"));
                    }
                    self.spaces[space_idx].crypto_recv.insert(offset, &r[..len]);
                    data = &r[len..];
                    saw_crypto = true;
                }
                FRAME_STREAM_MIN..=FRAME_STREAM_MAX => {
                    ack_eliciting = true;
                    let has_off = frame_type & 0x04 != 0;
                    let has_len = frame_type & 0x02 != 0;
                    let fin = frame_type & 0x01 != 0;
                    let (stream_id, mut r) = varint_decode(data)?;
                    let offset = if has_off {
                        let (off, r2) = varint_decode(r)?;
                        r = r2;
                        off
                    } else {
                        0
                    };
                    let slice = if has_len {
                        let (len, r2) = varint_decode(r)?;
                        let len = len as usize;
                        if r2.len() < len {
                            return Err(Error::quic("truncated STREAM frame"));
                        }
                        data = &r2[len..];
                        &r2[..len]
                    } else {
                        data = &[];
                        r
                    };
                    let stream = self.streams.entry(stream_id).or_default();
                    stream.recv.insert(offset, slice);
                    let chunk = stream.recv.drain_contiguous();
                    stream.recv_buf.extend_from_slice(&chunk);
                    if fin {
                        stream.fin_offset = Some(offset + slice.len() as u64);
                    }
                }
                FRAME_MAX_DATA => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    data = r;
                }
                FRAME_MAX_STREAM_DATA => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    let (_, r) = varint_decode(r)?;
                    data = r;
                }
                0x12..=0x13 => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    data = r;
                }
                0x14 => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    data = r;
                }
                0x15 => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    let (_, r) = varint_decode(r)?;
                    data = r;
                }
                0x16..=0x17 => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    data = r;
                }
                0x18 => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    let (_, r) = varint_decode(r)?;
                    let cid_len =
                        *r.first().ok_or_else(|| Error::quic("truncated NEW_CID"))? as usize;
                    if r.len() < 1 + cid_len + 16 {
                        return Err(Error::quic("truncated NEW_CID"));
                    }
                    data = &r[1 + cid_len + 16..];
                }
                0x19 => {
                    ack_eliciting = true;
                    let (_, r) = varint_decode(data)?;
                    data = r;
                }
                0x1a..=0x1b => {
                    ack_eliciting = true;
                    if data.len() < 8 {
                        return Err(Error::quic("truncated PATH frame"));
                    }
                    data = &data[8..];
                }
                FRAME_CONNECTION_CLOSE_QUIC | FRAME_CONNECTION_CLOSE_APP => {
                    self.closed = true;
                    return Ok(());
                }
                FRAME_HANDSHAKE_DONE => {
                    ack_eliciting = true;
                }
                _ => {
                    return Err(Error::quic(format!(
                        "unsupported QUIC frame type 0x{frame_type:x}"
                    )));
                }
            }
        }

        if ack_eliciting {
            self.spaces[space_idx].need_ack = true;
        }
        if saw_crypto {
            let chunk = self.spaces[space_idx].crypto_recv.drain_contiguous();
            if !chunk.is_empty() {
                let tls_space = match space_idx {
                    SPACE_INITIAL => Space::Initial,
                    SPACE_HANDSHAKE => Space::Handshake,
                    _ => Space::ApplicationData,
                };
                self.tls
                    .read_hs_in_space(&chunk, tls_space)
                    .map_err(|e| Error::tls(e.to_string()))?;
            }
        }
        Ok(())
    }

    fn drain_tls_write(&mut self) {
        loop {
            let mut buf = Vec::new();
            let key_change = self.tls.write_hs(&mut buf);
            if !buf.is_empty() {
                let space = &mut self.spaces[self.write_space];
                for chunk in buf.chunks(MAX_PACKET_PAYLOAD - 32) {
                    let off = space.crypto_send_offset;
                    space.crypto_send_offset += chunk.len() as u64;
                    space.pending_crypto.push((off, chunk.to_vec()));
                }
            }
            match key_change {
                Some(KeyChange::Handshake { keys }) => {
                    self.spaces[SPACE_HANDSHAKE].keys = Some(keys);
                    self.write_space = SPACE_HANDSHAKE;
                }
                Some(KeyChange::OneRtt { keys, .. }) => {
                    self.spaces[SPACE_APP].keys = Some(keys);
                    self.write_space = SPACE_APP;
                }
                None => break,
            }
        }
    }

    pub(crate) fn poll_send(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let mut datagrams = Vec::new();

        if let Some(code) = self.close_code.take() {
            let space_idx = if self.spaces[SPACE_APP].keys.is_some() {
                SPACE_APP
            } else if self.spaces[SPACE_HANDSHAKE].keys.is_some() {
                SPACE_HANDSHAKE
            } else {
                SPACE_INITIAL
            };
            let mut frames = Vec::new();
            varint_encode(&mut frames, FRAME_CONNECTION_CLOSE_APP);
            varint_encode(&mut frames, code);
            varint_encode(&mut frames, 0);
            if let Ok(pkt) = self.encrypt_packet(space_idx, &frames, false) {
                datagrams.push(pkt);
            }
            return datagrams;
        }

        if self.closed {
            return datagrams;
        }

        for space_idx in [SPACE_INITIAL, SPACE_HANDSHAKE, SPACE_APP] {
            if self.spaces[space_idx].keys.is_none() {
                continue;
            }

            let retransmit: Vec<Vec<u8>> = self.spaces[space_idx]
                .sent
                .iter()
                .filter(|p| now.saturating_duration_since(p.sent_at) >= RETRANSMIT_TIMEOUT)
                .map(|p| p.frames.clone())
                .collect();
            self.spaces[space_idx]
                .sent
                .retain(|p| now.saturating_duration_since(p.sent_at) < RETRANSMIT_TIMEOUT);

            for old_frames in retransmit {
                let pad = !self.is_server && space_idx == SPACE_INITIAL;
                if let Ok(pkt) = self.send_in_space(space_idx, old_frames, true, pad, now) {
                    datagrams.push(pkt);
                }
            }

            let pending_crypto = std::mem::take(&mut self.spaces[space_idx].pending_crypto);
            for (offset, data) in pending_crypto {
                let mut frames = Vec::new();
                if self.spaces[space_idx].need_ack {
                    self.append_ack(space_idx, &mut frames);
                }
                varint_encode(&mut frames, FRAME_CRYPTO);
                varint_encode(&mut frames, offset);
                varint_encode(&mut frames, data.len() as u64);
                frames.extend_from_slice(&data);
                let pad = !self.is_server && space_idx == SPACE_INITIAL;
                if let Ok(pkt) = self.send_in_space(space_idx, frames, true, pad, now) {
                    datagrams.push(pkt);
                }
            }

            if space_idx == SPACE_APP {
                if self.handshake_done_pending {
                    self.handshake_done_pending = false;
                    let mut frames = Vec::new();
                    if self.spaces[SPACE_APP].need_ack {
                        self.append_ack(SPACE_APP, &mut frames);
                    }
                    varint_encode(&mut frames, FRAME_HANDSHAKE_DONE);
                    if let Ok(pkt) = self.send_in_space(SPACE_APP, frames, true, false, now) {
                        datagrams.push(pkt);
                    }
                }

                let stream_ids: Vec<u64> = self
                    .streams
                    .iter()
                    .filter(|(_, s)| s.has_pending_send())
                    .map(|(&id, _)| id)
                    .collect();
                for id in stream_ids {
                    loop {
                        let chunk_info = {
                            let Some(stream) = self.streams.get_mut(&id) else {
                                break;
                            };
                            if !stream.has_pending_send() {
                                break;
                            }
                            let take = stream.send_buf.len().min(MAX_PACKET_PAYLOAD - 32);
                            let data: Vec<u8> = stream.send_buf.drain(..take).collect();
                            let off = stream.send_offset;
                            stream.send_offset += take as u64;
                            let fin = stream.send_buf.is_empty()
                                && stream.send_fin
                                && !stream.send_fin_sent;
                            if fin {
                                stream.send_fin_sent = true;
                            }
                            (off, data, fin)
                        };
                        let (off, data, fin) = chunk_info;
                        let mut frames = Vec::new();
                        if self.spaces[SPACE_APP].need_ack {
                            self.append_ack(SPACE_APP, &mut frames);
                        }
                        let mut ftype = FRAME_STREAM_MIN | 0x04 | 0x02;
                        if fin {
                            ftype |= 0x01;
                        }
                        varint_encode(&mut frames, ftype);
                        varint_encode(&mut frames, id);
                        varint_encode(&mut frames, off);
                        varint_encode(&mut frames, data.len() as u64);
                        frames.extend_from_slice(&data);
                        if let Ok(pkt) = self.send_in_space(SPACE_APP, frames, true, false, now) {
                            datagrams.push(pkt);
                        }
                    }
                }
            }

            if self.spaces[space_idx].need_ack {
                let mut frames = Vec::new();
                self.append_ack(space_idx, &mut frames);
                let pad = !self.is_server && space_idx == SPACE_INITIAL;
                if let Ok(pkt) = self.send_in_space(space_idx, frames, false, pad, now) {
                    datagrams.push(pkt);
                }
            }
        }

        datagrams
    }

    fn append_ack(&mut self, space_idx: usize, out: &mut Vec<u8>) {
        let space = &mut self.spaces[space_idx];
        let Some(&largest) = space.recv_pns.last() else {
            return;
        };
        space.need_ack = false;
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        for &pn in space.recv_pns.iter().rev() {
            if let Some(last) = ranges.last_mut()
                && pn + 1 == last.0
            {
                last.0 = pn;
                continue;
            }
            ranges.push((pn, pn));
        }
        let first_range = ranges[0].1 - ranges[0].0;
        let extra_count = (ranges.len() - 1) as u64;
        varint_encode(out, FRAME_ACK);
        varint_encode(out, largest);
        varint_encode(out, 0);
        varint_encode(out, extra_count);
        varint_encode(out, first_range);
        let mut prev_start = ranges[0].0;
        for &(start, end) in &ranges[1..] {
            let gap = prev_start - end - 2;
            varint_encode(out, gap);
            varint_encode(out, end - start);
            prev_start = start;
        }
    }

    fn send_in_space(
        &mut self,
        space_idx: usize,
        frames: Vec<u8>,
        ack_eliciting: bool,
        pad_to_min: bool,
        now: Instant,
    ) -> Result<Vec<u8>, Error> {
        let pn = self.spaces[space_idx].next_pn;
        let pkt = self.encrypt_packet(space_idx, &frames, pad_to_min)?;
        if ack_eliciting {
            self.spaces[space_idx].sent.push(SentPacket {
                pn,
                sent_at: now,
                frames,
            });
        }
        Ok(pkt)
    }

    fn encrypt_packet(
        &mut self,
        space_idx: usize,
        frames: &[u8],
        pad_to_min: bool,
    ) -> Result<Vec<u8>, Error> {
        let pn = self.spaces[space_idx].next_pn;
        self.spaces[space_idx].next_pn += 1;
        let pn_bytes = (pn as u32).to_be_bytes();
        let keys = self.spaces[space_idx]
            .keys
            .as_ref()
            .ok_or_else(|| Error::quic("missing packet keys"))?;
        let tag_len = keys.local.packet.tag_len();

        let mut header = Vec::with_capacity(64);
        let pn_offset;
        let mut plaintext = frames.to_vec();

        if space_idx == SPACE_APP {
            header.push(0x40 | 0x03);
            header.extend_from_slice(&self.dcid);
            pn_offset = header.len();
            header.extend_from_slice(&pn_bytes);
        } else {
            let pkt_type = if space_idx == SPACE_INITIAL { 0 } else { 2 };
            header.push(0xc0 | (pkt_type << 4) | 0x03);
            header.extend_from_slice(&QUIC_VERSION_1.to_be_bytes());
            header.push(self.dcid.len() as u8);
            header.extend_from_slice(&self.dcid);
            header.push(self.scid.len() as u8);
            header.extend_from_slice(&self.scid);
            if space_idx == SPACE_INITIAL {
                header.push(0);
            }
            if pad_to_min {
                let overhead = header.len() + 2 + 4 + tag_len;
                if overhead + plaintext.len() < MIN_INITIAL_DATAGRAM {
                    plaintext.resize(MIN_INITIAL_DATAGRAM - overhead, FRAME_PADDING as u8);
                }
            }
            let length = (4 + plaintext.len() + tag_len) as u64;
            varint_encode(&mut header, length);
            pn_offset = header.len();
            header.extend_from_slice(&pn_bytes);
        }

        let pt_len = plaintext.len();
        plaintext.resize(pt_len + tag_len, 0);
        let tag = keys
            .local
            .packet
            .encrypt_in_place(pn, &header, &mut plaintext[..pt_len])
            .map_err(|e| Error::tls(e.to_string()))?;
        plaintext[pt_len..pt_len + tag_len].copy_from_slice(tag.as_ref());

        let sample_len = keys.local.header.sample_len();
        let sample = &plaintext[..sample_len];
        let mut first = header[0];
        keys.local
            .header
            .encrypt_in_place(sample, &mut first, &mut header[pn_offset..pn_offset + 4])
            .map_err(|e| Error::tls(e.to_string()))?;
        header[0] = first;

        header.extend_from_slice(&plaintext);
        Ok(header)
    }
}

/// RFC 9000 Appendix A.3 packet number decoding.
fn decode_packet_number(largest_pn: Option<u64>, truncated_pn: u64, pn_nbits: u32) -> u64 {
    let expected_pn = largest_pn.map_or(0, |p| p + 1);
    let pn_win = 1u64 << pn_nbits;
    let pn_hwin = pn_win / 2;
    let pn_mask = pn_win - 1;
    let candidate = (expected_pn & !pn_mask) | truncated_pn;
    if candidate + pn_hwin <= expected_pn && candidate < (1u64 << 62) - pn_win {
        candidate + pn_win
    } else if candidate > expected_pn + pn_hwin && candidate >= pn_win {
        candidate - pn_win
    } else {
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_packet_number, varint_decode, varint_encode};

    #[test]
    fn roundtrips_varints() {
        for v in [0u64, 1, 63, 64, 16_383, 16_384, (1 << 30) - 1, 1 << 30] {
            let mut buf = Vec::new();
            varint_encode(&mut buf, v);
            let (decoded, rest) = varint_decode(&buf).expect("decode varint");
            assert_eq!(decoded, v);
            assert!(rest.is_empty());
        }
    }

    #[test]
    fn decodes_rfc9000_packet_number_example() {
        assert_eq!(
            decode_packet_number(Some(0xa82f_30ea), 0x9b32, 16),
            0xa82f_9b32
        );
    }
}
