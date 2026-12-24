//! Lengths, `calc()`, strings, URLs and `var()`.

use g1_core::HashMap;

use super::{split_top, words};

/// A length: pixels plus a fraction of a size known during layout.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Length {
    pub(crate) px: f32,
    pub(crate) part: f32,
}

impl Length {
    pub(crate) const ZERO: Length = Length { px: 0.0, part: 0.0 };

    pub(crate) const fn px(px: f32) -> Length {
        Length { px, part: 0.0 }
    }

    pub(crate) fn of(self, whole: f32) -> f32 {
        self.px + self.part * whole
    }
}

/// What relative units refer to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Units {
    pub(crate) em: f32,
    pub(crate) rem: f32,
    /// The width of a `0`.
    pub(crate) ch: f32,
    pub(crate) viewport: (f32, f32),
}

const LARGEST: f32 = 1e6;

/// A number while a `calc()` is worked out: a plain one or a length.
#[derive(Clone, Copy, Debug)]
enum Term {
    Number(f32),
    Length(Length),
}

pub(crate) fn length(text: &str, units: &Units) -> Option<Length> {
    let found = match term(text.trim(), units, 0)? {
        Term::Length(length) => length,
        Term::Number(0.0) => Length::ZERO,
        Term::Number(_) => return None,
    };
    let sane = |v: f32| {
        if v.is_finite() {
            v.clamp(-LARGEST, LARGEST)
        } else {
            0.0
        }
    };
    Some(Length {
        px: sane(found.px),
        part: sane(found.part),
    })
}

pub(crate) fn number(text: &str, units: &Units) -> Option<f32> {
    match term(text.trim(), units, 0)? {
        Term::Number(n) if n.is_finite() => Some(n),
        _ => None,
    }
}

/// The pixels of a length in a media query, where `em` is always 16 pixels.
pub(crate) fn media_px(text: &str) -> Option<f32> {
    let units = Units {
        em: 16.0,
        rem: 16.0,
        ch: 8.0,
        viewport: (0.0, 0.0),
    };
    Some(length(text, &units)?.px)
}

fn term(text: &str, units: &Units, depth: u32) -> Option<Term> {
    if depth > 16 {
        return None;
    }
    if let Some((function, inner)) = text.split_once('(') {
        let inner = inner.strip_suffix(')')?;
        return function_term(function, inner, units, depth);
    }
    let end = text
        .char_indices()
        .find(|&(i, c)| {
            let exponent = matches!(c, 'e' | 'E')
                && text[i + 1..].starts_with(|c: char| c.is_ascii_digit() || c == '-');
            !(c.is_ascii_digit() || matches!(c, '.' | '+' | '-') || exponent)
        })
        .map_or(text.len(), |(i, _)| i);
    let value: f32 = text[..end].parse().ok()?;
    let (width, height) = units.viewport;
    let px = match text[end..].to_ascii_lowercase().as_str() {
        "" => return Some(Term::Number(value)),
        "%" => {
            return Some(Term::Length(Length {
                px: 0.0,
                part: value / 100.0,
            }));
        }
        "px" => 1.0,
        "em" => units.em,
        "rem" => units.rem,
        "ex" => units.em * 0.5,
        "ch" => units.ch,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 9.6 / 2.54,
        "q" => 2.4 / 2.54,
        "vw" | "svw" | "lvw" | "dvw" | "vi" => width / 100.0,
        "vh" | "svh" | "lvh" | "dvh" | "vb" => height / 100.0,
        "vmin" => width.min(height) / 100.0,
        "vmax" => width.max(height) / 100.0,
        _ => return None,
    };
    Some(Term::Length(Length::px(value * px)))
}

/// `min()`, `max()` and `clamp()` take a percentage as one of the viewport's width, since what it
/// is really of is known only later.
fn function_term(function: &str, inner: &str, units: &Units, depth: u32) -> Option<Term> {
    if matches!(function, "calc" | "" | "-webkit-calc") {
        return sum(inner, units, depth + 1);
    }
    let mut plain = true;
    let mut values = Vec::new();
    for argument in split_top(inner, ',') {
        values.push(match sum(argument, units, depth + 1)? {
            Term::Number(n) => n,
            Term::Length(length) => {
                plain = false;
                length.of(units.viewport.0)
            }
        });
    }
    let value = match (function, values.as_slice()) {
        ("min", [_, ..]) => values.iter().copied().fold(f32::INFINITY, f32::min),
        ("max", [_, ..]) => values.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        ("clamp", &[low, value, high]) => value.min(high).max(low),
        _ => return None,
    };
    Some(if plain {
        Term::Number(value)
    } else {
        Term::Length(Length::px(value))
    })
}

fn sum(text: &str, units: &Units, depth: u32) -> Option<Term> {
    let mut total: Option<Term> = None;
    let mut product: Option<Term> = None;
    let mut sign = 1.0;
    let mut operator = "";
    let spaced = space_operators(text);
    for word in words(&spaced) {
        if matches!(word, "+" | "-" | "*" | "/") && operator.is_empty() && product.is_some() {
            if matches!(word, "+" | "-") {
                total = add(total, product.take()?, sign)?;
                sign = if word == "-" { -1.0 } else { 1.0 };
            } else {
                operator = word;
            }
            continue;
        }
        let value = term(word, units, depth)?;
        product = Some(match (product, operator) {
            (None, _) => value,
            (Some(a), "*") => match (a, value) {
                (Term::Number(a), Term::Number(b)) => Term::Number(a * b),
                (Term::Number(n), Term::Length(l)) | (Term::Length(l), Term::Number(n)) => {
                    Term::Length(scale(l, n))
                }
                (Term::Length(_), Term::Length(_)) => return None,
            },
            (Some(a), "/") => match (a, value) {
                (Term::Number(a), Term::Number(b)) => Term::Number(a / b),
                (Term::Length(l), Term::Number(n)) => Term::Length(scale(l, 1.0 / n)),
                _ => return None,
            },
            _ => return None,
        });
        operator = "";
    }
    add(total, product?, sign)?
}

fn scale(length: Length, by: f32) -> Length {
    Length {
        px: length.px * by,
        part: length.part * by,
    }
}

/// `total` plus `term`; the outer `None` when a number meets a length.
fn add(total: Option<Term>, term: Term, sign: f32) -> Option<Option<Term>> {
    let signed = match term {
        Term::Number(n) => Term::Number(n * sign),
        Term::Length(l) => Term::Length(scale(l, sign)),
    };
    Some(Some(match (total, signed) {
        (None, term) => term,
        (Some(Term::Number(a)), Term::Number(b)) => Term::Number(a + b),
        (Some(Term::Length(a)), Term::Length(b)) => Term::Length(Length {
            px: a.px + b.px,
            part: a.part + b.part,
        }),
        _ => return None,
    }))
}

fn space_operators(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if matches!(c, '*' | '/') && depth == 0 {
            out.extend([' ', c, ' ']);
        } else {
            out.push(c);
        }
    }
    out
}

/// A string without its quotes and escapes; other text stays as it is.
pub(crate) fn unquote(text: &str) -> String {
    let text = text.trim();
    let inner = ['"', '\'']
        .iter()
        .find_map(|&q| text.strip_prefix(q).map(|t| t.strip_suffix(q).unwrap_or(t)))
        .unwrap_or(text);
    if !inner.contains('\\') {
        return inner.to_owned();
    }
    let mut out = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = 0;
        let mut digits = 0;
        while digits < 6
            && let Some(digit) = chars.peek().and_then(|c| c.to_digit(16))
        {
            code = code * 16 + digit;
            digits += 1;
            chars.next();
        }
        if digits == 0 {
            out.extend(chars.next().filter(|&c| c != '\n'));
        } else {
            out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
            chars.next_if_eq(&' ');
        }
    }
    out
}

/// The address in `url(...)`, or in a plain string.
pub(crate) fn url(text: &str) -> String {
    let text = text.trim();
    let inner = text
        .get(..4)
        .filter(|start| start.eq_ignore_ascii_case("url("))
        .map_or(text, |_| text[4..].trim_end_matches(')'));
    unquote(inner)
}

/// Whether an address starts with a scheme such as `https:`.
fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// `url` as seen from `base`, the address of a file or a folder ending in `/`.
pub(crate) fn join(base: &str, url: &str) -> String {
    if base.is_empty() || has_scheme(url) || url.starts_with("//") {
        return url.to_owned();
    }
    let host_end = base.find("://").map(|at| {
        let host = at + 3;
        base[host..].find('/').map_or(base.len(), |end| host + end)
    });
    if url.starts_with('/') {
        return format!("{}{url}", &base[..host_end.unwrap_or(0)]);
    }
    let folder = base.rfind('/').map_or(0, |at| at + 1);
    if host_end.is_some_and(|end| folder <= end) {
        return format!("{}/{url}", &base[..host_end.unwrap_or(0)]);
    }
    format!("{}{url}", &base[..folder])
}

/// Where the `url(...)` whose inside starts `text` ends, its closing bracket left out.
fn url_end(text: &str) -> usize {
    let inside = text.trim_start();
    let start = text.len() - inside.len();
    let quoted = inside.chars().next().filter(|c| matches!(c, '"' | '\''));
    let skip = quoted.map_or(0, |quote| {
        let after = &inside[1..];
        after.find(quote).map_or(inside.len(), |at| at + 2)
    });
    let rest = &inside[skip..];
    start + skip + rest.find(')').unwrap_or(rest.len())
}

/// The addresses in the `url(...)` parts of `value`, with where each part is.
pub(crate) fn urls(value: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = value[from..].find("url(") {
        let start = from + at;
        let end = start + 4 + url_end(&value[start + 4..]);
        let whole = start..(end + 1).min(value.len());
        out.push((whole.clone(), unquote(&value[start + 4..end])));
        from = whole.end;
    }
    out
}

/// `value` with the relative addresses in it as seen from `base`.
pub(crate) fn rebase(value: &str, base: &str) -> String {
    if base.is_empty() || !value.contains("url(") {
        return value.to_owned();
    }
    let mut out = String::new();
    let mut from = 0;
    for (place, url) in urls(value) {
        if url.starts_with('#') || has_scheme(&url) {
            continue;
        }
        out.push_str(&value[from..place.start]);
        let url = join(base, &url).replace('\\', "\\\\").replace('"', "\\\"");
        out.push_str(&format!("url(\"{url}\")"));
        from = place.end;
    }
    out.push_str(&value[from..]);
    out
}

const LONGEST: usize = 1 << 16;

/// `value` with each `var(--name, fallback)` replaced from `variables`; `None` when one has
/// neither a value nor a fallback.
pub(crate) fn substitute(value: &str, variables: &HashMap<String, String>) -> Option<String> {
    substitute_in(value, variables, 0, &mut 1000)
}

/// `left` is how many more variables may be looked up, which ends values that multiply.
fn substitute_in(
    value: &str,
    variables: &HashMap<String, String>,
    depth: u32,
    left: &mut u32,
) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find("var(") {
        *left = left.checked_sub(1)?;
        out.push_str(&rest[..at]);
        let inner = &rest[at + 4..];
        let mut open = 0;
        let end = inner.bytes().position(|b| {
            match b {
                b'(' => open += 1,
                b')' if open == 0 => return true,
                b')' => open -= 1,
                _ => {}
            }
            false
        })?;
        let (name, fallback) = match inner[..end].split_once(',') {
            Some((name, fallback)) => (name.trim(), Some(fallback)),
            None => (inner[..end].trim(), None),
        };
        let found = variables
            .get(name)
            .and_then(|v| substitute_in(v, variables, depth + 1, left));
        let text = match found {
            Some(text) => text,
            None => substitute_in(fallback?, variables, depth + 1, left)?,
        };
        out.push_str(&text);
        if out.len() > LONGEST {
            return None;
        }
        rest = &inner[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNITS: Units = Units {
        em: 20.0,
        rem: 16.0,
        ch: 8.0,
        viewport: (1000.0, 500.0),
    };

    fn of(text: &str, whole: f32) -> Option<f32> {
        length(text, &UNITS).map(|l| (l.of(whole) * 100.0).round() / 100.0)
    }

    #[test]
    fn addresses_are_seen_from_their_file() {
        for (value, expected) in [
            ("url(a.png) red", "url(\"css/a.png\") red"),
            (
                "url( 'b(1).png' ), url(/c)",
                "url(\"css/b(1).png\"), url(\"/c\")",
            ),
            ("url(#id)", "url(#id)"),
            ("url(data:x;y)", "url(data:x;y)"),
            ("url(", "url(\"css/\")"),
        ] {
            assert_eq!(rebase(value, "css/site.css"), expected);
        }
        let found = urls("url(a) url(\"b\")");
        assert_eq!(found[1], (7..15, "b".to_owned()));
    }

    #[test]
    fn computes_lengths() {
        for (text, expected) in [
            ("0", Some(0.0)),
            ("12px", Some(12.0)),
            ("1.5em", Some(30.0)),
            (".5rem", Some(8.0)),
            ("-1e1px", Some(-10.0)),
            ("50%", Some(100.0)),
            ("10vw", Some(100.0)),
            ("12pt", Some(16.0)),
            ("calc(100% - 2 * 10px)", Some(180.0)),
            ("calc((100% + 20px) / 2 - 1em)", Some(90.0)),
            ("calc(50% + (1rem*2))", Some(132.0)),
            ("min(300px, 100%)", Some(300.0)),
            ("clamp(1rem, 5vw, 40px)", Some(40.0)),
            ("max(1px, calc(2px + 3px))", Some(5.0)),
            ("5", None),
            ("px", None),
            ("calc(1px + 2)", None),
            ("calc()", None),
            ("auto", None),
            ("é", None),
        ] {
            assert_eq!(of(text, 200.0), expected, "{text}");
        }
        assert_eq!(number("calc(1 / 4)", &UNITS), Some(0.25));
    }

    #[test]
    fn replaces_variables() {
        let variables: HashMap<String, String> = [
            ("--a", "red"),
            ("--b", "var(--a) var(--none, 1px)"),
            ("--loop", "var(--loop)"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let s = |text| substitute(text, &variables);
        assert_eq!(s("var(--b) x").as_deref(), Some("red  1px x"));
        assert_eq!(
            s("var(--no, rgb(1, 2, 3))").as_deref(),
            Some(" rgb(1, 2, 3)")
        );
        assert_eq!(s("var(--no)"), None);
        assert_eq!(s("var(--loop)"), None);
        assert_eq!(s("var(--a"), None);
    }

    #[test]
    fn unquotes_strings() {
        assert_eq!(unquote(r#""a\201C b""#), "a“b");
        assert_eq!(unquote("'it\\'s'"), "it's");
        assert_eq!(url("url( \"a b.png\" )"), "a b.png");
        assert_eq!(url("url(a.png)"), "a.png");
    }
}
