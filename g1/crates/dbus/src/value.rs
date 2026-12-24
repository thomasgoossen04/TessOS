//! D-Bus values, complete types and alignment relative to the message start.

use crate::{Error::Invalid, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    String(String),
    Path(String),
    Signature(String),
    Bytes(Vec<u8>),
    /// The signature describes one element, including when the array is empty.
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    Entry(Box<(Value, Value)>),
    Variant(Box<Value>),
}

const MAX_ARRAY: usize = 64 * 1024 * 1024;

fn alignment(code: u8) -> usize {
    match code {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

fn first(sig: &str, depth: usize, entry: bool) -> Result<&str> {
    if depth > 64 {
        return Err(Invalid);
    }
    let (code, mut tail) = sig.split_at_checked(1).ok_or(Invalid)?;
    match code {
        "a" => tail = &tail[first(tail, depth + 1, true)?.len()..],
        "(" => {
            if tail.starts_with(')') {
                return Err(Invalid);
            }
            while !tail.starts_with(')') {
                tail = &tail[first(tail, depth + 1, false)?.len()..]
            }
            tail = &tail[1..];
        }
        "{" if entry
            && tail
                .as_bytes()
                .first()
                .is_some_and(|c| b"ybnqiuxtdsogh".contains(c)) =>
        {
            tail = &tail[1..];
            tail = &tail[first(tail, depth + 1, false)?.len()..];
            tail = tail.strip_prefix('}').ok_or(Invalid)?;
        }
        _ if "ybnqiuxtdsoghv".contains(code) => {}
        _ => return Err(Invalid),
    }
    Ok(&sig[..sig.len() - tail.len()])
}

fn validate(mut sig: &str) -> Result<()> {
    if sig.len() > 255 {
        return Err(Invalid);
    }
    while !sig.is_empty() {
        sig = &sig[first(sig, 0, false)?.len()..]
    }
    Ok(())
}

pub(crate) fn signature(values: &[Value]) -> Result<String> {
    let mut sig = String::new();
    for v in values {
        v.describe(&mut sig, 0)?
    }
    validate(&sig)?;
    Ok(sig)
}

pub(crate) fn pad(out: &mut Vec<u8>, n: usize) {
    out.resize(out.len().next_multiple_of(n), 0);
}

fn path_valid(s: &str) -> bool {
    s == "/"
        || s.strip_prefix('/').is_some_and(|tail| {
            tail.split('/').all(|part| {
                !part.is_empty() && part.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
            })
        })
}

impl Value {
    fn describe(&self, s: &mut String, depth: usize) -> Result<()> {
        if depth > 64 || s.len() > 255 {
            return Err(Invalid);
        }
        let code = match self {
            Self::Byte(_) => "y",
            Self::Bool(_) => "b",
            Self::I16(_) => "n",
            Self::U16(_) => "q",
            Self::I32(_) => "i",
            Self::U32(_) => "u",
            Self::I64(_) => "x",
            Self::U64(_) => "t",
            Self::F64(_) => "d",
            Self::String(_) => "s",
            Self::Path(_) => "o",
            Self::Signature(_) => "g",
            Self::Bytes(_) => "ay",
            Self::Variant(_) => "v",
            Self::Array(element, _) => {
                if first(element, depth + 1, true)? != element {
                    return Err(Invalid);
                }
                s.push('a');
                element
            }
            Self::Struct(fields) => {
                s.push('(');
                for field in fields {
                    field.describe(s, depth + 1)?
                }
                ")"
            }
            Self::Entry(pair) => {
                s.push('{');
                pair.0.describe(s, depth + 1)?;
                pair.1.describe(s, depth + 1)?;
                "}"
            }
        };
        s.push_str(code);
        Ok(())
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>, depth: usize) -> Result<()> {
        let mut sig = String::new();
        self.describe(&mut sig, depth)?;
        pad(out, alignment(sig.as_bytes()[0]));
        match self {
            Self::Byte(x) => out.push(*x),
            Self::Bool(x) => out.extend(u32::from(*x).to_le_bytes()),
            Self::I16(x) => out.extend(x.to_le_bytes()),
            Self::U16(x) => out.extend(x.to_le_bytes()),
            Self::I32(x) => out.extend(x.to_le_bytes()),
            Self::U32(x) => out.extend(x.to_le_bytes()),
            Self::I64(x) => out.extend(x.to_le_bytes()),
            Self::U64(x) => out.extend(x.to_le_bytes()),
            Self::F64(x) => out.extend(x.to_le_bytes()),
            Self::String(x) | Self::Path(x) | Self::Signature(x) => {
                if x.contains('\0') || (matches!(self, Self::Path(_)) && !path_valid(x)) {
                    return Err(Invalid);
                }
                if matches!(self, Self::Signature(_)) {
                    validate(x)?;
                    out.push(x.len() as u8)
                } else {
                    out.extend(u32::try_from(x.len()).map_err(|_| Invalid)?.to_le_bytes())
                }
                out.extend(x.as_bytes());
                out.push(0)
            }
            Self::Bytes(x) => {
                if x.len() > MAX_ARRAY {
                    return Err(Invalid);
                }
                out.extend((x.len() as u32).to_le_bytes());
                out.extend(x);
            }
            Self::Array(element, items) => {
                let pos = out.len();
                out.extend([0; 4]);
                pad(out, alignment(element.as_bytes()[0]));
                let start = out.len();
                for item in items {
                    let mut actual = String::new();
                    item.describe(&mut actual, depth + 1)?;
                    if &actual != element {
                        return Err(Invalid);
                    }
                    item.write(out, depth + 1)?;
                    if out.len() - start > MAX_ARRAY {
                        return Err(Invalid);
                    }
                }
                let len = (out.len() - start) as u32;
                out[pos..pos + 4].copy_from_slice(&len.to_le_bytes());
            }
            Self::Struct(fields) => {
                for field in fields {
                    field.write(out, depth + 1)?
                }
            }
            Self::Entry(pair) => {
                pair.0.write(out, depth + 1)?;
                pair.1.write(out, depth + 1)?
            }
            Self::Variant(v) => {
                let sig = signature(std::slice::from_ref(v))?;
                Self::Signature(sig).write(out, depth + 1)?;
                v.write(out, depth + 1)?;
            }
        }
        Ok(())
    }
}

pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pub(crate) pos: usize,
    little: bool,
    remaining: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Result<Self> {
        let little = match data.first() {
            Some(b'l') => true,
            Some(b'B') => false,
            _ => return Err(Invalid),
        };
        Ok(Self {
            data,
            pos: 4,
            little,
            remaining: 1_000_000,
        })
    }
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or(Invalid)?;
        let bytes = self.data.get(self.pos..end).ok_or(Invalid)?;
        self.pos = end;
        Ok(bytes)
    }
    pub(crate) fn align(&mut self, n: usize) -> Result<()> {
        if self
            .take(self.pos.next_multiple_of(n) - self.pos)?
            .iter()
            .any(|b| *b != 0)
        {
            return Err(Invalid);
        }
        Ok(())
    }
    fn number<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes: [u8; N] = self.take(N)?.try_into().map_err(|_| Invalid)?;
        if !self.little {
            bytes.reverse()
        }
        Ok(bytes)
    }
    pub(crate) fn word(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.number()?))
    }
    fn string(&mut self, short: bool) -> Result<String> {
        let len = if short {
            self.take(1)?[0] as usize
        } else {
            self.word()? as usize
        };
        let s = std::str::from_utf8(self.take(len)?).map_err(|_| Invalid)?;
        if s.contains('\0') || self.take(1)?[0] != 0 {
            return Err(Invalid);
        }
        if short {
            validate(s)?
        }
        Ok(s.into())
    }
    pub(crate) fn values(&mut self, mut sig: &str, depth: usize) -> Result<Vec<Value>> {
        let mut fields = Vec::new();
        while !sig.is_empty() {
            let ty = first(sig, 0, false)?;
            fields.push(self.value(ty, depth)?);
            sig = &sig[ty.len()..]
        }
        Ok(fields)
    }
    pub(crate) fn value(&mut self, ty: &str, depth: usize) -> Result<Value> {
        if depth > 64 || self.remaining == 0 {
            return Err(Invalid);
        }
        self.remaining -= 1;
        let code = *ty.as_bytes().first().ok_or(Invalid)?;
        self.align(alignment(code))?;
        Ok(match code {
            b'y' => Value::Byte(self.take(1)?[0]),
            b'b' => Value::Bool(match self.word()? {
                0 => false,
                1 => true,
                _ => return Err(Invalid),
            }),
            b'n' => Value::I16(i16::from_le_bytes(self.number()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.number()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.number()?)),
            b'u' => Value::U32(self.word()?),
            b'x' => Value::I64(i64::from_le_bytes(self.number()?)),
            b't' => Value::U64(u64::from_le_bytes(self.number()?)),
            b'd' => Value::F64(f64::from_le_bytes(self.number()?)),
            b's' => Value::String(self.string(false)?),
            b'o' => {
                let path = self.string(false)?;
                if !path_valid(&path) {
                    return Err(Invalid);
                }
                Value::Path(path)
            }
            b'g' => Value::Signature(self.string(true)?),
            b'v' => {
                let sig = self.string(true)?;
                if first(&sig, 0, false)? != sig {
                    return Err(Invalid);
                }
                Value::Variant(Box::new(self.value(&sig, depth + 1)?))
            }
            b'a' => {
                let len = self.word()? as usize;
                if len > MAX_ARRAY {
                    return Err(Invalid);
                }
                let element = &ty[1..];
                if element == "y" {
                    return Ok(Value::Bytes(self.take(len)?.to_vec()));
                }
                self.align(alignment(element.as_bytes()[0]))?;
                let end = self
                    .pos
                    .checked_add(len)
                    .filter(|n| *n <= self.data.len())
                    .ok_or(Invalid)?;
                let mut items = Vec::new();
                while self.pos < end {
                    items.push(self.value(element, depth + 1)?)
                }
                if self.pos != end {
                    return Err(Invalid);
                }
                Value::Array(element.into(), items)
            }
            b'(' => Value::Struct(self.values(&ty[1..ty.len() - 1], depth + 1)?),
            b'{' => Value::Entry(Box::new((
                self.value(&ty[1..2], depth + 1)?,
                self.value(&ty[2..ty.len() - 1], depth + 1)?,
            ))),
            _ => return Err(Invalid),
        })
    }
}
