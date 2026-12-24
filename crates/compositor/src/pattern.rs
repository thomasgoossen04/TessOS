//! The regular expressions of window and layer rules: literals, `.`, classes, groups, alternatives,
//! `^`, `$` and the repeats `*`, `+`, `?` and `{n,m}`. A pattern matches the whole text, as in
//! Hyprland, and `negative:` in front of it turns the answer around.

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Char(char),
    Any,
    Class {
        not: bool,
        ranges: Vec<(char, char)>,
    },
    Start,
    End,
    Group(Vec<Vec<Node>>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pattern {
    alternatives: Vec<Vec<Node>>,
    not: bool,
    ignore_case: bool,
}

/// How many steps a match may take, so that a pattern can't hang the desktop.
const STEPS: u32 = 100_000;

impl Pattern {
    pub(crate) fn new(text: &str) -> Result<Pattern, String> {
        let (not, text) = match text.strip_prefix("negative:") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (ignore_case, text) = match text.strip_prefix("(?i)") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let chars: Vec<char> = text.chars().collect();
        let mut at = 0;
        let alternatives = parse(&chars, &mut at, 0)?;
        if at < chars.len() {
            return Err(format!("a `)` without `(` in `{text}`"));
        }
        Ok(Pattern {
            alternatives,
            not,
            ignore_case,
        })
    }

    pub(crate) fn matches(&self, text: &str) -> bool {
        let text: Vec<char> = if self.ignore_case {
            text.to_lowercase().chars().collect()
        } else {
            text.chars().collect()
        };
        let mut run = Run {
            text: &text,
            steps: STEPS,
            ignore_case: self.ignore_case,
        };
        let found = self
            .alternatives
            .iter()
            .any(|nodes| run.nodes(nodes, 0, &mut |_, at| at == text.len()));
        found != self.not
    }
}

fn parse(chars: &[char], at: &mut usize, depth: u32) -> Result<Vec<Vec<Node>>, String> {
    if depth > 32 {
        return Err("groups nested too deep".into());
    }
    let mut alternatives = vec![Vec::new()];
    while let Some(&c) = chars.get(*at) {
        if c == ')' {
            break;
        }
        *at += 1;
        let node = match c {
            '|' => {
                alternatives.push(Vec::new());
                continue;
            }
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                if chars[*at..].starts_with(&['?', ':']) {
                    *at += 2;
                }
                let inner = parse(chars, at, depth + 1)?;
                if chars.get(*at) != Some(&')') {
                    return Err("a `(` without `)`".into());
                }
                *at += 1;
                Node::Group(inner)
            }
            '[' => class(chars, at)?,
            '\\' => {
                let c = *chars.get(*at).ok_or("a `\\` at the end")?;
                *at += 1;
                escaped(c)
            }
            c => Node::Char(c),
        };
        let node = repeat(node, chars, at)?;
        if let Some(nodes) = alternatives.last_mut() {
            nodes.push(node);
        }
    }
    Ok(alternatives)
}

fn escaped(c: char) -> Node {
    let class = |not, ranges: &[(char, char)]| Node::Class {
        not,
        ranges: ranges.to_vec(),
    };
    let word = [('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')];
    match c {
        'd' => class(false, &[('0', '9')]),
        'D' => class(true, &[('0', '9')]),
        'w' => class(false, &word),
        'W' => class(true, &word),
        's' => class(false, &[(' ', ' '), ('\t', '\r')]),
        'S' => class(true, &[(' ', ' '), ('\t', '\r')]),
        'n' => Node::Char('\n'),
        't' => Node::Char('\t'),
        c => Node::Char(c),
    }
}

fn class(chars: &[char], at: &mut usize) -> Result<Node, String> {
    let not = chars.get(*at) == Some(&'^');
    *at += usize::from(not);
    let mut ranges = Vec::new();
    let first = *at;
    loop {
        let mut c = *chars.get(*at).ok_or("a `[` without `]`")?;
        *at += 1;
        if c == ']' && *at - 1 > first {
            return Ok(Node::Class { not, ranges });
        }
        if c == '\\' {
            c = *chars.get(*at).ok_or("a `\\` at the end")?;
            *at += 1;
            match escaped(c) {
                Node::Class {
                    not: false,
                    ranges: inner,
                } => {
                    ranges.extend(inner);
                    continue;
                }
                Node::Char(real) => c = real,
                _ => return Err(format!("`\\{c}` inside `[..]`")),
            }
        }
        match (chars.get(*at), chars.get(*at + 1)) {
            (Some('-'), Some(&to)) if to != ']' => {
                *at += 2;
                ranges.push((c, to));
            }
            _ => ranges.push((c, c)),
        }
    }
}

fn repeat(node: Node, chars: &[char], at: &mut usize) -> Result<Node, String> {
    let (min, max) = match chars.get(*at) {
        Some('*') => (0, u32::MAX),
        Some('+') => (1, u32::MAX),
        Some('?') => (0, 1),
        Some('{') => {
            let Some(len) = chars[*at..].iter().position(|c| *c == '}') else {
                return Err("a `{` without `}`".into());
            };
            let inner: String = chars[*at + 1..*at + len].iter().collect();
            *at += len;
            let (low, high) = inner.split_once(',').unwrap_or((&inner, &inner));
            let number = |text: &str| {
                text.parse::<u32>()
                    .map_err(|_| format!("`{{{inner}}}` is no repeat"))
            };
            let high = if high.is_empty() {
                u32::MAX
            } else {
                number(high)?
            };
            (number(low)?, high)
        }
        _ => return Ok(node),
    };
    *at += 1;
    // Lazy or not makes no difference to whether the whole text matches.
    if chars.get(*at) == Some(&'?') {
        *at += 1;
    }
    Ok(Node::Repeat {
        node: Box::new(node),
        min,
        max,
    })
}

struct Run<'a> {
    text: &'a [char],
    steps: u32,
    ignore_case: bool,
}

type Then<'t> = &'t mut dyn FnMut(&mut Run, usize) -> bool;

impl Run<'_> {
    fn nodes(&mut self, nodes: &[Node], at: usize, then: Then) -> bool {
        match nodes.split_first() {
            None => then(self, at),
            Some((first, rest)) => {
                self.node(first, at, &mut |run, at| run.nodes(rest, at, &mut *then))
            }
        }
    }

    fn node(&mut self, node: &Node, at: usize, then: Then) -> bool {
        if self.steps == 0 {
            return false;
        }
        self.steps -= 1;
        let here = self.text.get(at).copied();
        match node {
            Node::Start => at == 0 && then(self, at),
            Node::End => at == self.text.len() && then(self, at),
            Node::Any => here.is_some() && then(self, at + 1),
            Node::Char(c) => {
                let same = here.is_some_and(|h| {
                    h == *c || self.ignore_case && c.to_lowercase().eq(std::iter::once(h))
                });
                same && then(self, at + 1)
            }
            Node::Class { not, ranges } => {
                here.is_some_and(|c| ranges.iter().any(|(a, b)| (*a..=*b).contains(&c)) != *not)
                    && then(self, at + 1)
            }
            Node::Group(alternatives) => alternatives
                .iter()
                .any(|nodes| self.nodes(nodes, at, &mut *then)),
            Node::Repeat { node, min, max } => self.repeat(node, *min, *max, at, then),
        }
    }

    fn repeat(&mut self, node: &Node, min: u32, max: u32, at: usize, then: Then) -> bool {
        if max > 0 {
            let more = self.node(node, at, &mut |run, next| {
                // A repeat of nothing would go on forever.
                next > at && run.repeat(node, min.saturating_sub(1), max - 1, next, &mut *then)
            });
            if more {
                return true;
            }
        }
        min == 0 && then(self, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        Pattern::new(pattern).expect(pattern).matches(text)
    }

    #[test]
    fn the_rules_of_tessos_match() {
        let layers = "^tess-(search|chat|bar|taskbar|power|popup)$";
        assert!(matches(layers, "tess-bar") && matches(layers, "tess-taskbar"));
        assert!(!matches(layers, "tess-bars") && !matches(layers, "x-tess-bar"));
        assert!(matches(".*", "") && matches(".*", "anything at all"));
        assert!(matches("^Choose files · Files$", "Choose files · Files"));
    }

    #[test]
    fn the_whole_text_has_to_match() {
        assert!(!matches("fire", "firefox"));
        assert!(matches("fire.*", "firefox"));
        assert!(!matches("negative:fire.*", "firefox"));
        assert!(matches("(?i)FireFox", "fIREfox"));
    }

    #[test]
    fn classes_and_repeats() {
        assert!(matches(r"[a-c]{2,3}\d+", "abc42"));
        assert!(!matches(r"[a-c]{2,3}\d+", "a42"));
        assert!(matches(r"[^x\s]+", "abc") && !matches(r"[^x\s]+", "a c"));
        assert!(matches(r"(steam_app_\d+|gamescope)?", ""));
        assert!(matches(r"org\.gnome\..*", "org.gnome.Loupe"));
    }

    #[test]
    fn broken_and_hostile_patterns_end() {
        for broken in ["(", ")", "[a", "a{2", "a{x}", "\\"] {
            assert!(Pattern::new(broken).is_err(), "{broken}");
        }
        assert!(!matches("(a*)*b", &"a".repeat(40)));
    }
}
