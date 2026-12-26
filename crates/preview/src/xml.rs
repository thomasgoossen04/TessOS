//! A small reader for the XML inside documents: its tags and texts, one after the other.

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Piece<'a> {
    /// The name without its prefix, and the attributes as they are written.
    Open(&'a str, &'a str),
    /// Comes after [`Piece::Open`] for an element without content too.
    Close(&'a str),
    Text(String),
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

pub(crate) fn pieces(source: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else { break };
        if at > 0 {
            out.push(Piece::Text(unescape(&rest[..at])));
        }
        rest = &rest[at..];
        let skip = [("<!--", "-->"), ("<?", "?>"), ("<!", ">")];
        if let Some(text) = rest.strip_prefix("<![CDATA[") {
            let end = text.find("]]>").unwrap_or(text.len());
            out.push(Piece::Text(text[..end].into()));
            rest = text.get(end + 3..).unwrap_or("");
            continue;
        }
        if let Some((_, end)) = skip.iter().find(|(start, _)| rest.starts_with(start)) {
            rest = rest.find(end).map_or("", |at| &rest[at + end.len()..]);
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            out.push(Piece::Close(local(name.trim())));
            continue;
        }
        let is_empty = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, attributes) = tag
            .split_once(|c: char| c.is_whitespace())
            .unwrap_or((tag, ""));
        out.push(Piece::Open(local(name), attributes));
        if is_empty {
            out.push(Piece::Close(local(name)));
        }
    }
    out
}

/// The value of an attribute, by its name with its prefix, or without for one with any prefix.
pub(crate) fn attribute(attributes: &str, name: &str) -> Option<String> {
    let mut rest = attributes;
    loop {
        let (key, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| ['"', '\''].contains(c))?;
        let (value, next) = after[1..].split_once(quote)?;
        let key = key.trim();
        if key == name || !name.contains(':') && local(key) == name {
            return Some(unescape(value));
        }
        rest = next;
    }
}

pub(crate) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let found = end.and_then(|end| {
            let c = match &rest[1..end] {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                code => {
                    let code = code.strip_prefix('#')?;
                    let number = match code.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => code.parse(),
                    };
                    char::from_u32(number.ok()?)?
                }
            };
            Some((c, end + 1))
        });
        let (c, length) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out + rest
}

/// Text as HTML shows it.
pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_texts_come_in_order() {
        let source =
            "<?xml?><w:p a='1' w:val=\"x &amp; y\"><!-- <b> --><w:t>a &#65;&lt;</w:t><br/></w:p>";
        let all = pieces(source);
        assert!(
            matches!(&all[0], Piece::Open("p", a) if attribute(a, "val").as_deref() == Some("x & y"))
        );
        assert_eq!(all[2], Piece::Text("a A<".into()));
        assert_eq!(all[4], Piece::Open("br", ""));
        assert_eq!(all[6], Piece::Close("p"));
        assert_eq!(all.len(), 7);
        assert_eq!(unescape("a & b &nope; é&"), "a & b &nope; é&");
        assert!(pieces("<a").is_empty() && attribute("a b=c", "b").is_none());
        assert_eq!(attribute("id='1' r:id='2'", "r:id").as_deref(), Some("2"));
    }
}
