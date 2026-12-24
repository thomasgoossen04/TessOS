//! JSON schemas derived from Rust types, for tool parameters and structured output. The shapes
//! follow the strict subset model servers accept: every object lists all its properties as
//! required and allows no others, and an `Option` is a union with `null`.

use crate::JsonValue;

/// A type with a JSON schema. `#[derive(Schema)]` writes it for structs with named fields (doc
/// comments become descriptions) and for enums of unit variants (a string enum).
pub trait Schema {
    fn schema() -> JsonValue;
}

/// The schema of an object with the given `(name, description, schema)` properties, all
/// required. Empty descriptions are left out. `#[derive(Schema)]` expands to a call of this.
pub fn object_schema(description: &str, properties: Vec<(&str, &str, JsonValue)>) -> JsonValue {
    let mut names = Vec::with_capacity(properties.len());
    let mut members = Vec::with_capacity(properties.len());
    for (name, about, mut schema) in properties {
        let about = clean_doc(about);
        if !about.is_empty() {
            schema.set("description", about.into());
        }
        names.push(JsonValue::from(name));
        members.push((name.to_string(), schema));
    }
    let mut schema = JsonValue::object([("type", "object".into())]);
    add_description(&mut schema, description);
    schema.set("properties", JsonValue::Object(members));
    schema.set("required", JsonValue::Array(names));
    schema.set("additionalProperties", false.into());
    schema
}

/// The schema of a string that is one of `variants`. `#[derive(Schema)]` on an enum of unit
/// variants expands to a call of this.
pub fn enum_schema(description: &str, variants: &[&str]) -> JsonValue {
    let mut schema = JsonValue::object([("type", "string".into())]);
    add_description(&mut schema, description);
    schema.set(
        "enum",
        JsonValue::Array(variants.iter().map(|v| JsonValue::from(*v)).collect()),
    );
    schema
}

fn add_description(schema: &mut JsonValue, description: &str) {
    let description = clean_doc(description);
    if !description.is_empty() {
        schema.set("description", description.into());
    }
}

/// Joins the lines of a doc comment into one paragraph.
fn clean_doc(doc: &str) -> String {
    doc.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn typed(name: &str) -> JsonValue {
    JsonValue::object([("type", name.into())])
}

impl Schema for bool {
    fn schema() -> JsonValue {
        typed("boolean")
    }
}

impl Schema for String {
    fn schema() -> JsonValue {
        typed("string")
    }
}

macro_rules! schema_for {
    ($name:literal: $($ty:ty),*) => {
        $(impl Schema for $ty {
            fn schema() -> JsonValue {
                typed($name)
            }
        })*
    };
}

schema_for!("integer": i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);
schema_for!("number": f32, f64);

impl<T: Schema> Schema for Option<T> {
    fn schema() -> JsonValue {
        JsonValue::object([("anyOf", JsonValue::Array(vec![T::schema(), typed("null")]))])
    }
}

impl<T: Schema> Schema for Vec<T> {
    fn schema() -> JsonValue {
        JsonValue::object([("type", "array".into()), ("items", T::schema())])
    }
}

impl<T: Schema, const N: usize> Schema for [T; N] {
    fn schema() -> JsonValue {
        let mut schema = Vec::<T>::schema();
        schema.set("minItems", (N as u64).into());
        schema.set("maxItems", (N as u64).into());
        schema
    }
}

impl<T: Schema> Schema for Box<T> {
    fn schema() -> JsonValue {
        T::schema()
    }
}

#[cfg(test)]
mod tests {
    use super::{Schema, enum_schema, object_schema};

    #[test]
    fn options_are_nullable_unions() {
        assert_eq!(
            Option::<u32>::schema().to_string(),
            r#"{"anyOf":[{"type":"integer"},{"type":"null"}]}"#
        );
    }

    #[test]
    fn objects_require_every_property() {
        let schema = object_schema(
            " A point.\n More text.",
            vec![
                ("x", " Across. ", f64::schema()),
                ("tags", "", Vec::<String>::schema()),
            ],
        );
        assert_eq!(
            schema.to_string(),
            concat!(
                r#"{"type":"object","description":"A point. More text.","properties":{"#,
                r#""x":{"type":"number","description":"Across."},"#,
                r#""tags":{"type":"array","items":{"type":"string"}}},"#,
                r#""required":["x","tags"],"additionalProperties":false}"#
            )
        );
    }

    #[test]
    fn enums_are_string_sets() {
        assert_eq!(
            enum_schema("", &["A", "B"]).to_string(),
            r#"{"type":"string","enum":["A","B"]}"#
        );
    }

    #[test]
    fn arrays_have_fixed_length() {
        assert_eq!(
            <[u8; 3]>::schema().to_string(),
            r#"{"type":"array","items":{"type":"integer"},"minItems":3,"maxItems":3}"#
        );
    }
}
