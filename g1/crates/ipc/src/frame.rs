//! The wire format of a connection: a stream of frames, each a 16-byte header, then 8 bytes per
//! attached descriptor, then the payload.
//!
//! ```text
//! len: u32 LE   payload bytes, at most MAX_MESSAGE_BYTES
//! fds: u16 LE   attached descriptors, at most MAX_FDS
//! kind: u8      DATA, CANCEL or RELEASE_FDS
//! flags: u8     OPEN, END, MSG, OPENER
//! call: u64 LE  call id, chosen by the side that opened the call
//! ```
//!
//! Calls are told apart by `(call, OPENER)`: `OPENER` is set when the sender opened the call, so
//! both sides can number their own calls from 1 without agreeing on anything.

use crate::error::Error;

pub(crate) const HEADER_LEN: usize = 16;

/// The largest payload one message may have: 16 MiB.
pub const MAX_MESSAGE_BYTES: usize = 16 << 20;

/// The most descriptors one message may carry.
pub const MAX_FDS: usize = 64;

pub(crate) const DATA: u8 = 1;
pub(crate) const CANCEL: u8 = 2;
pub(crate) const RELEASE_FDS: u8 = 3;

pub(crate) const OPEN: u8 = 1;
pub(crate) const END: u8 = 2;
pub(crate) const MSG: u8 = 4;
pub(crate) const OPENER: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) len: u32,
    pub(crate) fds: u16,
    pub(crate) kind: u8,
    pub(crate) flags: u8,
    pub(crate) call: u64,
}

impl Header {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.len.to_le_bytes());
        out.extend_from_slice(&self.fds.to_le_bytes());
        out.push(self.kind);
        out.push(self.flags);
        out.extend_from_slice(&self.call.to_le_bytes());
    }

    pub(crate) fn decode(bytes: &[u8; HEADER_LEN]) -> Result<Header, Error> {
        let header = Header {
            len: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            fds: u16::from_le_bytes([bytes[4], bytes[5]]),
            kind: bytes[6],
            flags: bytes[7],
            call: u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes")),
        };
        if header.len as usize > MAX_MESSAGE_BYTES {
            return Err(protocol(format!("frame of {} bytes", header.len)));
        }
        if header.fds as usize > MAX_FDS {
            return Err(protocol(format!("frame with {} descriptors", header.fds)));
        }
        if !matches!(header.kind, DATA | CANCEL | RELEASE_FDS) {
            return Err(protocol(format!("unknown frame kind {}", header.kind)));
        }
        if header.flags & !(OPEN | END | MSG | OPENER) != 0 {
            return Err(protocol(format!("unknown frame flags {:#x}", header.flags)));
        }
        if header.kind != DATA && (header.len != 0 || header.fds != 0) {
            return Err(protocol("control frame with a payload".into()));
        }
        Ok(header)
    }
}

pub(crate) fn protocol(detail: String) -> Error {
    Error::Protocol { detail }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trips() {
        let header = Header {
            len: 42,
            fds: 2,
            kind: DATA,
            flags: OPEN | MSG,
            call: 7,
        };
        let mut out = Vec::new();
        header.encode(&mut out);
        let bytes: [u8; HEADER_LEN] = out.try_into().expect("16 bytes");
        assert_eq!(Header::decode(&bytes).expect("valid"), header);
    }

    #[test]
    fn oversized_frame_is_rejected() {
        let header = Header {
            len: u32::MAX,
            fds: 0,
            kind: DATA,
            flags: MSG,
            call: 1,
        };
        let mut out = Vec::new();
        header.encode(&mut out);
        let bytes: [u8; HEADER_LEN] = out.try_into().expect("16 bytes");
        assert!(matches!(
            Header::decode(&bytes),
            Err(Error::Protocol { .. })
        ));
    }
}
