//! Just enough JSON to merge objects and to indent: values stay as the text they were written as.

/// A key, with its quotes, and the text of its value.
pub(crate) type Field<'a> = (&'a str, &'a str);

/// The fields of a text that is one object.
pub(crate) fn object(text: &str) -> Option<Vec<Field<'_>>> {
    let mut rest = text.trim().strip_prefix('{')?.trim_start();
    let mut fields = Vec::new();
    loop {
        if let Some(after) = rest.strip_prefix('}') {
            return after.is_empty().then_some(fields);
        }
        let key_end = string_end(rest)?;
        let key = &rest[..key_end];
        rest = rest[key_end..].trim_start().strip_prefix(':')?.trim_start();
        let end = value_end(rest)?;
        fields.push((key, rest[..end].trim_end()));
        rest = rest[end..].trim_start();
        match rest.strip_prefix(',') {
            Some(after) => rest = after.trim_start(),
            None if rest.starts_with('}') => {}
            None => return None,
        }
    }
}

/// The length of the string that `text` starts with.
fn string_end(text: &str) -> Option<usize> {
    let mut bytes = text.bytes().enumerate();
    if bytes.next()?.1 != b'"' {
        return None;
    }
    while let Some((at, byte)) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            b'"' => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// The length of the value that `text` starts with.
fn value_end(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = 0;
    while at < text.len() {
        match text.as_bytes()[at] {
            b'"' => {
                at += string_end(&text[at..])?;
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth > 0 => depth -= 1,
            b'}' | b']' | b',' if depth == 0 => break,
            _ => {}
        }
        at += 1;
    }
    (at > 0 && depth == 0).then_some(at)
}

/// `base` with the fields of `over` replacing its own, object by object.
pub(crate) fn merge(base: &[Field], over: &[Field]) -> String {
    let mut out = String::from("{");
    let kept = base
        .iter()
        .filter(|(key, _)| !over.iter().any(|(k, _)| k == key));
    for &(key, value) in kept {
        push(&mut out, key, value);
    }
    for (at, &(key, value)) in over.iter().enumerate() {
        if over[at + 1..].iter().any(|(k, _)| *k == key) {
            continue;
        }
        let old = base.iter().find(|(k, _)| *k == key);
        match (old.and_then(|(_, old)| object(old)), object(value)) {
            (Some(old), Some(new)) => push(&mut out, key, &merge(&old, &new)),
            _ => push(&mut out, key, value),
        }
    }
    out.push('}');
    out
}

fn push(out: &mut String, key: &str, value: &str) {
    if out.len() > 1 {
        out.push(',');
    }
    out.push_str(key);
    out.push(':');
    out.push_str(value);
}

/// Puts each member of compact JSON on its own line.
pub(crate) fn pretty(json: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    let mut chars = json.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            in_string = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '{' | '[' => {
                out.push(c);
                if let Some(close) = chars.next_if(|&n| n == '}' || n == ']') {
                    out.push(close);
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => {
                in_string = c == '"';
                out.push(c);
            }
        }
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_replaces_fields_and_descends_into_objects() {
        let base = object(r#"{"a":1,"o":{"x":1,"y":[1,2]},"s":"}"}"#).expect("object");
        let over = object(r#" { "o" : { "x" : 2 } , "a" : "b,\"}" , } "#).expect("object");
        assert_eq!(
            merge(&base, &over),
            r#"{"s":"}","o":{"y":[1,2],"x":2},"a":"b,\"}"}"#
        );
    }

    #[test]
    fn only_a_whole_object_is_accepted() {
        for text in ["", "[1]", "{", r#"{"a":}"#, r#"{"a":1} x"#, r#"{"a" 1}"#] {
            assert!(object(text).is_none(), "{text}");
        }
        assert_eq!(object("{}"), Some(Vec::new()));
    }

    #[test]
    fn pretty_leaves_strings_alone() {
        let out = pretty(r#"{"a":"{,:\"","b":[],"c":[1,2]}"#);
        let expected =
            "{\n  \"a\": \"{,:\\\"\",\n  \"b\": [],\n  \"c\": [\n    1,\n    2\n  ]\n}\n";
        assert_eq!(out, expected);
    }
}
