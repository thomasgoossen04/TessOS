//! Character references: `&amp;`, `&#8212;` and `&#x2014;`. `entities.txt` lists the names of the
//! HTML standard with their code points; a leading `!` marks one that works without a semicolon.

use std::sync::OnceLock;

use g1_core::HashMap;

struct Entity {
    text: String,
    legacy: bool,
}

const LONGEST_LEGACY: usize = 6;

fn table() -> &'static HashMap<&'static str, Entity> {
    static TABLE: OnceLock<HashMap<&'static str, Entity>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = HashMap::default();
        for line in include_str!("entities.txt").lines() {
            let mut parts = line.split(' ');
            let name = parts.next().unwrap_or_default();
            let text = parts
                .filter_map(|p| char::from_u32(u32::from_str_radix(p, 16).ok()?))
                .collect();
            let legacy = name.starts_with('!');
            table.insert(name.trim_start_matches('!'), Entity { text, legacy });
        }
        table
    })
}

/// `text` with its character references replaced. In an attribute, a name without its semicolon
/// stays as it is before `=` or a letter, so `?a=1&copy=2` survives.
pub(crate) fn decode(text: &str, attribute: bool) -> String {
    let Some(first) = text.find('&') else {
        return text.to_owned();
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..first]);
    let mut rest = &text[first..];
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let used = if rest.starts_with('#') {
            numeric(rest, &mut out)
        } else {
            named(rest, attribute, &mut out)
        };
        if used == 0 {
            out.push('&');
        }
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

fn numeric(rest: &str, out: &mut String) -> usize {
    let hex = matches!(rest.as_bytes().get(1), Some(b'x' | b'X'));
    let start = if hex { 2 } else { 1 };
    let digits = rest[start..]
        .bytes()
        .take_while(|b| {
            if hex {
                b.is_ascii_hexdigit()
            } else {
                b.is_ascii_digit()
            }
        })
        .count();
    if digits == 0 {
        return 0;
    }
    let end = start + digits;
    let code = u32::from_str_radix(&rest[start..end], if hex { 16 } else { 10 }).unwrap_or(0);
    out.push(match code {
        0 => char::REPLACEMENT_CHARACTER,
        0x80..=0x9f => windows_1252(code as u8),
        _ => char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER),
    });
    end + usize::from(rest[end..].starts_with(';'))
}

fn named(rest: &str, attribute: bool, out: &mut String) -> usize {
    let length = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let name = &rest[..length];
    let after = rest.as_bytes().get(length);
    if after == Some(&b';')
        && let Some(entity) = table().get(name)
    {
        out.push_str(&entity.text);
        return length + 1;
    }
    if attribute && after == Some(&b'=') {
        return 0;
    }
    for end in (2..=length.min(LONGEST_LEGACY)).rev() {
        if attribute && end < length {
            return 0;
        }
        if let Some(entity) = table().get(&rest[..end]).filter(|e| e.legacy) {
            out.push_str(&entity.text);
            return end;
        }
    }
    0
}

/// The character byte `b` stands for in windows-1252, the encoding old pages call Latin-1.
pub(crate) fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_names_and_numbers() {
        assert_eq!(decode("a &lt; b &amp;&amp; c", false), "a < b && c");
        assert_eq!(decode("&#8212;&#x2014;&#151;", false), "———");
        assert_eq!(decode("&copy 2024 &eacute;t&eacute", false), "© 2024 été");
        assert_eq!(
            decode("AT&T &nosuch; & &#; &", false),
            "AT&T &nosuch; & &#; &"
        );
    }

    #[test]
    fn leaves_query_strings_alone() {
        assert_eq!(decode("?a=1&copy=2&lt=3", true), "?a=1&copy=2&lt=3");
        assert_eq!(decode("?a=1&amp;b=2", true), "?a=1&b=2");
    }
}
