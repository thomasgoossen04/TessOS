//! Pure-Rust calculator provider supporting arithmetic, parentheses, constants and math functions.

use crate::provider::{Outcome, Provider, ResultItem};
use g1::uic::{UiIcon, tr};

pub struct CalcProvider;

impl Provider for CalcProvider {
    fn id(&self) -> &str {
        "calc"
    }

    fn label(&self) -> &str {
        "Calculator"
    }

    fn translated_label(&self) -> String {
        tr!("Calculator")
    }

    fn prefix(&self) -> Option<&str> {
        Some("calc")
    }

    fn icon(&self) -> UiIcon {
        UiIcon::Calculator
    }

    fn priority(&self) -> i32 {
        350
    }

    fn search(&self, query: &str, active_prefix: Option<&str>, _limit: usize) -> Vec<ResultItem> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        // In global search, require at least one operator, parenthesis or math function so plain
        // numbers or words don't spam the top of results.
        if active_prefix.is_none() && !looks_like_expression(trimmed) {
            return Vec::new();
        }
        let Some(value) = evaluate(trimmed) else {
            return Vec::new();
        };
        let formatted = format_number(value);
        vec![ResultItem {
            provider_id: self.id().into(),
            badge: tr!("Calc"),
            title: formatted.clone(),
            subtitle: tr!(
                "{expr} = {result}  (Enter to copy)",
                expr = trimmed,
                result = formatted
            ),
            payload: formatted,
            icon: UiIcon::Calculator,
            icon_name: None,
            score: 1100,
        }]
    }

    fn execute(&self, item: &ResultItem, _secondary: bool) -> Result<Outcome, String> {
        Ok(Outcome::CopyAndClose(item.payload.clone()))
    }
}

fn looks_like_expression(input: &str) -> bool {
    let has_op = input
        .chars()
        .any(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '^' | '(' | ')'));
    let has_digit = input.chars().any(|c| c.is_ascii_digit());
    let has_fn = matches!(
        input.split('(').next().map(str::trim),
        Some(
            "sqrt"
                | "abs"
                | "sin"
                | "cos"
                | "tan"
                | "ln"
                | "log"
                | "log10"
                | "log2"
                | "floor"
                | "ceil"
                | "round"
                | "min"
                | "max"
        )
    );
    (has_op && has_digit) || has_fn
}

/// Evaluates a mathematical expression and returns `None` on syntax or domain error.
pub fn evaluate(input: &str) -> Option<f64> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return None;
    }
    let mut parser = Parser { tokens, pos: 0 };
    let val = parser.parse_expr()?;
    if parser.pos != parser.tokens.len() || !val.is_finite() {
        return None;
    }
    Some(val)
}

/// Formats a floating-point result without trailing noise (`0.30000000000000004` -> `0.3`).
pub fn format_number(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if value.fract().abs() < 1e-12 && value.abs() < 1e15 {
        return format!("{}", value.round() as i64);
    }
    let rounded = format!("{value:.10}");
    let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".into()
    } else {
        trimmed.into()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
    Comma,
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            b'-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            b'*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            b'/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            b'%' => {
                tokens.push(Token::Percent);
                i += 1;
            }
            b'^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            b'(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            b')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            b',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            b'0'..=b'9' | b'.' => {
                let start = i;
                if b == b'0' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'x' | b'X') {
                    i += 2;
                    let hex_start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                        i += 1;
                    }
                    let s: String = input[hex_start..i].chars().filter(|&c| c != '_').collect();
                    let n = u64::from_str_radix(&s, 16).ok()?;
                    tokens.push(Token::Num(n as f64));
                    continue;
                }
                if b == b'0' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'b' | b'B') {
                    i += 2;
                    let bin_start = i;
                    while i < bytes.len() && matches!(bytes[i], b'0' | b'1' | b'_') {
                        i += 1;
                    }
                    let s: String = input[bin_start..i].chars().filter(|&c| c != '_').collect();
                    let n = u64::from_str_radix(&s, 2).ok()?;
                    tokens.push(Token::Num(n as f64));
                    continue;
                }
                let mut has_dot = b == b'.';
                i += 1;
                while i < bytes.len() {
                    let c = bytes[i];
                    if c.is_ascii_digit() || c == b'_' {
                        i += 1;
                    } else if c == b'.' && !has_dot {
                        has_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                let s: String = input[start..i].chars().filter(|&c| c != '_').collect();
                let n: f64 = s.parse().ok()?;
                tokens.push(Token::Num(n));
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                tokens.push(Token::Ident(input[start..i].to_ascii_lowercase()));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned()?;
        self.pos += 1;
        Some(tok)
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut left = self.parse_term()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.next();
                    left += self.parse_term()?;
                }
                Some(Token::Minus) => {
                    self.next();
                    left -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut left = self.parse_power()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.next();
                    left *= self.parse_power()?;
                }
                Some(Token::Slash) => {
                    self.next();
                    let right = self.parse_power()?;
                    if right == 0.0 {
                        return None;
                    }
                    left /= right;
                }
                Some(Token::Percent) => {
                    self.next();
                    // Postfix percentage when not followed by a value, otherwise modulo.
                    if matches!(
                        self.peek(),
                        None | Some(
                            Token::Plus
                                | Token::Minus
                                | Token::Star
                                | Token::Slash
                                | Token::RParen
                                | Token::Comma
                        )
                    ) {
                        left /= 100.0;
                    } else {
                        let right = self.parse_power()?;
                        if right == 0.0 {
                            return None;
                        }
                        left %= right;
                    }
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.next();
            let exp = self.parse_power()?;
            return Some(base.powf(exp));
        }
        Some(base)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.next();
                Some(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        match self.next()? {
            Token::Num(n) => Some(n),
            Token::LParen => {
                let val = self.parse_expr()?;
                match self.next() {
                    Some(Token::RParen) => Some(val),
                    _ => None,
                }
            }
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        loop {
                            args.push(self.parse_expr()?);
                            if matches!(self.peek(), Some(Token::Comma)) {
                                self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.next(), Some(Token::RParen)) {
                        return None;
                    }
                    apply_fn(&name, &args)
                } else {
                    match name.as_str() {
                        "pi" => Some(std::f64::consts::PI),
                        "e" => Some(std::f64::consts::E),
                        "tau" => Some(std::f64::consts::TAU),
                        _ => None,
                    }
                }
            }
            _ => None,
        }
    }
}

fn apply_fn(name: &str, args: &[f64]) -> Option<f64> {
    match (name, args) {
        ("sqrt", [x]) if *x >= 0.0 => Some(x.sqrt()),
        ("abs", [x]) => Some(x.abs()),
        ("sin", [x]) => Some(x.sin()),
        ("cos", [x]) => Some(x.cos()),
        ("tan", [x]) => Some(x.tan()),
        ("ln", [x]) if *x > 0.0 => Some(x.ln()),
        ("log" | "log10", [x]) if *x > 0.0 => Some(x.log10()),
        ("log2", [x]) if *x > 0.0 => Some(x.log2()),
        ("floor", [x]) => Some(x.floor()),
        ("ceil", [x]) => Some(x.ceil()),
        ("round", [x]) => Some(x.round()),
        ("min", [a, b]) => Some(a.min(*b)),
        ("max", [a, b]) => Some(a.max(*b)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_arithmetic_functions_and_constants() {
        assert_eq!(evaluate("2 + 3 * 4"), Some(14.0));
        assert_eq!(evaluate("(2 + 3) * 4"), Some(20.0));
        assert_eq!(evaluate("2 ^ 3 ^ 2"), Some(512.0));
        assert_eq!(evaluate("sqrt(81) + abs(-3)"), Some(12.0));
        assert_eq!(evaluate("0xff + 1"), Some(256.0));
        assert_eq!(evaluate("50% * 200"), Some(100.0));
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(evaluate("1 / 0"), None);
    }

    #[test]
    fn global_search_ignores_plain_words_and_numbers() {
        let calc = CalcProvider;
        assert!(calc.search("firefox", None, 5).is_empty());
        assert!(calc.search("42", None, 5).is_empty());
        assert_eq!(calc.search("42", Some("calc"), 5)[0].title, "42");
        assert_eq!(calc.search("6 * 7", None, 5)[0].title, "42");
    }
}
