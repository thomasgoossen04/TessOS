//! Binary codec, dynamic field values, and order-preserving index key encoding.

use std::cmp::Ordering;

use crate::error::Error;

const TAG_NULL: u8 = 0;
const TAG_BOOL: u8 = 1;
const TAG_I64: u8 = 2;
const TAG_U64: u8 = 3;
const TAG_F64: u8 = 4;
const TAG_STRING: u8 = 5;
const TAG_BYTES: u8 = 6;

/// Scalar type of a `Model` column, stored in on-disk table metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Bool,
    I64,
    U64,
    F64,
    String,
    Bytes,
}

impl FieldKind {
    pub(crate) fn to_u8(self) -> u8 {
        match self {
            Self::Bool => TAG_BOOL,
            Self::I64 => TAG_I64,
            Self::U64 => TAG_U64,
            Self::F64 => TAG_F64,
            Self::String => TAG_STRING,
            Self::Bytes => TAG_BYTES,
        }
    }

    pub(crate) fn from_u8(byte: u8) -> Result<Self, Error> {
        match byte {
            TAG_BOOL => Ok(Self::Bool),
            TAG_I64 => Ok(Self::I64),
            TAG_U64 => Ok(Self::U64),
            TAG_F64 => Ok(Self::F64),
            TAG_STRING => Ok(Self::String),
            TAG_BYTES => Ok(Self::Bytes),
            _ => Err(codec_err("unknown field kind tag")),
        }
    }
}

/// Owned value used for ORM filters, secondary indexes, and tagged row encoding.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    String(String),
    Bytes(Vec<u8>),
}

impl Value {
    pub(crate) fn cmp_values(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Null, Self::Null) => Some(Ordering::Equal),
            (Self::Null, _) => Some(Ordering::Less),
            (_, Self::Null) => Some(Ordering::Greater),
            (Self::Bool(a), Self::Bool(b)) => Some(a.cmp(b)),
            (Self::I64(a), Self::I64(b)) => Some(a.cmp(b)),
            (Self::U64(a), Self::U64(b)) => Some(a.cmp(b)),
            (Self::F64(a), Self::F64(b)) => Some(a.total_cmp(b)),
            (Self::String(a), Self::String(b)) => Some(a.cmp(b)),
            (Self::Bytes(a), Self::Bytes(b)) => Some(a.cmp(b)),
            _ => None,
        }
    }

    /// Encodes a value so lexicographical byte comparison matches `cmp_values`.
    pub(crate) fn encode_ordered(&self, out: &mut Vec<u8>) {
        match self {
            Self::Null => out.push(TAG_NULL),
            Self::Bool(v) => {
                out.push(TAG_BOOL);
                out.push(u8::from(*v));
            }
            Self::I64(v) => {
                out.push(TAG_I64);
                let flipped = (*v as u64) ^ (1u64 << 63);
                out.extend_from_slice(&flipped.to_be_bytes());
            }
            Self::U64(v) => {
                out.push(TAG_U64);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Self::F64(v) => {
                out.push(TAG_F64);
                let bits = v.to_bits();
                let ordered = if bits & (1u64 << 63) != 0 {
                    !bits
                } else {
                    bits ^ (1u64 << 63)
                };
                out.extend_from_slice(&ordered.to_be_bytes());
            }
            Self::String(s) => {
                out.push(TAG_STRING);
                encode_escaped_bytes(s.as_bytes(), out);
            }
            Self::Bytes(b) => {
                out.push(TAG_BYTES);
                encode_escaped_bytes(b, out);
            }
        }
    }

    pub(crate) fn encode_raw(&self, out: &mut Vec<u8>) {
        match self {
            Self::Null => out.push(TAG_NULL),
            Self::Bool(v) => {
                out.push(TAG_BOOL);
                out.push(u8::from(*v));
            }
            Self::I64(v) => {
                out.push(TAG_I64);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Self::U64(v) => {
                out.push(TAG_U64);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Self::F64(v) => {
                out.push(TAG_F64);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Self::String(s) => {
                out.push(TAG_STRING);
                out.extend_from_slice(&(s.len() as u32).to_le_bytes());
                out.extend_from_slice(s.as_bytes());
            }
            Self::Bytes(b) => {
                out.push(TAG_BYTES);
                out.extend_from_slice(&(b.len() as u32).to_le_bytes());
                out.extend_from_slice(b);
            }
        }
    }

    pub(crate) fn decode_raw(bytes: &[u8], pos: &mut usize) -> Result<Self, Error> {
        let tag = take_u8(bytes, pos)?;
        match tag {
            TAG_NULL => Ok(Self::Null),
            TAG_BOOL => Ok(Self::Bool(take_u8(bytes, pos)? != 0)),
            TAG_I64 => Ok(Self::I64(i64::from_le_bytes(take_array::<8>(bytes, pos)?))),
            TAG_U64 => Ok(Self::U64(u64::from_le_bytes(take_array::<8>(bytes, pos)?))),
            TAG_F64 => Ok(Self::F64(f64::from_le_bytes(take_array::<8>(bytes, pos)?))),
            TAG_STRING => {
                let slice = take_len_prefixed(bytes, pos)?;
                let text = std::str::from_utf8(slice)
                    .map_err(|_| codec_err("invalid utf-8 in stored string"))?;
                Ok(Self::String(text.to_owned()))
            }
            TAG_BYTES => Ok(Self::Bytes(take_len_prefixed(bytes, pos)?.to_vec())),
            _ => Err(codec_err("unknown value tag")),
        }
    }
}

fn encode_escaped_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    for &b in bytes {
        if b == 0x00 {
            out.push(0x00);
            out.push(0xFF);
        } else {
            out.push(b);
        }
    }
    out.push(0x00);
    out.push(0x00);
}

/// Encodes a row as `(field_count, (name, value)*)` for additive schema compatibility.
pub fn encode_row(fields: &[(&str, Value)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(fields.len() as u16).to_le_bytes());
    for (name, value) in fields {
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        value.encode_raw(&mut out);
    }
    out
}

/// Decodes a tagged row produced by `encode_row`.
pub fn decode_row(bytes: &[u8]) -> Result<Vec<(String, Value)>, Error> {
    let mut pos = 0usize;
    let count = u16::from_le_bytes(take_array::<2>(bytes, &mut pos)?) as usize;
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        let name_len = u16::from_le_bytes(take_array::<2>(bytes, &mut pos)?) as usize;
        if pos + name_len > bytes.len() {
            return Err(codec_err("truncated field name"));
        }
        let name = std::str::from_utf8(&bytes[pos..pos + name_len])
            .map_err(|_| codec_err("invalid utf-8 in field name"))?
            .to_owned();
        pos += name_len;
        let value = Value::decode_raw(bytes, &mut pos)?;
        fields.push((name, value));
    }
    Ok(fields)
}

/// Binary encoding for typed KV values and `Model` rows.
pub trait Codec: Sized {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), Error>;
    fn decode(bytes: &[u8]) -> Result<Self, Error>;

    fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        self.encode(&mut out)?;
        Ok(out)
    }
}

/// Conversion between a Rust field type and `Value`.
pub trait FieldValue: Sized {
    fn field_kind() -> FieldKind;
    fn nullable() -> bool {
        false
    }
    fn to_value(&self) -> Value;
    fn from_value(value: Value) -> Result<Self, Error>;
}

impl Codec for Value {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        self.encode_raw(out);
        Ok(())
    }

    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut pos = 0;
        let value = Self::decode_raw(bytes, &mut pos)?;
        if pos != bytes.len() {
            return Err(codec_err("trailing bytes after value"));
        }
        Ok(value)
    }
}

macro_rules! impl_codec_via_field_value {
    ($ty:ty) => {
        impl Codec for $ty {
            fn encode(&self, out: &mut Vec<u8>) -> Result<(), Error> {
                self.to_value().encode_raw(out);
                Ok(())
            }

            fn decode(bytes: &[u8]) -> Result<Self, Error> {
                let value = Value::decode(bytes)?;
                Self::from_value(value)
            }
        }
    };
}

impl FieldValue for bool {
    fn field_kind() -> FieldKind {
        FieldKind::Bool
    }
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::Bool(v) => Ok(v),
            _ => Err(codec_err("expected bool")),
        }
    }
}
impl_codec_via_field_value!(bool);

macro_rules! impl_int_field {
    ($ty:ty, $kind:ident, $variant:ident, $wide:ty) => {
        impl FieldValue for $ty {
            fn field_kind() -> FieldKind {
                FieldKind::$kind
            }
            fn to_value(&self) -> Value {
                Value::$variant(*self as $wide)
            }
            fn from_value(value: Value) -> Result<Self, Error> {
                match value {
                    Value::$variant(v) => <$ty>::try_from(v).map_err(|_| {
                        codec_err(concat!("integer out of range for ", stringify!($ty)))
                    }),
                    _ => Err(codec_err(concat!("expected ", stringify!($ty)))),
                }
            }
        }
        impl_codec_via_field_value!($ty);
    };
}

impl_int_field!(i8, I64, I64, i64);
impl_int_field!(i16, I64, I64, i64);
impl_int_field!(i32, I64, I64, i64);
impl_int_field!(i64, I64, I64, i64);
impl_int_field!(u8, U64, U64, u64);
impl_int_field!(u16, U64, U64, u64);
impl_int_field!(u32, U64, U64, u64);
impl_int_field!(u64, U64, U64, u64);

impl FieldValue for f32 {
    fn field_kind() -> FieldKind {
        FieldKind::F64
    }
    fn to_value(&self) -> Value {
        Value::F64(f64::from(*self))
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::F64(v) => Ok(v as f32),
            _ => Err(codec_err("expected f32")),
        }
    }
}
impl_codec_via_field_value!(f32);

impl FieldValue for f64 {
    fn field_kind() -> FieldKind {
        FieldKind::F64
    }
    fn to_value(&self) -> Value {
        Value::F64(*self)
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::F64(v) => Ok(v),
            _ => Err(codec_err("expected f64")),
        }
    }
}
impl_codec_via_field_value!(f64);

impl FieldValue for String {
    fn field_kind() -> FieldKind {
        FieldKind::String
    }
    fn to_value(&self) -> Value {
        Value::String(self.clone())
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::String(v) => Ok(v),
            _ => Err(codec_err("expected string")),
        }
    }
}
impl_codec_via_field_value!(String);

impl FieldValue for Vec<u8> {
    fn field_kind() -> FieldKind {
        FieldKind::Bytes
    }
    fn to_value(&self) -> Value {
        Value::Bytes(self.clone())
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::Bytes(v) => Ok(v),
            _ => Err(codec_err("expected bytes")),
        }
    }
}
impl_codec_via_field_value!(Vec<u8>);

impl<T: FieldValue> FieldValue for Option<T> {
    fn field_kind() -> FieldKind {
        T::field_kind()
    }
    fn nullable() -> bool {
        true
    }
    fn to_value(&self) -> Value {
        match self {
            Some(v) => v.to_value(),
            None => Value::Null,
        }
    }
    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::Null => Ok(None),
            other => Ok(Some(T::from_value(other)?)),
        }
    }
}

impl<T: FieldValue> Codec for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        self.to_value().encode_raw(out);
        Ok(())
    }

    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let value = Value::decode(bytes)?;
        Self::from_value(value)
    }
}

fn take_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, Error> {
    let Some(&b) = bytes.get(*pos) else {
        return Err(codec_err("unexpected end of buffer"));
    };
    *pos += 1;
    Ok(b)
}

fn take_array<const N: usize>(bytes: &[u8], pos: &mut usize) -> Result<[u8; N], Error> {
    if *pos + N > bytes.len() {
        return Err(codec_err("unexpected end of buffer"));
    }
    let mut arr = [0u8; N];
    arr.copy_from_slice(&bytes[*pos..*pos + N]);
    *pos += N;
    Ok(arr)
}

fn take_len_prefixed<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<&'a [u8], Error> {
    let len = u32::from_le_bytes(take_array::<4>(bytes, pos)?) as usize;
    if *pos + len > bytes.len() {
        return Err(codec_err("truncated length-prefixed slice"));
    }
    let slice = &bytes[*pos..*pos + len];
    *pos += len;
    Ok(slice)
}

pub(crate) fn codec_err(detail: &str) -> Error {
    Error::Codec {
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::Value;

    #[test]
    fn ordered_encoding_matches_i64_order() {
        let nums = [i64::MIN, -1000, -1, 0, 1, 42, i64::MAX];
        for pair in nums.windows(2) {
            let mut a = Vec::new();
            let mut b = Vec::new();
            Value::I64(pair[0]).encode_ordered(&mut a);
            Value::I64(pair[1]).encode_ordered(&mut b);
            assert!(a < b);
        }
    }

    #[test]
    fn ordered_encoding_matches_f64_order() {
        let nums = [
            f64::NEG_INFINITY,
            -10.5,
            -0.0,
            0.0,
            0.5,
            99.9,
            f64::INFINITY,
        ];
        for pair in nums.windows(2) {
            let mut a = Vec::new();
            let mut b = Vec::new();
            Value::F64(pair[0]).encode_ordered(&mut a);
            Value::F64(pair[1]).encode_ordered(&mut b);
            assert!(a < b);
        }
    }

    #[test]
    fn ordered_encoding_preserves_strings_with_nul() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        Value::String("a\0b".into()).encode_ordered(&mut a);
        Value::String("a\0c".into()).encode_ordered(&mut b);
        assert!(a < b);
    }
}
