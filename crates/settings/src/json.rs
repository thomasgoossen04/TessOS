//! Reading and changing Syncthing's JSON by path. Its configuration is kept as it came, so settings
//! this page doesn't know stay as they are.

use g1::llm::JsonValue;

/// The value at `path`, whose parts are member names or places in a list, separated by dots.
pub(crate) fn at<'a>(value: &'a JsonValue, path: &str) -> Option<&'a JsonValue> {
    path.split('.').try_fold(value, |value, part| match value {
        JsonValue::Array(items) => items.get(part.parse::<usize>().ok()?),
        value => value.get(part),
    })
}

pub(crate) fn at_mut<'a>(value: &'a mut JsonValue, path: &str) -> Option<&'a mut JsonValue> {
    path.split('.').try_fold(value, |value, part| match value {
        JsonValue::Array(items) => items.get_mut(part.parse::<usize>().ok()?),
        JsonValue::Object(members) => members
            .iter_mut()
            .find(|(name, _)| name == part)
            .map(|(_, value)| value),
        _ => None,
    })
}

/// Sets the value at `path`, making the objects on the way there.
pub(crate) fn put(value: &mut JsonValue, path: &str, new: JsonValue) {
    let Some((parent, name)) = path.rsplit_once('.') else {
        if let (JsonValue::Array(items), Ok(i)) = (&mut *value, path.parse::<usize>()) {
            if let Some(item) = items.get_mut(i) {
                *item = new;
            }
        } else {
            if !matches!(value, JsonValue::Object(_)) {
                *value = JsonValue::Object(Vec::new());
            }
            value.set(path, new);
        }
        return;
    };
    if !matches!(
        at(value, parent),
        Some(JsonValue::Object(_) | JsonValue::Array(_))
    ) {
        put(value, parent, JsonValue::Object(Vec::new()));
    }
    if let Some(parent) = at_mut(value, parent) {
        put(parent, name, new);
    }
}

pub(crate) fn text<'a>(value: &'a JsonValue, path: &str) -> &'a str {
    at(value, path)
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
}

pub(crate) fn number(value: &JsonValue, path: &str) -> f64 {
    at(value, path)
        .and_then(JsonValue::as_f64)
        .unwrap_or_default()
}

pub(crate) fn flag(value: &JsonValue, path: &str) -> bool {
    at(value, path)
        .and_then(JsonValue::as_bool)
        .unwrap_or_default()
}

pub(crate) fn list<'a>(value: &'a JsonValue, path: &str) -> &'a [JsonValue] {
    at(value, path).map(JsonValue::items).unwrap_or_default()
}

/// The strings of a list.
pub(crate) fn strings(value: &JsonValue, path: &str) -> Vec<String> {
    list(value, path)
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn members(value: &JsonValue) -> &[(String, JsonValue)] {
    match value {
        JsonValue::Object(members) => members,
        _ => &[],
    }
}

/// The items of the list at `path`, to change; an empty list is made where there is none.
pub(crate) fn items_mut<'a>(value: &'a mut JsonValue, path: &str) -> &'a mut Vec<JsonValue> {
    if !matches!(at(value, path), Some(JsonValue::Array(_))) {
        put(value, path, JsonValue::Array(Vec::new()));
    }
    match at_mut(value, path) {
        Some(JsonValue::Array(items)) => items,
        _ => unreachable!("a list was put there"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_reach_into_objects_and_lists() {
        let mut value = JsonValue::parse(r#"{"a":{"b":[{"c":1},{"c":2}]},"d":"x"}"#).expect("json");
        assert_eq!(number(&value, "a.b.1.c"), 2.0);
        assert_eq!(text(&value, "d.e"), "");
        put(&mut value, "a.b.0.c", 5u64.into());
        put(&mut value, "a.new.deep", true.into());
        put(&mut value, "a.b.7.c", true.into());
        items_mut(&mut value, "list").push("one".into());
        assert_eq!(
            value.to_string(),
            r#"{"a":{"b":[{"c":5},{"c":2}],"new":{"deep":true}},"d":"x","list":["one"]}"#
        );
    }
}
