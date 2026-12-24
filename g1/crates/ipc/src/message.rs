//! The `Message` trait and its binary format: integers and floats as fixed-width little-endian,
//! lengths and enum tags as LEB128 varints, fields in declaration order with no names or padding.
//! `Decoder` reads that format back and never trusts a length: every length is checked against the
//! bytes left, and nesting through `Vec`, `Box` and maps is capped at `MAX_DEPTH`, so a hostile peer
//! can't make the decoder allocate or recurse beyond what its message size allows.

use std::collections::BTreeMap;

use crate::error::Error;

const MAX_DEPTH: u32 = 128;

/// A value that can be sent over a connection. Derive it with `#[derive(Message)]`.
pub trait Message: Sized {
    /// Appends the value's encoding to `out`.
    fn encode(&self, out: &mut Vec<u8>);

    /// Reads one value from `input`, leaving the bytes after it.
    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error>;

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }

    /// Decodes a value that must use all of `bytes`.
    fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = Decoder::new(bytes);
        let value = Self::decode(&mut input)?;
        if input.remaining() != 0 {
            return Err(decode_err(format!("{} bytes left over", input.remaining())));
        }
        Ok(value)
    }

    /// Encodes the items of a `Vec<Self>` after its length; `u8` copies them in one go.
    #[doc(hidden)]
    fn encode_items(items: &[Self], out: &mut Vec<u8>) {
        for item in items {
            item.encode(out);
        }
    }

    /// Decodes `len` items of a `Vec<Self>`; `u8` copies them in one go.
    #[doc(hidden)]
    fn decode_items(input: &mut Decoder<'_>, len: usize) -> Result<Vec<Self>, Error> {
        let mut items = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            items.push(Self::decode(input)?);
        }
        Ok(items)
    }
}

/// Reads encoded values out of a byte slice.
pub struct Decoder<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: u32,
}

impl<'a> Decoder<'a> {
    pub fn new(bytes: &'a [u8]) -> Decoder<'a> {
        Decoder {
            bytes,
            pos: 0,
            depth: 0,
        }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    /// The next `n` bytes, or an error if fewer are left.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.remaining() {
            return Err(decode_err(format!(
                "needs {n} bytes, {} left",
                self.remaining()
            )));
        }
        let slice = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    /// A length prefix. It counts items that are assumed to take at least one byte each, so a
    /// length above the bytes left is an error.
    pub fn read_len(&mut self) -> Result<usize, Error> {
        let len = self.varint()?;
        if len > self.remaining() as u64 {
            return Err(decode_err(format!(
                "length {len} exceeds the {} bytes left",
                self.remaining()
            )));
        }
        Ok(len as usize)
    }

    #[doc(hidden)]
    pub fn tag(&mut self) -> Result<u32, Error> {
        u32::try_from(self.varint()?).map_err(|_| decode_err("enum tag out of range".into()))
    }

    #[doc(hidden)]
    pub fn unknown_variant(&self, ty: &str, tag: u32) -> Error {
        decode_err(format!("unknown variant {tag} of `{ty}`"))
    }

    fn varint(&mut self) -> Result<u64, Error> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.take(1)?[0];
            let bits = u64::from(byte & 0x7f);
            if shift == 63 && bits > 1 {
                return Err(decode_err("varint overflows u64".into()));
            }
            value |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(decode_err("varint is longer than 10 bytes".into()))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self
            .take(N)?
            .try_into()
            .expect("take returns exactly N bytes"))
    }

    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth >= MAX_DEPTH {
            return Err(decode_err(format!("nested deeper than {MAX_DEPTH} levels")));
        }
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        result
    }
}

pub(crate) fn decode_err(detail: String) -> Error {
    Error::Decode { detail }
}

fn encode_varint(mut value: u64, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn encode_len(len: usize, out: &mut Vec<u8>) {
    encode_varint(len as u64, out);
}

#[doc(hidden)]
pub fn encode_tag(tag: u32, out: &mut Vec<u8>) {
    encode_varint(u64::from(tag), out);
}

macro_rules! impl_number {
    ($($ty:ty),*) => {$(
        impl Message for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }

            fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
                Ok(<$ty>::from_le_bytes(input.array()?))
            }
        }
    )*};
}

impl Message for u8 {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(*self);
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        Ok(input.take(1)?[0])
    }

    fn encode_items(items: &[Self], out: &mut Vec<u8>) {
        out.extend_from_slice(items);
    }

    fn decode_items(input: &mut Decoder<'_>, len: usize) -> Result<Vec<Self>, Error> {
        Ok(input.take(len)?.to_vec())
    }
}

impl_number!(u16, u32, u64, u128, i8, i16, i32, i64, i128, f32, f64);

impl Message for usize {
    fn encode(&self, out: &mut Vec<u8>) {
        (*self as u64).encode(out);
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        usize::try_from(u64::decode(input)?).map_err(|_| decode_err("usize out of range".into()))
    }
}

impl Message for isize {
    fn encode(&self, out: &mut Vec<u8>) {
        (*self as i64).encode(out);
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        isize::try_from(i64::decode(input)?).map_err(|_| decode_err("isize out of range".into()))
    }
}

impl Message for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        match input.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            byte => Err(decode_err(format!("invalid bool byte {byte}"))),
        }
    }
}

impl Message for char {
    fn encode(&self, out: &mut Vec<u8>) {
        u32::from(*self).encode(out);
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        let code = u32::decode(input)?;
        char::from_u32(code).ok_or_else(|| decode_err(format!("invalid char {code:#x}")))
    }
}

impl Message for () {
    fn encode(&self, _out: &mut Vec<u8>) {}

    fn decode(_input: &mut Decoder<'_>) -> Result<Self, Error> {
        Ok(())
    }
}

impl Message for String {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_len(self.len(), out);
        out.extend_from_slice(self.as_bytes());
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        let len = input.read_len()?;
        let bytes = input.take(len)?;
        let text = std::str::from_utf8(bytes).map_err(|_| decode_err("invalid utf-8".into()))?;
        Ok(text.to_owned())
    }
}

impl<T: Message> Message for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_len(self.len(), out);
        T::encode_items(self, out);
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        let len = input.read_len()?;
        input.nested(|input| T::decode_items(input, len))
    }
}

impl<T: Message, const N: usize> Message for [T; N] {
    fn encode(&self, out: &mut Vec<u8>) {
        for item in self {
            item.encode(out);
        }
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        let mut items = Vec::with_capacity(N);
        for _ in 0..N {
            items.push(T::decode(input)?);
        }
        Ok(items
            .try_into()
            .unwrap_or_else(|_| unreachable!("exactly N items were decoded")))
    }
}

impl<T: Message> Message for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(value) => {
                out.push(1);
                value.encode(out);
            }
        }
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        match input.take(1)?[0] {
            0 => Ok(None),
            1 => Ok(Some(T::decode(input)?)),
            byte => Err(decode_err(format!("invalid Option tag {byte}"))),
        }
    }
}

impl<T: Message, E: Message> Message for Result<T, E> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Ok(value) => {
                out.push(0);
                value.encode(out);
            }
            Err(error) => {
                out.push(1);
                error.encode(out);
            }
        }
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        match input.take(1)?[0] {
            0 => Ok(Ok(T::decode(input)?)),
            1 => Ok(Err(E::decode(input)?)),
            byte => Err(decode_err(format!("invalid Result tag {byte}"))),
        }
    }
}

impl<T: Message> Message for Box<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        (**self).encode(out);
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        input.nested(|input| T::decode(input).map(Box::new))
    }
}

impl<K: Message + Ord, V: Message> Message for BTreeMap<K, V> {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_len(self.len(), out);
        for (key, value) in self {
            key.encode(out);
            value.encode(out);
        }
    }

    fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
        let len = input.read_len()?;
        input.nested(|input| {
            let mut map = BTreeMap::new();
            for _ in 0..len {
                let key = K::decode(input)?;
                map.insert(key, V::decode(input)?);
            }
            Ok(map)
        })
    }
}

macro_rules! impl_tuple {
    ($($name:ident),+) => {
        impl<$($name: Message),+> Message for ($($name,)+) {
            #[allow(non_snake_case)]
            fn encode(&self, out: &mut Vec<u8>) {
                let ($($name,)+) = self;
                $($name.encode(out);)+
            }

            fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
                Ok(($($name::decode(input)?,)+))
            }
        }
    };
}

impl_tuple!(A);
impl_tuple!(A, B);
impl_tuple!(A, B, C);
impl_tuple!(A, B, C, D);

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Message + PartialEq + std::fmt::Debug>(value: T) {
        let bytes = value.to_bytes();
        assert_eq!(T::from_bytes(&bytes).expect("decodes"), value);
    }

    #[test]
    fn scalars_round_trip() {
        round_trip(0xdead_beef_u32);
        round_trip(-7i64);
        round_trip(u128::MAX);
        round_trip(1.5f64);
        round_trip(true);
        round_trip('é');
        round_trip(usize::MAX);
        round_trip(());
    }

    #[test]
    fn containers_round_trip() {
        round_trip(String::from("hello"));
        round_trip(vec![1u16, 2, 3]);
        round_trip(Some(vec![String::new(), "x".into()]));
        round_trip(None::<u8>);
        round_trip(Ok::<u8, String>(3));
        round_trip(Err::<u8, String>("no".into()));
        round_trip(Box::new(9u8));
        round_trip([1u8, 2, 3, 4]);
        round_trip((1u8, String::from("a"), -2i32, false));
        round_trip(BTreeMap::from([(1u32, "a".to_string()), (2, "b".into())]));
    }

    #[test]
    fn varints_cover_the_full_range() {
        for value in [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX] {
            let mut out = Vec::new();
            encode_varint(value, &mut out);
            assert_eq!(Decoder::new(&out).varint().expect("decodes"), value);
        }
    }

    #[test]
    fn huge_length_prefix_is_rejected_without_allocating() {
        let mut bytes = Vec::new();
        encode_varint(u64::MAX / 2, &mut bytes);
        assert!(matches!(
            Vec::<u64>::from_bytes(&bytes),
            Err(Error::Decode { .. })
        ));
        assert!(matches!(
            String::from_bytes(&bytes),
            Err(Error::Decode { .. })
        ));
    }

    #[test]
    fn deep_nesting_is_rejected() {
        #[derive(Debug)]
        enum Tree {
            Leaf,
            Node(Box<Tree>),
        }
        impl Message for Tree {
            fn encode(&self, out: &mut Vec<u8>) {
                match self {
                    Tree::Leaf => encode_tag(0, out),
                    Tree::Node(child) => {
                        encode_tag(1, out);
                        child.encode(out);
                    }
                }
            }
            fn decode(input: &mut Decoder<'_>) -> Result<Self, Error> {
                match input.tag()? {
                    0 => Ok(Tree::Leaf),
                    1 => Ok(Tree::Node(Box::decode(input)?)),
                    tag => Err(input.unknown_variant("Tree", tag)),
                }
            }
        }
        let mut chain = vec![1u8; 100_000];
        chain.push(0);
        assert!(matches!(
            Tree::from_bytes(&chain),
            Err(Error::Decode { .. })
        ));
        let mut shallow = vec![1u8; 100];
        shallow.push(0);
        assert!(Tree::from_bytes(&shallow).is_ok());
    }

    #[test]
    fn trailing_bytes_are_an_error() {
        assert!(matches!(u8::from_bytes(&[1, 2]), Err(Error::Decode { .. })));
    }

    #[test]
    fn truncated_input_is_an_error() {
        assert!(matches!(
            u32::from_bytes(&[1, 2]),
            Err(Error::Decode { .. })
        ));
        assert!(matches!(bool::from_bytes(&[2]), Err(Error::Decode { .. })));
    }
}
