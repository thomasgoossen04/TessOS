//! ORM model traits, schema metadata, primary keys, and typed column descriptors.

use std::marker::PhantomData;

use crate::codec::{FieldKind, FieldValue, Value, codec_err, decode_row, encode_row};
use crate::error::Error;
use crate::orm::Filter;

/// Index configuration for a `Model` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexKind {
    None,
    Index,
    Unique,
}

impl IndexKind {
    pub(crate) fn to_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Index => 1,
            Self::Unique => 2,
        }
    }

    pub(crate) fn from_u8(byte: u8) -> Result<Self, Error> {
        match byte {
            0 => Ok(Self::None),
            1 => Ok(Self::Index),
            2 => Ok(Self::Unique),
            _ => Err(codec_err("unknown index kind tag")),
        }
    }
}

/// Metadata describing one column of a `Model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDef {
    pub name: &'static str,
    pub kind: FieldKind,
    pub nullable: bool,
    pub index: IndexKind,
    pub is_id: bool,
}

/// Metadata describing a `Model`'s table and columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableSchema {
    pub table: &'static str,
    pub fields: &'static [FieldDef],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredFieldDef {
    pub(crate) name: String,
    pub(crate) kind: FieldKind,
    pub(crate) nullable: bool,
    pub(crate) index: IndexKind,
    pub(crate) is_id: bool,
}

pub(crate) fn encode_schema(schema: &TableSchema) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(schema.fields.len() as u16).to_le_bytes());
    for field in schema.fields {
        out.extend_from_slice(&(field.name.len() as u16).to_le_bytes());
        out.extend_from_slice(field.name.as_bytes());
        out.push(field.kind.to_u8());
        out.push(u8::from(field.nullable));
        out.push(field.index.to_u8());
        out.push(u8::from(field.is_id));
    }
    out
}

pub(crate) fn decode_schema(bytes: &[u8]) -> Result<Vec<StoredFieldDef>, Error> {
    if bytes.len() < 2 {
        return Err(codec_err("truncated schema header"));
    }
    let count = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
    let mut pos = 2;
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        if pos + 2 > bytes.len() {
            return Err(codec_err("truncated schema field name length"));
        }
        let name_len = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 2;
        if pos + name_len + 4 > bytes.len() {
            return Err(codec_err("truncated schema field"));
        }
        let name = std::str::from_utf8(&bytes[pos..pos + name_len])
            .map_err(|_| codec_err("invalid utf-8 in schema field name"))?
            .to_owned();
        pos += name_len;
        let kind = FieldKind::from_u8(bytes[pos])?;
        let nullable = bytes[pos + 1] != 0;
        let index = IndexKind::from_u8(bytes[pos + 2])?;
        let is_id = bytes[pos + 3] != 0;
        pos += 4;
        fields.push(StoredFieldDef {
            name,
            kind,
            nullable,
            index,
            is_id,
        });
    }
    Ok(fields)
}

/// Primary key type supported by ORM tables.
pub trait Id: Sized + Clone + PartialEq {
    fn is_unset(&self) -> bool {
        false
    }

    fn from_auto(_seq: u64) -> Option<Self> {
        None
    }

    fn to_value(&self) -> Value;

    fn encode_key(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.to_value().encode_ordered(&mut out);
        out
    }
}

impl Id for u64 {
    fn is_unset(&self) -> bool {
        *self == 0
    }

    fn from_auto(seq: u64) -> Option<Self> {
        Some(seq)
    }

    fn to_value(&self) -> Value {
        Value::U64(*self)
    }
}

impl Id for i64 {
    fn to_value(&self) -> Value {
        Value::I64(*self)
    }
}

impl Id for String {
    fn to_value(&self) -> Value {
        Value::String(self.clone())
    }
}

/// A struct stored as rows in a `Store` table.
pub trait Model: Sized {
    type Id: Id;

    fn schema() -> TableSchema;
    fn id(&self) -> Self::Id;
    fn set_id(&mut self, id: Self::Id);
    fn to_fields(&self) -> Vec<(&'static str, Value)>;
    fn from_fields(fields: &[(String, Value)]) -> Result<Self, Error>;

    fn field_value(&self, name: &str) -> Option<Value> {
        self.to_fields()
            .into_iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v)
    }

    fn encode_model(&self) -> Vec<u8> {
        let fields = self.to_fields();
        encode_row(&fields)
    }

    fn decode_model(bytes: &[u8]) -> Result<Self, Error> {
        let fields = decode_row(bytes)?;
        Self::from_fields(&fields)
    }
}

/// Typed handle to one column of `T`, used to build compile-time-checked `Filter` values.
pub struct Field<T, V> {
    name: &'static str,
    _marker: PhantomData<fn() -> (T, V)>,
}

impl<T, V> Clone for Field<T, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, V> Copy for Field<T, V> {}

impl<T, V> Field<T, V> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _marker: PhantomData,
        }
    }

    pub const fn name(self) -> &'static str {
        self.name
    }
}

/// Argument accepted by `Field` comparisons (`18` infers `u32`, `"alice"` matches `String`).
pub trait FieldArg<V> {
    fn into_field_value(self) -> Value;
}

impl<V: FieldValue> FieldArg<V> for V {
    fn into_field_value(self) -> Value {
        self.to_value()
    }
}

impl FieldArg<String> for &str {
    fn into_field_value(self) -> Value {
        Value::String(self.to_owned())
    }
}

impl FieldArg<Vec<u8>> for &[u8] {
    fn into_field_value(self) -> Value {
        Value::Bytes(self.to_vec())
    }
}

impl FieldArg<Option<String>> for &str {
    fn into_field_value(self) -> Value {
        Value::String(self.to_owned())
    }
}

impl<T, V: FieldValue> Field<T, V> {
    pub fn eq(self, value: impl FieldArg<V>) -> Filter {
        Filter::Eq(self.name.to_owned(), value.into_field_value())
    }

    pub fn ne(self, value: impl FieldArg<V>) -> Filter {
        Filter::Ne(self.name.to_owned(), value.into_field_value())
    }

    pub fn lt(self, value: impl FieldArg<V>) -> Filter {
        Filter::Lt(self.name.to_owned(), value.into_field_value())
    }

    pub fn le(self, value: impl FieldArg<V>) -> Filter {
        Filter::Le(self.name.to_owned(), value.into_field_value())
    }

    pub fn gt(self, value: impl FieldArg<V>) -> Filter {
        Filter::Gt(self.name.to_owned(), value.into_field_value())
    }

    pub fn ge(self, value: impl FieldArg<V>) -> Filter {
        Filter::Ge(self.name.to_owned(), value.into_field_value())
    }
}

impl<T> Field<T, String> {
    pub fn starts_with(self, prefix: impl Into<String>) -> Filter {
        Filter::StartsWith(self.name.to_owned(), prefix.into())
    }

    pub fn contains(self, needle: impl Into<String>) -> Filter {
        Filter::Contains(self.name.to_owned(), needle.into())
    }
}

impl<T, V> Field<T, Option<V>> {
    pub fn is_null(self) -> Filter {
        Filter::IsNull(self.name.to_owned())
    }

    pub fn is_not_null(self) -> Filter {
        Filter::IsNotNull(self.name.to_owned())
    }
}

/// Looks up a field by name inside a decoded row slice (used by `#[derive(Model)]`).
#[doc(hidden)]
pub fn find_field<'a>(fields: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}
