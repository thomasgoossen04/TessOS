//! Fixed message prefix, aligned header fields and body.

use crate::{
    Error::Invalid,
    Kind, Message, Result, Value,
    value::{Reader, pad, signature},
};

const MAX_MESSAGE: usize = 128 * 1024 * 1024;

pub(crate) fn size(data: &[u8]) -> Result<usize> {
    let mut r = Reader::new(data)?;
    let body = r.word()? as usize;
    if r.word()? == 0 || data[3] != 1 {
        return Err(Invalid);
    }
    let fields = r.word()? as usize;
    if fields > 64 * 1024 * 1024 || body > MAX_MESSAGE {
        return Err(Invalid);
    }
    let total = (16 + fields).next_multiple_of(8) + body;
    if total > MAX_MESSAGE {
        return Err(Invalid);
    }
    Ok(total)
}

#[derive(Default)]
pub(crate) struct Header<'a> {
    pub(crate) destination: &'a str,
    pub(crate) path: &'a str,
    pub(crate) interface: &'a str,
    pub(crate) member: &'a str,
    pub(crate) error: &'a str,
    pub(crate) reply: u32,
}

fn valid_name(name: &str, bus: bool, member: bool) -> bool {
    if name.len() > 255 || name.contains('.') == member {
        return false;
    }
    let unique = bus && name.starts_with(':');
    let text = if unique { &name[1..] } else { name };
    text.split('.').all(|part| {
        !part.is_empty()
            && (unique || !part.as_bytes()[0].is_ascii_digit())
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || (bus && c == b'-'))
    })
}

fn field(out: &mut Vec<u8>, id: u8, value: Value) -> Result<()> {
    pad(out, 8);
    out.push(id);
    Value::Variant(Box::new(value)).write(out, 0)
}

pub(crate) fn encode(kind: Kind, serial: u32, h: Header<'_>, body: &[Value]) -> Result<Vec<u8>> {
    let mut out = vec![b'l', kind as u8, u8::from(kind != Kind::Call), 1];
    out.extend([0; 4]);
    out.extend(serial.to_le_bytes());
    out.extend([0; 4]);
    if !h.path.is_empty() {
        field(&mut out, 1, Value::Path(h.path.into()))?
    }
    for (id, text) in [
        (2, h.interface),
        (3, h.member),
        (4, h.error),
        (6, h.destination),
    ] {
        if !text.is_empty() {
            if !valid_name(text, id == 6, id == 3) {
                return Err(Invalid);
            }
            field(&mut out, id, Value::String(text.into()))?
        }
    }
    if h.reply != 0 {
        field(&mut out, 5, Value::U32(h.reply))?
    }
    if !body.is_empty() {
        field(&mut out, 8, Value::Signature(signature(body)?))?
    }
    let fields = out.len() - 16;
    pad(&mut out, 8);
    let start = out.len();
    for v in body {
        v.write(&mut out, 0)?
    }
    if out.len() > MAX_MESSAGE {
        return Err(Invalid);
    }
    let len = out.len() - start;
    out[4..8].copy_from_slice(&(len as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(fields as u32).to_le_bytes());
    Ok(out)
}

pub(crate) fn decode(data: &[u8]) -> Result<Message> {
    if size(data)? != data.len() {
        return Err(Invalid);
    }
    let mut r = Reader::new(data)?;
    let kind = match data[1] {
        1 => Kind::Call,
        2 => Kind::Return,
        3 => Kind::Error,
        4 => Kind::Signal,
        _ => return Err(Invalid),
    };
    r.pos = 8;
    let serial = r.word()?;
    let end = 16 + r.word()? as usize;
    let mut msg = Message {
        kind,
        serial,
        no_reply: data[2] & 1 != 0,
        sender: String::new(),
        destination: String::new(),
        path: String::new(),
        interface: String::new(),
        member: String::new(),
        error: String::new(),
        reply_serial: 0,
        body: vec![],
    };
    let mut sig = String::new();
    let mut seen = [false; 256];
    while r.pos < end {
        r.align(8)?;
        let Value::Byte(id) = r.value("y", 0)? else {
            return Err(Invalid);
        };
        if id == 0 || std::mem::replace(&mut seen[id as usize], true) {
            return Err(Invalid);
        }
        let Value::Variant(value) = r.value("v", 0)? else {
            return Err(Invalid);
        };
        match (id, *value) {
            (1, Value::Path(s)) => msg.path = s,
            (2, Value::String(s)) => msg.interface = s,
            (3, Value::String(s)) => msg.member = s,
            (4, Value::String(s)) => msg.error = s,
            (5, Value::U32(n)) => msg.reply_serial = n,
            (6, Value::String(s)) => msg.destination = s,
            (7, Value::String(s)) => msg.sender = s,
            (8, Value::Signature(s)) => sig = s,
            (9, Value::U32(0)) | (10.., _) => {}
            _ => return Err(Invalid),
        }
    }
    let missing = match kind {
        Kind::Call => msg.path.is_empty() || msg.member.is_empty(),
        Kind::Signal => msg.path.is_empty() || msg.member.is_empty() || msg.interface.is_empty(),
        Kind::Return => msg.reply_serial == 0,
        Kind::Error => msg.reply_serial == 0 || msg.error.is_empty(),
    };
    if missing || r.pos != end {
        return Err(Invalid);
    }
    r.align(8)?;
    msg.body = r.values(&sig, 0)?;
    if r.pos != data.len() {
        return Err(Invalid);
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::*;

    #[test]
    fn aligned_containers_and_scalars_round_trip() {
        let args = [
            Byte(1),
            Bool(true),
            I16(-3),
            U16(4),
            I32(-5),
            U32(6),
            I64(-7),
            U64(8),
            F64(0.5),
            String("ä".into()),
            Path("/a/b".into()),
            Signature("a{sv}".into()),
            Bytes(vec![0, 255]),
            Array("(is)".into(), vec![]),
            Array(
                "(is)".into(),
                vec![Struct(vec![I32(1), String("item".into())])],
            ),
            Variant(Box::new(Bool(false))),
        ];
        let bytes = encode(
            Kind::Call,
            1,
            Header {
                path: "/",
                member: "Test",
                ..Default::default()
            },
            &args,
        )
        .expect("encode");
        assert_eq!(decode(&bytes).expect("decode").body, args);
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_err())
        }
    }

    #[test]
    fn big_endian_reply() {
        let bytes = [
            b'B', 2, 1, 1, 0, 0, 0, 4, 0, 0, 0, 1, 0, 0, 0, 15, 5, 1, b'u', 0, 0, 0, 0, 7, 8, 1,
            b'g', 0, 1, b'i', 0, 0, 0, 0, 1, 0,
        ];
        let reply = decode(&bytes).expect("decode");
        assert_eq!(reply.reply_serial, 7);
        assert_eq!(reply.body, [I32(256)]);
    }

    #[test]
    fn malformed_values_are_rejected() {
        for value in [
            Array("ss".into(), vec![]),
            Array("s".into(), vec![U32(1)]),
            Signature("a{vv}".into()),
            Struct(vec![]),
            String("a\0b".into()),
            Path("/a/".into()),
            Signature("a".repeat(256)),
        ] {
            assert!(encode(Kind::Signal, 1, Header::default(), &[value]).is_err())
        }
    }
}
