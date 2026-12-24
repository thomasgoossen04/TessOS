//! RFC 9204 QPACK header compression (static table + literals, zero dynamic table).

use crate::{Error, hpack};

/// RFC 9204 Appendix A static table (99 entries).
const STATIC_TABLE: &[(&str, &str); 99] = &[
    (":authority", ""),
    (":path", "/"),
    ("age", "0"),
    ("content-disposition", ""),
    ("content-length", "0"),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("referer", ""),
    ("set-cookie", ""),
    (":method", "CONNECT"),
    (":method", "DELETE"),
    (":method", "GET"),
    (":method", "HEAD"),
    (":method", "OPTIONS"),
    (":method", "POST"),
    (":method", "PUT"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "103"),
    (":status", "200"),
    (":status", "304"),
    (":status", "404"),
    (":status", "503"),
    ("accept", "*/*"),
    ("accept", "application/dns-message"),
    ("accept-encoding", "gzip, deflate, br"),
    ("accept-ranges", "bytes"),
    ("access-control-allow-headers", "cache-control"),
    ("access-control-allow-headers", "content-type"),
    ("access-control-allow-origin", "*"),
    ("cache-control", "max-age=0"),
    ("cache-control", "max-age=2592000"),
    ("cache-control", "max-age=604800"),
    ("cache-control", "no-cache"),
    ("cache-control", "no-store"),
    ("cache-control", "public, max-age=31536000"),
    ("content-encoding", "br"),
    ("content-encoding", "gzip"),
    ("content-type", "application/dns-message"),
    ("content-type", "application/javascript"),
    ("content-type", "application/json"),
    ("content-type", "application/x-www-form-urlencoded"),
    ("content-type", "image/gif"),
    ("content-type", "image/jpeg"),
    ("content-type", "image/png"),
    ("content-type", "text/css"),
    ("content-type", "text/html; charset=utf-8"),
    ("content-type", "text/plain"),
    ("content-type", "text/plain;charset=utf-8"),
    ("range", "bytes=0-"),
    ("strict-transport-security", "max-age=31536000"),
    (
        "strict-transport-security",
        "max-age=31536000; includesubdomains",
    ),
    (
        "strict-transport-security",
        "max-age=31536000; includesubdomains; preload",
    ),
    ("vary", "accept-encoding"),
    ("vary", "origin"),
    ("x-content-type-options", "nosniff"),
    ("x-xss-protection", "1; mode=block"),
    (":status", "100"),
    (":status", "204"),
    (":status", "206"),
    (":status", "302"),
    (":status", "400"),
    (":status", "403"),
    (":status", "421"),
    (":status", "425"),
    (":status", "500"),
    ("accept-language", ""),
    ("access-control-allow-credentials", "FALSE"),
    ("access-control-allow-credentials", "TRUE"),
    ("access-control-allow-headers", "*"),
    ("access-control-allow-methods", "get"),
    ("access-control-allow-methods", "get, post, options"),
    ("access-control-allow-methods", "options"),
    ("access-control-expose-headers", "content-length"),
    ("access-control-request-headers", "content-type"),
    ("access-control-request-method", "get"),
    ("access-control-request-method", "post"),
    ("alt-svc", "clear"),
    ("authorization", ""),
    (
        "content-security-policy",
        "script-src 'none'; object-src 'none'; base-uri 'none'",
    ),
    ("early-data", "1"),
    ("expect-ct", ""),
    ("forwarded", ""),
    ("if-range", ""),
    ("origin", ""),
    ("purpose", "prefetch"),
    ("server", ""),
    ("timing-allow-origin", "*"),
    ("upgrade-insecure-requests", "1"),
    ("user-agent", ""),
    ("x-forwarded-for", ""),
    ("x-frame-options", "deny"),
    ("x-frame-options", "sameorigin"),
];

pub(crate) fn encode<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.push(0x00);
    out.push(0x00);
    for (name, value) in headers {
        if let Some(exact) = STATIC_TABLE
            .iter()
            .position(|&(k, v)| k == name && v == value)
        {
            hpack::encode_int(&mut out, exact, 6, 0xc0);
        } else if let Some(name_idx) = STATIC_TABLE.iter().position(|&(k, _)| k == name) {
            hpack::encode_int(&mut out, name_idx, 4, 0x50);
            encode_string(&mut out, value, 7, 0x00);
        } else {
            encode_string(&mut out, name, 3, 0x20);
            encode_string(&mut out, value, 7, 0x00);
        }
    }
    out
}

pub(crate) fn decode(input: &[u8]) -> Result<Vec<(String, String)>, Error> {
    let (req_insert_count, rest) = hpack::decode_int(input, 8)?;
    let (delta_base, mut rest) = hpack::decode_int(rest, 7)?;
    if req_insert_count != 0 || delta_base != 0 {
        return Err(Error::quic("qpack dynamic table entries are not enabled"));
    }
    let mut out = Vec::new();
    while !rest.is_empty() {
        let first = rest[0];
        if first & 0x80 != 0 {
            if first & 0x40 == 0 {
                return Err(Error::quic("qpack dynamic table reference is not enabled"));
            }
            let (idx, next) = hpack::decode_int(rest, 6)?;
            rest = next;
            let (k, v) = STATIC_TABLE
                .get(idx)
                .ok_or_else(|| Error::quic(format!("qpack static index {idx} out of bounds")))?;
            out.push(((*k).to_string(), (*v).to_string()));
        } else if first & 0x40 != 0 {
            if first & 0x10 == 0 {
                return Err(Error::quic("qpack dynamic table reference is not enabled"));
            }
            let (idx, next) = hpack::decode_int(rest, 4)?;
            let (k, _) = STATIC_TABLE
                .get(idx)
                .ok_or_else(|| Error::quic(format!("qpack static index {idx} out of bounds")))?;
            let (v, next) = decode_string(next, 7)?;
            rest = next;
            out.push(((*k).to_string(), v));
        } else if first & 0x20 != 0 {
            let (k, next) = decode_string(rest, 3)?;
            let (v, next) = decode_string(next, 7)?;
            rest = next;
            out.push((k, v));
        } else {
            return Err(Error::quic("unsupported qpack field line representation"));
        }
    }
    Ok(out)
}

fn encode_string(out: &mut Vec<u8>, value: &str, prefix_bits: u8, prefix_mask: u8) {
    let bytes = value.as_bytes();
    hpack::encode_int(out, bytes.len(), prefix_bits, prefix_mask);
    out.extend_from_slice(bytes);
}

fn decode_string(input: &[u8], prefix_bits: u8) -> Result<(String, &[u8]), Error> {
    let &first = input
        .first()
        .ok_or_else(|| Error::quic("truncated qpack string"))?;
    let huffman = first & (1u8 << prefix_bits) != 0;
    let (len, rest) = hpack::decode_int(input, prefix_bits)?;
    if rest.len() < len {
        return Err(Error::quic("truncated qpack string data"));
    }
    let (raw, tail) = rest.split_at(len);
    let bytes = if huffman {
        hpack::huffman_decode(raw)?
    } else {
        raw.to_vec()
    };
    Ok((String::from_utf8(bytes)?, tail))
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn roundtrips_static_and_literal_headers() {
        let encoded = encode([
            (":method", "GET"),
            (":scheme", "https"),
            (":authority", "localhost:8443"),
            (":path", "/items?q=a"),
            ("content-type", "application/json"),
            ("x-custom-header", "hello"),
        ]);
        let decoded = decode(&encoded).expect("decode qpack");
        assert_eq!(
            decoded,
            vec![
                (":method".into(), "GET".into()),
                (":scheme".into(), "https".into()),
                (":authority".into(), "localhost:8443".into()),
                (":path".into(), "/items?q=a".into()),
                ("content-type".into(), "application/json".into()),
                ("x-custom-header".into(), "hello".into()),
            ]
        );
    }
}
