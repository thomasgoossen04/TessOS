//! Tokens of the shader language. The same `Token` list is produced from the compiler's
//! `TokenStream` (in the macro) and from plain text (in tests), so everything after this file works
//! on one representation. Errors point at a token index; the caller turns it into a span.

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Ident(String),
    /// An integer literal and its optional suffix (`u32`, `i32`).
    Int(u64, Option<String>),
    /// A float literal as written without the `f32` suffix.
    Float(f64),
    Str(String),
    /// An operator or separator: `+`, `==`, `->`, `;`, `#`, ...
    Punct(&'static str),
    Open(char),
    Close(char),
    Eof,
}

#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub tok: Tok,
    /// Index into the caller's span table; for text input, the byte offset in the source.
    pub span: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Error {
    pub span: usize,
    pub message: String,
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

pub(crate) fn error<T>(span: usize, message: impl Into<String>) -> Result<T> {
    Err(Error {
        span,
        message: message.into(),
    })
}

const OPERATORS: &[&str] = &[
    "<<=", ">>=", "..=", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "&=",
    "|=", "^=", "<<", ">>", "->", "..", "::", "=>", "+", "-", "*", "/", "%", "=", "<", ">", "!",
    "&", "|", "^", "~", ".", ",", ";", ":", "#", "?", "@", "$",
];

/// Splits a run of punctuation characters into operators, longest first.
pub(crate) fn split_operators(run: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut rest = run;
    while !rest.is_empty() {
        let found = OPERATORS.iter().find(|op| rest.starts_with(**op));
        match found {
            Some(op) => {
                out.push(*op);
                rest = &rest[op.len()..];
            }
            None => rest = &rest[rest.chars().next().map_or(1, char::len_utf8)..],
        }
    }
    out
}

/// Parses the text of a numeric literal as written in source.
pub(crate) fn number(text: &str, span: usize) -> Result<Tok> {
    let clean: String = text.chars().filter(|c| *c != '_').collect();
    let (digits, suffix) = split_suffix(&clean);
    let is_hex = digits.starts_with("0x") || digits.starts_with("0X");
    let is_float = !is_hex
        && (digits.contains('.')
            || digits.contains('e')
            || digits.contains('E')
            || suffix == Some("f32"));
    if is_float {
        return match digits.parse::<f64>() {
            Ok(value) if suffix.is_none() || suffix == Some("f32") => Ok(Tok::Float(value)),
            _ => error(span, format!("invalid float literal `{text}`")),
        };
    }
    let value = if is_hex {
        u64::from_str_radix(&digits[2..], 16)
    } else if let Some(bin) = digits.strip_prefix("0b") {
        u64::from_str_radix(bin, 2)
    } else {
        digits.parse::<u64>()
    };
    match (value, suffix) {
        (Ok(value), None | Some("u32" | "i32")) => Ok(Tok::Int(value, suffix.map(str::to_string))),
        _ => error(span, format!("invalid integer literal `{text}`")),
    }
}

fn split_suffix(text: &str) -> (&str, Option<&str>) {
    for suffix in ["u32", "i32", "f32"] {
        if let Some(digits) = text.strip_suffix(suffix) {
            return (digits, Some(suffix));
        }
    }
    (text, None)
}

/// Lexes shader source text; the macro gets its tokens from the compiler instead.
#[cfg(test)]
pub(crate) fn lex(source: &str) -> Result<Vec<Token>> {
    let bytes: Vec<(usize, char)> = source.char_indices().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let (pos, c) = bytes[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && bytes.get(i + 1).is_some_and(|(_, n)| *n == '/') {
            while i < bytes.len() && bytes[i].1 != '\n' {
                i += 1;
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && (bytes[i].1.is_ascii_alphanumeric() || bytes[i].1 == '_') {
                i += 1;
            }
            let word: String = bytes[start..i].iter().map(|(_, c)| *c).collect();
            tokens.push(Token {
                tok: Tok::Ident(word),
                span: pos,
            });
        } else if c.is_ascii_digit() {
            let start = i;
            i = scan_number(&bytes, i);
            let text: String = bytes[start..i].iter().map(|(_, c)| *c).collect();
            tokens.push(Token {
                tok: number(&text, pos)?,
                span: pos,
            });
        } else if c == '"' {
            let start = i + 1;
            i += 1;
            while i < bytes.len() && bytes[i].1 != '"' {
                i += 1;
            }
            if i >= bytes.len() {
                return error(pos, "unterminated string");
            }
            let text: String = bytes[start..i].iter().map(|(_, c)| *c).collect();
            i += 1;
            tokens.push(Token {
                tok: Tok::Str(text),
                span: pos,
            });
        } else if "([{".contains(c) {
            tokens.push(Token {
                tok: Tok::Open(c),
                span: pos,
            });
            i += 1;
        } else if ")]}".contains(c) {
            tokens.push(Token {
                tok: Tok::Close(c),
                span: pos,
            });
            i += 1;
        } else {
            let start = i;
            while i < bytes.len() && is_punct(bytes[i].1) {
                i += 1;
            }
            if start == i {
                return error(pos, format!("unexpected character `{c}`"));
            }
            let run: String = bytes[start..i].iter().map(|(_, c)| *c).collect();
            for op in split_operators(&run) {
                tokens.push(Token {
                    tok: Tok::Punct(op),
                    span: pos,
                });
            }
        }
    }
    tokens.push(Token {
        tok: Tok::Eof,
        span: source.len(),
    });
    Ok(tokens)
}

#[cfg(test)]
fn is_punct(c: char) -> bool {
    "+-*/%=<>!&|^~.,;:#?@$".contains(c)
}

#[cfg(test)]
fn scan_number(bytes: &[(usize, char)], mut i: usize) -> usize {
    let is_hex = bytes[i].1 == '0'
        && bytes
            .get(i + 1)
            .is_some_and(|(_, c)| *c == 'x' || *c == 'X');
    while i < bytes.len() {
        let c = bytes[i].1;
        let next = bytes.get(i + 1).map(|(_, n)| *n);
        let part_of_number = c.is_ascii_alphanumeric()
            || c == '_'
            || (c == '.' && next.is_some_and(|n| n.is_ascii_digit()))
            || (!is_hex
                && (c == '-' || c == '+')
                && i > 0
                && matches!(bytes[i - 1].1, 'e' | 'E')
                && next.is_some_and(|n| n.is_ascii_digit()));
        if !part_of_number {
            break;
        }
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<Tok> {
        lex(source)
            .expect("lexes")
            .into_iter()
            .map(|t| t.tok)
            .collect()
    }

    #[test]
    fn lexes_numbers_with_suffixes_and_exponents() {
        assert_eq!(
            kinds("1 2u32 0xff 1.5 2e-3 3f32")[..6],
            [
                Tok::Int(1, None),
                Tok::Int(2, Some("u32".into())),
                Tok::Int(255, None),
                Tok::Float(1.5),
                Tok::Float(0.002),
                Tok::Float(3.0)
            ]
        );
    }

    #[test]
    fn splits_operator_runs_longest_first() {
        assert_eq!(
            kinds("a<<=b&&!c")
                .into_iter()
                .filter_map(|t| match t {
                    Tok::Punct(p) => Some(p),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            ["<<=", "&&", "!"]
        );
    }

    #[test]
    fn range_is_not_a_float() {
        assert_eq!(
            kinds("0..10")[..3],
            [Tok::Int(0, None), Tok::Punct(".."), Tok::Int(10, None)]
        );
    }

    #[test]
    fn skips_comments() {
        assert_eq!(kinds("a // x\nb").len(), 3);
    }

    #[test]
    fn rejects_bad_literals() {
        assert!(lex("1.5u32").is_err());
        assert!(lex("`").is_err());
    }
}
