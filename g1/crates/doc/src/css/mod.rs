//! The CSS parser: style sheets into rules of selectors and declarations. Values stay text until
//! `style` computes them, since variables decide what they say.

pub(crate) mod color;
pub(crate) mod selector;
pub(crate) mod value;

use selector::Selector;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declaration {
    /// Lower case, except for custom properties.
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) important: bool,
}

#[derive(Debug)]
pub(crate) struct Rule {
    pub(crate) selectors: Vec<Selector>,
    pub(crate) declarations: Vec<Declaration>,
    /// Media queries that must all hold, as indices into `Sheet::media`.
    pub(crate) media: Vec<usize>,
}

#[derive(Debug, Default)]
pub(crate) struct Sheet {
    pub(crate) rules: Vec<Rule>,
    pub(crate) media: Vec<String>,
}

/// What media queries are asked about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Media {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) dark: bool,
}

const MAX_NESTING: usize = 16;

impl Sheet {
    /// Adds the rules of `source`, whose address is `base`. `import` is given the address of each
    /// `@import` and returns its style sheet.
    pub(crate) fn add(
        &mut self,
        source: &str,
        base: &str,
        import: &mut dyn FnMut(&str) -> Option<String>,
    ) {
        self.add_in(source, base, &[], import, 0);
    }

    fn add_in(
        &mut self,
        source: &str,
        base: &str,
        media: &[usize],
        import: &mut dyn FnMut(&str) -> Option<String>,
        depth: usize,
    ) {
        if depth > MAX_NESTING {
            return;
        }
        let source = strip_comments(source);
        let mut rest = source.as_str();
        while let Some(statement) = next_statement(&mut rest) {
            match statement {
                Statement::Line(line) => {
                    let Some(target) = line.strip_prefix("@import") else {
                        continue;
                    };
                    let (url, query) = split_import(target);
                    let url = value::join(base, &url);
                    if let Some(imported) = import(&url) {
                        let media = self.with_media(media, query);
                        self.add_in(&imported, &url, &media, import, depth + 1);
                    }
                }
                Statement::Block(prelude, body) => {
                    self.add_block((prelude, body), base, media, import, depth);
                }
            }
        }
    }

    fn with_media(&mut self, media: &[usize], query: &str) -> Vec<usize> {
        let mut media = media.to_vec();
        if !query.is_empty() {
            media.push(self.media.len());
            self.media.push(query.to_ascii_lowercase());
        }
        media
    }

    fn add_block(
        &mut self,
        (prelude, body): (&str, &str),
        base: &str,
        media: &[usize],
        import: &mut dyn FnMut(&str) -> Option<String>,
        depth: usize,
    ) {
        if let Some(rule) = prelude.strip_prefix('@') {
            let end = rule
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .unwrap_or(rule.len());
            let condition = rule[end..].trim();
            match rule[..end].to_ascii_lowercase().as_str() {
                "media" => {
                    let media = self.with_media(media, condition);
                    self.add_in(body, base, &media, import, depth + 1);
                }
                "supports" if !condition.starts_with("not") => {
                    self.add_in(body, base, media, import, depth + 1);
                }
                "layer" | "scope" => self.add_in(body, base, media, import, depth + 1),
                _ => {}
            }
            return;
        }
        let selectors = Selector::parse_list(prelude);
        if !selectors.is_empty() {
            self.rules.push(Rule {
                selectors,
                declarations: declarations(body, base),
                media: media.to_vec(),
            });
        }
    }
}

impl Media {
    /// Whether any query of the comma-separated `list` holds.
    pub(crate) fn matches(&self, list: &str) -> bool {
        list.trim().is_empty() || split_top(list, ',').iter().any(|q| self.matches_one(q))
    }

    fn matches_one(&self, query: &str) -> bool {
        let query = query.trim();
        if let Some(rest) = query.strip_prefix("not ") {
            return !self.matches_one(rest);
        }
        let query = query.strip_prefix("only ").unwrap_or(query);
        if query.contains(" or ") {
            return query.split(" or ").any(|q| self.matches_one(q));
        }
        query.split(" and ").all(|part| {
            let part = part.trim();
            match part.strip_prefix('(').and_then(|p| p.strip_suffix(')')) {
                Some(feature) => self.has(feature.trim()),
                None => matches!(part, "all" | "screen"),
            }
        })
    }

    fn has(&self, feature: &str) -> bool {
        if feature.starts_with('(') || feature.starts_with("not ") {
            return self.matches_one(feature);
        }
        let px = |v: &str| value::media_px(v.trim());
        if let Some((name, value)) = feature.split_once(':') {
            let value = value.trim();
            let compare = |actual: f32, holds: fn(&f32, &f32) -> bool| {
                px(value).is_some_and(|v| holds(&actual, &v))
            };
            return match name.trim() {
                "min-width" | "min-device-width" => compare(self.width, f32::ge),
                "max-width" | "max-device-width" => compare(self.width, f32::le),
                "min-height" | "min-device-height" => compare(self.height, f32::ge),
                "max-height" | "max-device-height" => compare(self.height, f32::le),
                "orientation" => (value == "landscape") == (self.width > self.height),
                "prefers-color-scheme" => (value == "dark") == self.dark,
                "prefers-reduced-motion" => value == "reduce",
                "hover" | "any-hover" => value == "hover",
                "pointer" | "any-pointer" => value == "fine",
                "scripting" => value == "none",
                _ => false,
            };
        }
        let parts: Vec<&str> = feature.split_ascii_whitespace().collect();
        let operand = |s: &str| match s {
            "width" => Some(self.width),
            "height" => Some(self.height),
            _ => px(s),
        };
        if parts.len() < 3 {
            return matches!(feature, "color" | "hover" | "width" | "height");
        }
        parts.windows(3).step_by(2).all(|w| {
            let (Some(a), Some(b)) = (operand(w[0]), operand(w[2])) else {
                return false;
            };
            match w[1] {
                "<" => a < b,
                "<=" => a <= b,
                ">" => a > b,
                ">=" => a >= b,
                "=" => a == b,
                _ => false,
            }
        })
    }
}

enum Statement<'a> {
    /// An at-rule without a block.
    Line(&'a str),
    Block(&'a str, &'a str),
}

fn strip_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        out.push(' ');
        rest = rest[start + 2..]
            .find("*/")
            .map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out.replace("<!--", "").replace("-->", "")
}

/// The byte offset of the first of `ends` in `text` outside strings, brackets and escapes.
fn find_top(text: &str, ends: &[u8]) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut depth, mut quote, mut i) = (0u32, 0u8, 0);
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if quote != 0 {
            if b == quote || b == b'\n' {
                quote = 0;
            }
        } else if depth == 0 && ends.contains(&b) {
            return Some(i);
        } else {
            match b {
                b'"' | b'\'' => quote = b,
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// `text` split at each `separator` outside strings and brackets, trimmed, without empty parts.
pub(crate) fn split_top(text: &str, separator: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = find_top(rest, &[separator as u8]) {
        out.push(rest[..at].trim());
        rest = &rest[at + 1..];
    }
    out.push(rest.trim());
    out.retain(|part| !part.is_empty());
    out
}

/// The words of a value: split at white space outside strings and brackets.
pub(crate) fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let end = find_top(rest, b" \t\n\r\x0c").unwrap_or(rest.len());
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    out
}

fn next_statement<'a>(rest: &mut &'a str) -> Option<Statement<'a>> {
    *rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '}' || c == ';');
    let ends: &[u8] = if rest.starts_with('@') { b"{;" } else { b"{" };
    let Some(at) = find_top(rest, ends) else {
        let line = rest.trim();
        *rest = "";
        return line.starts_with('@').then_some(Statement::Line(line));
    };
    let prelude = rest[..at].trim();
    let inside = &rest[at + 1..];
    if rest.as_bytes()[at] == b';' {
        *rest = inside;
        return Some(Statement::Line(prelude));
    }
    let end = block_end(inside);
    *rest = inside.get(end + 1..).unwrap_or("");
    Some(Statement::Block(prelude, &inside[..end]))
}

/// Where the block whose inside starts `text` ends.
fn block_end(text: &str) -> usize {
    let (mut depth, mut quote, mut escaped) = (0u32, 0u8, false);
    for (i, b) in text.bytes().enumerate() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match b {
            b'\\' => escaped = true,
            _ if quote != 0 => {
                if b == quote || b == b'\n' {
                    quote = 0;
                }
            }
            b'"' | b'\'' => quote = b,
            b'{' => depth += 1,
            b'}' if depth == 0 => return i,
            b'}' => depth -= 1,
            _ => {}
        }
    }
    text.len()
}

fn split_import(target: &str) -> (String, &str) {
    let target = target.trim();
    let end = find_top(target, b" \t\n").unwrap_or(target.len());
    (value::url(&target[..end]), target[end..].trim())
}

/// The declarations of a rule's block or a `style` attribute in a file at `base`; nested rules are
/// left out.
pub(crate) fn declarations(body: &str, base: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.trim().is_empty() {
        let end = find_top(rest, b";{").unwrap_or(rest.len());
        let line = &rest[..end];
        if rest.as_bytes().get(end) == Some(&b'{') {
            let inside = &rest[end + 1..];
            rest = inside.get(block_end(inside) + 1..).unwrap_or("");
            continue;
        }
        rest = rest.get(end + 1..).unwrap_or("");
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        let (value, important) = match value.rsplit_once('!') {
            Some((value, word)) if word.trim().eq_ignore_ascii_case("important") => {
                (value.trim_end(), true)
            }
            _ => (value, false),
        };
        let name = if name.starts_with("--") {
            name.to_owned()
        } else {
            name.to_ascii_lowercase()
        };
        out.push(Declaration {
            name,
            value: value::rebase(value, base),
            important,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(source: &str) -> Sheet {
        let mut sheet = Sheet::default();
        sheet.add(source, "", &mut |_| None);
        sheet
    }

    #[test]
    fn reads_rules_with_strings_comments_and_at_rules() {
        let s = sheet(
            "@charset 'x'; /* } */ a, b > c { color: red; content: '};{' ; } \
             @media (min-width: 600px) { p { margin: 0 !important } } @font-face { src: url(x;y) } q{}",
        );
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.rules[0].selectors.len(), 2);
        assert_eq!(s.rules[0].declarations[1].value, "'};{'");
        assert!(s.rules[1].declarations[0].important);
        assert_eq!(s.rules[1].media, [0]);
        assert!(s.rules[2].media.is_empty());
    }

    #[test]
    fn imports_nest_and_end() {
        let mut s = Sheet::default();
        let mut asked = Vec::new();
        s.add("@import url('a.css') print; p{}", "", &mut |url| {
            asked.push(url.to_owned());
            Some("@import \"a.css\"; b{}".to_owned())
        });
        assert_eq!(asked[0], "a.css");
        assert_eq!(asked.len(), MAX_NESTING + 1);
        assert_eq!(s.rules.last().map(|r| r.media.len()), Some(0));
    }

    #[test]
    fn answers_media_queries() {
        let media = Media {
            width: 800.0,
            height: 600.0,
            dark: true,
        };
        for (query, holds) in [
            ("", true),
            ("screen", true),
            ("print", false),
            ("print, screen and (max-width: 50em)", true),
            ("(max-width: 799px)", false),
            (
                "only screen and (min-width: 600px) and (max-width: 900px)",
                true,
            ),
            ("(400px <= width < 800px)", false),
            ("(width >= 800px)", true),
            ("not print", true),
            ("(prefers-color-scheme: dark)", true),
            ("(prefers-color-scheme: light)", false),
            ("(min-width: 2000px) or (orientation: landscape)", true),
        ] {
            assert_eq!(media.matches(query), holds, "{query}");
        }
    }

    #[test]
    fn survives_anything() {
        for source in [
            "{",
            "}",
            "a{",
            "a{b",
            "a{b:",
            "@",
            "@media",
            "@media{",
            "a{b:c}}}d{}",
            "/*",
            "'",
            "a{'",
            "\\",
            "a{\\",
            "@import",
            "é{ü:ö}",
            "a[b",
            ":",
            "::",
            ":not(",
            "a:nth-child(",
            "{{{{",
        ] {
            sheet(source);
        }
    }
}
