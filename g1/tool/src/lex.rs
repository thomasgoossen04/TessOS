//! Splits Rust source into tokens with byte ranges. It never fails: text it can't make sense of
//! becomes punctuation, so a file that is being edited can still be read.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Ident,
    Lifetime,
    Literal,
    Punct,
    Open,
    Close,
    /// `///` or `/** */`
    Doc,
    /// `//!` or `/*! */`
    InnerDoc,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// For `Open`, the index of the matching `Close`, or the last token when there is none.
    pub(crate) close: usize,
}

pub(crate) fn tokenize(text: &str) -> Vec<Token> {
    let mut lexer = Lexer { text, at: 0 };
    let mut tokens = Vec::with_capacity(text.len() / 5);
    let mut open: Vec<usize> = Vec::new();
    while let Some((kind, start)) = lexer.next() {
        let index = tokens.len();
        match kind {
            TokenKind::Open => open.push(index),
            TokenKind::Close => {
                if let Some(opener) = open.pop() {
                    let opener: &mut Token = &mut tokens[opener];
                    opener.close = index;
                }
            }
            _ => {}
        }
        tokens.push(Token {
            kind,
            start,
            end: lexer.at,
            close: index,
        });
    }
    let last = tokens.len().saturating_sub(1);
    for opener in open {
        tokens[opener].close = last;
    }
    tokens
}

struct Lexer<'a> {
    text: &'a str,
    at: usize,
}

impl Lexer<'_> {
    fn next(&mut self) -> Option<(TokenKind, usize)> {
        loop {
            let c = self.peek(0)?;
            let start = self.at;
            if c.is_whitespace() {
                self.at += c.len_utf8();
            } else if self.rest().starts_with("//") {
                if let Some(kind) = self.line_comment() {
                    return Some((kind, start));
                }
            } else if self.rest().starts_with("/*") {
                if let Some(kind) = self.block_comment() {
                    return Some((kind, start));
                }
            } else {
                return Some((self.token(c), start));
            }
        }
    }

    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn peek(&self, skip: usize) -> Option<char> {
        self.rest().chars().nth(skip)
    }

    fn take_while(&mut self, keep: impl Fn(char) -> bool) {
        let rest = self.rest();
        self.at += rest.find(|c| !keep(c)).unwrap_or(rest.len());
    }

    fn line_comment(&mut self) -> Option<TokenKind> {
        let rest = self.rest();
        let kind = if rest.starts_with("//!") {
            Some(TokenKind::InnerDoc)
        } else if rest.starts_with("///") && !rest.starts_with("////") {
            Some(TokenKind::Doc)
        } else {
            None
        };
        self.take_while(|c| c != '\n');
        kind
    }

    fn block_comment(&mut self) -> Option<TokenKind> {
        let rest = self.rest();
        let kind = if rest.starts_with("/*!") {
            Some(TokenKind::InnerDoc)
        } else if rest.starts_with("/**") && !rest.starts_with("/***") && !rest.starts_with("/**/")
        {
            Some(TokenKind::Doc)
        } else {
            None
        };
        let bytes = rest.as_bytes();
        let mut depth = 0;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(b"/*") {
                depth += 1;
                i += 2;
            } else if bytes[i..].starts_with(b"*/") {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    break;
                }
            } else {
                i += 1;
            }
        }
        self.at += i;
        kind
    }

    fn token(&mut self, c: char) -> TokenKind {
        if let Some(length) = string_prefix(self.rest()) {
            self.at += length;
            self.string();
            return TokenKind::Literal;
        }
        if c.is_alphabetic() || c == '_' {
            if self.rest().starts_with("r#") {
                self.at += 2;
            }
            self.take_while(is_ident_char);
            return TokenKind::Ident;
        }
        if c.is_ascii_digit() {
            self.take_while(is_ident_char);
            if self.peek(0) == Some('.') && self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
                self.at += 1;
                self.take_while(is_ident_char);
            }
            return TokenKind::Literal;
        }
        if c == '\'' {
            return self.quote();
        }
        self.at += c.len_utf8();
        match c {
            '(' | '[' | '{' => TokenKind::Open,
            ')' | ']' | '}' => TokenKind::Close,
            _ => TokenKind::Punct,
        }
    }

    fn quote(&mut self) -> TokenKind {
        if self.peek(1) == Some('\\') || self.peek(2) == Some('\'') {
            self.at += 1;
            self.quoted('\'');
            return TokenKind::Literal;
        }
        self.at += 1;
        self.take_while(is_ident_char);
        TokenKind::Lifetime
    }

    /// Reads a string from its `#`s or opening quote; the caller has skipped the letters before it.
    fn string(&mut self) {
        let raw = self.text[..self.at].ends_with('r');
        if !raw {
            let quote = self.peek(0).unwrap_or('"');
            self.at += 1;
            self.quoted(quote);
            return;
        }
        let start = self.at;
        self.take_while(|c| c == '#');
        let end = format!("\"{}", "#".repeat(self.at - start));
        self.at += 1;
        let rest = self.rest();
        self.at += rest.find(&end).map_or(rest.len(), |i| i + end.len());
    }

    /// Reads up to and including the closing `quote`.
    fn quoted(&mut self, quote: char) {
        let rest = self.rest();
        let mut escaped = false;
        for (i, c) in rest.char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                self.at += i + 1;
                return;
            }
        }
        self.at = self.text.len();
    }
}

pub(crate) fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The number of letters before the quote or `#` when `rest` starts with a string literal or a byte
/// character.
fn string_prefix(rest: &str) -> Option<usize> {
    let letters = rest.len() - rest.trim_start_matches(['b', 'c', 'r']).len();
    let after = &rest[letters..];
    match &rest[..letters] {
        "" | "c" => after.starts_with('"'),
        "b" => after.starts_with(['"', '\'']),
        "r" | "br" | "cr" => after.trim_start_matches('#').starts_with('"'),
        _ => false,
    }
    .then_some(letters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<&str> {
        tokenize(text)
            .iter()
            .map(|t| &text[t.start..t.end])
            .collect()
    }

    #[test]
    fn strings_and_characters_hide_their_contents() {
        assert_eq!(
            words(r###"a "}\"" r#"{"}"# b'{' '}' '\'' 'x"###),
            [
                "a",
                r#""}\"""#,
                r###"r#"{"}"#"###,
                "b'{'",
                "'}'",
                r"'\''",
                "'x"
            ]
        );
    }

    #[test]
    fn comments_are_skipped_and_docs_are_kept() {
        let text = "// no\n/// yes\n/* a /* b */ } */ r#type //! in";
        assert_eq!(words(text), ["/// yes", "r#type", "//! in"]);
    }

    #[test]
    fn openers_know_their_closer() {
        let tokens = tokenize("{ ( ) [ ] }");
        assert_eq!(tokens[0].close, 5);
        assert_eq!(tokens[1].close, 2);
        assert_eq!(tokenize("{ ( )")[0].close, 2);
    }

    #[test]
    fn ranges_are_not_numbers() {
        assert_eq!(words("0..10 1.5f32"), ["0", ".", ".", "10", "1.5f32"]);
    }
}
