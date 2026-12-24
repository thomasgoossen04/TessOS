//! Plain data that passes between Lua, the IPC sockets and the compositor.

use std::fmt::Write;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum Value {
    #[default]
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

static NIL: Value = Value::Nil;

impl Value {
    /// The member `key`, or `Nil`.
    pub(crate) fn get(&self, key: &str) -> &Value {
        match self {
            Value::Map(members) => members
                .iter()
                .find(|(name, _)| name == key)
                .map_or(&NIL, |(_, value)| value),
            _ => &NIL,
        }
    }

    pub(crate) fn is_nil(&self) -> bool {
        *self == Value::Nil
    }

    pub(crate) fn items(&self) -> &[Value] {
        match self {
            Value::List(items) => items,
            _ => &[],
        }
    }

    pub(crate) fn members(&self) -> &[(String, Value)] {
        match self {
            Value::Map(members) => members,
            _ => &[],
        }
    }

    pub(crate) fn str(&self) -> Option<&str> {
        match self {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    /// A string or a number as text, the way Lua converts one.
    pub(crate) fn text(&self) -> Option<String> {
        match self {
            Value::Str(text) => Some(text.clone()),
            Value::Int(n) => Some(n.to_string()),
            Value::Num(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub(crate) fn num(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Num(n) => Some(*n),
            Value::Bool(on) => Some(f64::from(*on)),
            Value::Str(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    pub(crate) fn int(&self) -> Option<i32> {
        self.num().map(|n| n.round() as i32)
    }

    pub(crate) fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(on) => Some(*on),
            Value::Int(n) => Some(*n != 0),
            Value::Num(n) => Some(*n != 0.),
            Value::Str(text) => match text.as_str() {
                "true" | "yes" | "on" | "1" => Some(true),
                "false" | "no" | "off" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub(crate) fn json(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Value::Nil => out.push_str("null"),
            Value::Bool(on) => out.push_str(if *on { "true" } else { "false" }),
            Value::Int(n) => drop(write!(out, "{n}")),
            Value::Num(n) if n.is_finite() => drop(write!(out, "{n}")),
            Value::Num(_) => out.push('0'),
            Value::Str(text) => quote(text, out),
            Value::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Value::Map(members) => {
                out.push('{');
                for (i, (key, value)) in members.iter().enumerate() {
                    out.push_str(if i > 0 { ",\n    " } else { "\n    " });
                    quote(key, out);
                    out.push_str(": ");
                    value.write(out);
                }
                out.push_str("\n}");
            }
        }
    }
}

fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => drop(write!(out, "\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

impl From<bool> for Value {
    fn from(on: bool) -> Value {
        Value::Bool(on)
    }
}
impl From<i32> for Value {
    fn from(n: i32) -> Value {
        Value::Int(n.into())
    }
}
impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Int(n)
    }
}
impl From<f64> for Value {
    fn from(n: f64) -> Value {
        Value::Num(n)
    }
}
impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Str(text.into())
    }
}
impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Str(text)
    }
}
impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Value {
        Value::List(items)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Value {
        value.map_or(Value::Nil, Into::into)
    }
}

/// `map! { "x" => 1, "y" => true }`
macro_rules! map {
    ($($key:expr => $value:expr),* $(,)?) => {
        $crate::value::Value::Map(vec![$(($key.to_string(), $crate::value::Value::from($value))),*])
    };
}
pub(crate) use map;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_escapes_what_it_must() {
        let value = map! { "title" => "a \"b\"\\\n\u{1}", "at" => vec![Value::Int(1), 2.5.into()], "none" => Value::Nil };
        assert_eq!(
            value.json(),
            "{\n    \"title\": \"a \\\"b\\\"\\\\\\n\\u0001\",\n    \"at\": [1, 2.5],\n    \"none\": null\n}"
        );
    }

    #[test]
    fn members_convert_as_configs_write_them() {
        let value = map! { "on" => "true", "size" => "12", "scale" => 1.5 };
        assert_eq!(value.get("on").bool(), Some(true));
        assert_eq!(value.get("size").int(), Some(12));
        assert_eq!(value.get("scale").num(), Some(1.5));
        assert!(value.get("missing").is_nil());
    }
}
