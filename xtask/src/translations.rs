//! Extracts every `tr!` and `trn!` string across `crates/` (plus `g1-uic`'s built-in component
//! text) into `translations/en.json`, and checks that the shipped file is up to date.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Built-in strings looked up by `g1-uic` components (`g1/docs/uic/index.md#component-text`).
const UIC_STRINGS: [&str; 15] = [
    "Cancel",
    "Close",
    "Copied",
    "Copy",
    "High",
    "Low",
    "Next",
    "No data",
    "No matching commands",
    "No matching log entries",
    "No rows",
    "Open",
    "Other",
    "Prev",
    "Size",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Text(String),
    Plural { one: String, other: String },
}

pub(crate) fn update(root: &Path) -> Result<(), String> {
    let generated = build_catalog(root)?;
    let path = root.join("translations/en.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("can't create {}: {e}", parent.display()))?;
    }
    fs::write(&path, generated).map_err(|e| format!("can't write {}: {e}", path.display()))?;
    println!("translations: wrote {}", path.display());
    Ok(())
}

pub(crate) fn check(root: &Path) -> Vec<String> {
    let expected = match build_catalog(root) {
        Ok(text) => text,
        Err(err) => return vec![err],
    };
    let path = root.join("translations/en.json");
    let actual = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => return vec![format!("missing {}: {err}", path.display())],
    };
    if actual != expected {
        return vec!["translations/en.json is out of date; run `cargo xtask translations`".into()];
    }
    Vec::new()
}

fn build_catalog(root: &Path) -> Result<String, String> {
    let mut entries = BTreeMap::new();
    for text in UIC_STRINGS {
        entries.insert(text.to_owned(), Entry::Text(text.to_owned()));
    }
    let crates_dir = root.join("crates");
    visit_dir(&crates_dir, &mut entries)?;
    Ok(format_catalog(&entries))
}

fn visit_dir(dir: &Path, entries: &mut BTreeMap<String, Entry>) -> Result<(), String> {
    let mut items: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("can't read {}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    items.sort();
    for path in items {
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                continue;
            }
            visit_dir(&path, entries)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let src = fs::read_to_string(&path)
                .map_err(|e| format!("can't read {}: {e}", path.display()))?;
            extract_from_source(&src, entries)
                .map_err(|name| format!("{}: `{name}!` needs literal text", path.display()))?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Str(String),
    Punct(char),
}

fn tokenize(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment.
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment.
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < len && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string: r"...", r#"..."# (and byte raw string br#"..."#).
        if (b == b'r' || (b == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
            && let Some((text, next)) = parse_raw_string(src, if b == b'b' { i + 1 } else { i })
        {
            if b == b'r' {
                tokens.push(Token::Str(text));
            }
            i = next;
            continue;
        }
        // Byte string b"..." (skip, not UI text).
        if b == b'b'
            && i + 1 < len
            && bytes[i + 1] == b'"'
            && let Some((_, next)) = parse_quoted_string(src, i + 1)
        {
            i = next;
            continue;
        }
        // Regular string literal.
        if b == b'"'
            && let Some((text, next)) = parse_quoted_string(src, i)
        {
            tokens.push(Token::Str(text));
            i = next;
            continue;
        }
        // Char literal or lifetime.
        if b == b'\'' {
            i = skip_char_or_lifetime(bytes, i);
            continue;
        }
        // Identifier.
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(Token::Ident(src[start..i].to_owned()));
            continue;
        }
        // Single-byte punctuation or non-ASCII char.
        let ch = src[i..].chars().next().unwrap_or(' ');
        if ch.is_ascii_punctuation() {
            tokens.push(Token::Punct(ch));
        }
        i += ch.len_utf8();
    }
    tokens
}

fn parse_raw_string(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(start) != Some(&b'r') {
        return None;
    }
    let mut i = start + 1;
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    let content_start = i;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut end = i + 1;
            let mut seen = 0usize;
            while seen < hashes && end < bytes.len() && bytes[end] == b'#' {
                seen += 1;
                end += 1;
            }
            if seen == hashes {
                return Some((src[content_start..i].to_owned(), end));
            }
        }
        i += 1;
    }
    None
}

fn parse_quoted_string(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            return Some((out, i + 1));
        }
        if b == b'\\' {
            i += 1;
            if i >= bytes.len() {
                return None;
            }
            match bytes[i] {
                b'"' => {
                    out.push('"');
                    i += 1;
                }
                b'\\' => {
                    out.push('\\');
                    i += 1;
                }
                b'n' => {
                    out.push('\n');
                    i += 1;
                }
                b'r' => {
                    out.push('\r');
                    i += 1;
                }
                b't' => {
                    out.push('\t');
                    i += 1;
                }
                b'0' => {
                    out.push('\0');
                    i += 1;
                }
                b'\'' => {
                    out.push('\'');
                    i += 1;
                }
                b'\n' | b'\r' => {
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                }
                b'x' if i + 2 < bytes.len() => {
                    if let Ok(code) = u8::from_str_radix(&src[i + 1..i + 3], 16) {
                        out.push(code as char);
                    }
                    i += 3;
                }
                b'u' if i + 1 < bytes.len() && bytes[i + 1] == b'{' => {
                    i += 2;
                    let hex_start = i;
                    while i < bytes.len() && bytes[i] != b'}' {
                        i += 1;
                    }
                    if let Ok(code) = u32::from_str_radix(&src[hex_start..i].replace('_', ""), 16)
                        && let Some(ch) = char::from_u32(code)
                    {
                        out.push(ch);
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                _ => {
                    let ch = src[i..].chars().next().unwrap_or(' ');
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            continue;
        }
        let ch = src[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    None
}

fn skip_char_or_lifetime(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start + 1;
    if i >= len {
        return len;
    }
    // Escaped char literal like '\'' or '\n' or '\u{...}'
    if bytes[i] == b'\\' {
        i += 1;
        while i < len && bytes[i] != b'\'' {
            i += 1;
        }
        return (i + 1).min(len);
    }
    // Single-char literal: 'x'
    if let Some(rest) = std::str::from_utf8(&bytes[i..]).ok()
        && let Some(ch) = rest.chars().next()
    {
        let after = i + ch.len_utf8();
        if after < len && bytes[after] == b'\'' {
            return after + 1;
        }
    }
    // Lifetime like 'static or 'a.
    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    i
}

fn is_cfg_test(tokens: &[Token], idx: usize) -> Option<usize> {
    // Matches `#[cfg(test)]` (with optional `all(...)` omitted).
    if tokens.get(idx) == Some(&Token::Punct('#'))
        && tokens.get(idx + 1) == Some(&Token::Punct('['))
        && tokens.get(idx + 2) == Some(&Token::Ident("cfg".into()))
        && tokens.get(idx + 3) == Some(&Token::Punct('('))
        && tokens.get(idx + 4) == Some(&Token::Ident("test".into()))
        && tokens.get(idx + 5) == Some(&Token::Punct(')'))
        && tokens.get(idx + 6) == Some(&Token::Punct(']'))
    {
        return Some(idx + 7);
    }
    None
}

fn skip_item_after_attr(tokens: &[Token], mut i: usize) -> usize {
    // Skip any stacked attributes.
    while tokens.get(i) == Some(&Token::Punct('#')) && tokens.get(i + 1) == Some(&Token::Punct('['))
    {
        i += 2;
        let mut depth = 1usize;
        while i < tokens.len() && depth > 0 {
            match tokens[i] {
                Token::Punct('[') => depth += 1,
                Token::Punct(']') => depth -= 1,
                _ => {}
            }
            i += 1;
        }
    }
    while i < tokens.len() {
        match tokens[i] {
            Token::Punct(';') => return i + 1,
            Token::Punct('{') => {
                i += 1;
                let mut depth = 1usize;
                while i < tokens.len() && depth > 0 {
                    match tokens[i] {
                        Token::Punct('{') => depth += 1,
                        Token::Punct('}') => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                return i;
            }
            _ => i += 1,
        }
    }
    i
}

/// Adds the strings of `src`, or names the macro whose text can't be read from the source.
fn extract_from_source(src: &str, entries: &mut BTreeMap<String, Entry>) -> Result<(), String> {
    let tokens = tokenize(src);
    let mut i = 0;
    while i < tokens.len() {
        if let Some(after) = is_cfg_test(&tokens, i) {
            i = skip_item_after_attr(&tokens, after);
            continue;
        }
        if let Token::Ident(name) = &tokens[i]
            && (name == "tr" || name == "trn")
            && tokens.get(i + 1) == Some(&Token::Punct('!'))
            && tokens.get(i + 2) == Some(&Token::Punct('('))
        {
            let args_start = i + 3;
            let mut depth = 1usize;
            let mut end = args_start;
            while end < tokens.len() && depth > 0 {
                match tokens[end] {
                    Token::Punct('(') => depth += 1,
                    Token::Punct(')') => depth -= 1,
                    _ => {}
                }
                end += 1;
            }
            if depth == 0 {
                let args = &tokens[args_start..end - 1];
                let read = if name == "tr" {
                    parse_tr_args(args, entries)
                } else {
                    parse_trn_args(args, entries)
                };
                if !read {
                    return Err(name.clone());
                }
            }
        }
        // Token by token, so a call among another's arguments is read too.
        i += 1;
    }
    Ok(())
}

fn parse_tr_args(args: &[Token], entries: &mut BTreeMap<String, Entry>) -> bool {
    // `tr!(in "ctx", "text", ...)`
    if args.first() == Some(&Token::Ident("in".into()))
        && let Some(Token::Str(ctx)) = args.get(1)
        && args.get(2) == Some(&Token::Punct(','))
        && let Some(Token::Str(text)) = args.get(3)
    {
        let key = if ctx.is_empty() {
            text.clone()
        } else {
            format!("{ctx}|{text}")
        };
        entries
            .entry(key)
            .or_insert_with(|| Entry::Text(text.clone()));
        return true;
    }
    // `tr!("text", ...)`
    if let Some(Token::Str(text)) = args.first() {
        entries
            .entry(text.clone())
            .or_insert_with(|| Entry::Text(text.clone()));
        return true;
    }
    false
}

fn parse_trn_args(args: &[Token], entries: &mut BTreeMap<String, Entry>) -> bool {
    // `trn!(count_expr, "one", "other", ...)`
    let mut depth = 0usize;
    let mut first_comma = None;
    for (idx, tok) in args.iter().enumerate() {
        match tok {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
            Token::Punct(',') if depth == 0 => {
                first_comma = Some(idx);
                break;
            }
            _ => {}
        }
    }
    let Some(comma) = first_comma else {
        return false;
    };
    if let Some(Token::Str(one)) = args.get(comma + 1)
        && args.get(comma + 2) == Some(&Token::Punct(','))
        && let Some(Token::Str(other)) = args.get(comma + 3)
    {
        entries.insert(
            other.clone(),
            Entry::Plural {
                one: one.clone(),
                other: other.clone(),
            },
        );
        return true;
    }
    false
}

fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn format_catalog(entries: &BTreeMap<String, Entry>) -> String {
    let mut out = String::from("{\n");
    let total = entries.len();
    for (idx, (key, entry)) in entries.iter().enumerate() {
        out.push_str("  ");
        push_json_string(&mut out, key);
        out.push_str(": ");
        match entry {
            Entry::Text(text) => push_json_string(&mut out, text),
            Entry::Plural { one, other } => {
                out.push_str("{\n    \"one\": ");
                push_json_string(&mut out, one);
                out.push_str(",\n    \"other\": ");
                push_json_string(&mut out, other);
                out.push_str("\n  }");
            }
        }
        if idx + 1 < total {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_tr_context_plural_and_skips_tests_and_comments() {
        let src = r#"
            // tr!("ignored comment")
            /* tr!("ignored block") */
            fn ui(n: usize) {
                let _ = tr!("Save");
                let _ = g1::uic::tr!("Hello, {name}!", name = "Ada");
                let _ = tr!(in "menu", "Open");
                let _ = trn!(n.max(1) as u64, "{n} file", "{n} files");
                let _ = tr!("Line 1\nLine \"2\"");
            }
            #[cfg(test)]
            mod tests {
                fn t() {
                    let _ = tr!("Test only");
                }
            }
        "#;
        let mut entries = BTreeMap::new();
        extract_from_source(src, &mut entries).expect("literal text");
        assert_eq!(entries.get("Save"), Some(&Entry::Text("Save".into())));
        assert_eq!(
            entries.get("Hello, {name}!"),
            Some(&Entry::Text("Hello, {name}!".into()))
        );
        assert_eq!(entries.get("menu|Open"), Some(&Entry::Text("Open".into())));
        assert_eq!(
            entries.get("{n} files"),
            Some(&Entry::Plural {
                one: "{n} file".into(),
                other: "{n} files".into(),
            })
        );
        assert_eq!(
            entries.get("Line 1\nLine \"2\""),
            Some(&Entry::Text("Line 1\nLine \"2\"".into()))
        );
        assert!(!entries.contains_key("ignored comment"));
        assert!(!entries.contains_key("ignored block"));
        assert!(!entries.contains_key("Test only"));
    }

    #[test]
    fn reads_nested_calls_and_refuses_text_it_cannot_read() {
        let mut entries = BTreeMap::new();
        let nested = r#"fn ui() { tr!("Open {what}", what = tr!("folder")); }"#;
        extract_from_source(nested, &mut entries).expect("literal text");
        assert!(entries.contains_key("folder"));
        let variable = "fn ui(text: &str) { tr!(text); }";
        assert_eq!(
            extract_from_source(variable, &mut entries),
            Err("tr".into())
        );
    }
}
