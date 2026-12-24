//! Text handling: literals, doc comments and command names.

/// The value of a string, raw string or character literal as written in source.
pub(crate) fn unquote(literal: &str) -> Option<String> {
    if let Some(raw) = literal.strip_prefix('r') {
        let raw = raw.trim_matches('#');
        return Some(raw.strip_prefix('"')?.strip_suffix('"')?.to_owned());
    }
    let quote = literal.chars().next().filter(|&c| c == '"' || c == '\'')?;
    let body = literal.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut chars = body.chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'x' => {
                let hex: String = [chars.next()?, chars.next()?].iter().collect();
                out.push(char::from(u8::from_str_radix(&hex, 16).ok()?));
            }
            'u' => {
                let hex: String = chars.by_ref().take_while(|&c| c != '}').collect();
                let hex = hex.trim_start_matches('{').replace('_', "");
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
            other => out.push(other),
        }
    }
    Some(out)
}

/// Joins doc comment lines: lines of a paragraph with spaces, paragraphs with a newline.
pub(crate) fn paragraphs(lines: &[String]) -> String {
    let lines: Vec<&str> = lines
        .iter()
        .flat_map(|l| l.split('\n'))
        .map(str::trim)
        .collect();
    let paragraphs: Vec<String> = lines
        .split(|line| line.is_empty())
        .filter(|paragraph| !paragraph.is_empty())
        .map(|paragraph| paragraph.join(" "))
        .collect();
    paragraphs.join("\n")
}

/// `AddRemote` to `add-remote`, `HTTPServer` to `http-server`.
pub(crate) fn kebab(ident: &str) -> String {
    let chars: Vec<char> = ident.strip_prefix("r#").unwrap_or(ident).chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            out.push('-');
            continue;
        }
        let after_lower = i > 0 && (chars[i - 1].is_lowercase() || chars[i - 1].is_numeric());
        let ends_acronym = i > 0
            && chars[i - 1].is_uppercase()
            && chars.get(i + 1).is_some_and(|n| n.is_lowercase());
        if c.is_uppercase() && (after_lower || ends_acronym) {
            out.push('-');
        }
        out.extend(c.to_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_lose_their_quotes_and_escapes() {
        assert_eq!(
            unquote(r#"" a \"b\" \u{e9}""#).as_deref(),
            Some(" a \"b\" é")
        );
        assert_eq!(
            unquote(r##"r#"c:\x "q""#"##).as_deref(),
            Some(r#"c:\x "q""#)
        );
        assert_eq!(unquote(r"'\''").as_deref(), Some("'"));
        assert_eq!(unquote("12"), None);
    }

    #[test]
    fn doc_lines_form_paragraphs() {
        let lines = [" one", " two", "", " three"].map(str::to_owned);
        assert_eq!(paragraphs(&lines), "one two\nthree");
    }

    #[test]
    fn variant_names_become_kebab_case() {
        assert_eq!(kebab("AddRemote"), "add-remote");
        assert_eq!(kebab("HTTPServer"), "http-server");
        assert_eq!(kebab("Ls"), "ls");
    }
}
